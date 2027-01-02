use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stripe {
    pub secret: String,
    pub webhook_secret: String,
    #[serde(default)]
    connected_account: bool,
    #[serde(default)]
    live: bool,
}

impl Stripe {
    fn request(&self, rail: &Rail, method: reqwest::Method, path: &str) -> RequestBuilder {
        let req = rail
            .client
            .request(method, format!("{}/v1/{path}", rail.base))
            .bearer_auth(&self.secret);
        if self.connected_account {
            req.header("stripe-account", &rail.instance.merchant)
        } else {
            req
        }
    }
    pub async fn create(&self, rail: &Rail, o: ChargeRequest) -> Result<Checkout, Failure> {
        let id = o.order.get().to_string();
        let url = format!("{}/checkout/{id}", rail.origin);
        let form = [
            ("mode", "payment"),
            ("success_url", &url),
            ("cancel_url", &url),
            ("client_reference_id", &id),
            ("metadata[merchant]", &rail.instance.merchant),
            ("line_items[0][quantity]", "1"),
            (
                "line_items[0][price_data][product_data][name]",
                &rail.product.title,
            ),
            (
                "line_items[0][price_data][currency]",
                o.amount.currency.code(),
            ),
            (
                "line_items[0][price_data][unit_amount]",
                &o.amount.minor_units.to_string(),
            ),
        ];
        let v = json_response(
            self.request(rail, reqwest::Method::POST, "checkout/sessions")
                .header("idempotency-key", format!("order-{id}"))
                .form(&form),
        )?
        .await?;
        Ok(Checkout {
            remote: Some(field(&v, "id")?.into()),
            action: CheckoutAction::Redirect(field(&v, "url")?.into()),
        })
    }
    fn paid(
        &self,
        rail: &Rail,
        s: &Value,
        source: ConfirmationSource,
    ) -> Result<VerifiedFact, Invalid> {
        if s["metadata"]["merchant"] != rail.instance.merchant || s["livemode"] != self.live {
            return Err(Invalid::WrongMerchant);
        }
        if s["mode"] != "payment" || s["payment_status"] != "paid" || s["status"] != "complete" {
            return Err(Invalid::Unsupported);
        }
        rail.paid(
            string(s, "client_reference_id")?,
            Some(string(s, "id")?.into()),
            string(s, "payment_intent")?,
            s["amount_total"].as_i64().ok_or(Invalid::Malformed)?.into(),
            &string(s, "currency")?.to_ascii_uppercase(),
            source,
        )
    }
    pub fn verify(&self, rail: &Rail, n: &BoundedNotice) -> Result<VerifiedFact, Invalid> {
        let signature = header(n, "stripe-signature")?;
        let mut times = signature
            .split(',')
            .filter_map(|item| item.trim().strip_prefix("t="));
        let timestamp = times.next().ok_or(Invalid::Malformed)?;
        if times.next().is_some() {
            return Err(Invalid::Malformed);
        }
        crypto::fresh(timestamp, false)?;
        let prefix = format!("{timestamp}.");
        if !signature
            .split(',')
            .filter_map(|item| item.trim().strip_prefix("v1="))
            .any(|s| crypto::hmac(&self.webhook_secret, &prefix, &n.body, s))
        {
            return Err(Invalid::Invalid);
        }
        let event: Value = serde_json::from_slice(&n.body).map_err(|_| Invalid::Malformed)?;
        if !matches!(
            event["type"].as_str(),
            Some("checkout.session.completed" | "checkout.session.async_payment_succeeded")
        ) {
            return Err(Invalid::Unsupported);
        }
        if self.connected_account && event["account"] != rail.instance.merchant
            || !self.connected_account && !event["account"].is_null()
        {
            return Err(Invalid::WrongMerchant);
        }
        self.paid(
            rail,
            &event["data"]["object"],
            ConfirmationSource::Notification,
        )
    }
    pub async fn query(&self, rail: &Rail, r: ChargeRef) -> Result<VerifiedFact, Failure> {
        let id = r
            .remote
            .as_deref()
            .filter(|s| valid_id(s))
            .ok_or(Failure::Rejected)?;
        let s = json_response(self.request(
            rail,
            reqwest::Method::GET,
            &format!("checkout/sessions/{id}"),
        ))?
        .await?;
        if s["id"] != id
            || s["client_reference_id"].as_str() != Some(r.order.get().to_string().as_str())
            || s["metadata"]["merchant"] != rail.instance.merchant
        {
            return Err(Failure::Rejected);
        }
        if s["status"] == "expired" {
            return Ok(VerifiedFact::Closed(r));
        }
        if s["payment_status"] != "paid" {
            return Ok(VerifiedFact::Pending(r));
        }
        self.paid(rail, &s, ConfirmationSource::Query)
            .map_err(|_| Failure::Rejected)
    }
    fn result(r: RefundRef, v: &Value) -> Result<RefundFact, Failure> {
        if v["payment_intent"] != r.original.transaction
            || v["metadata"]["refund"].as_str() != Some(r.id.get().to_string().as_str())
            || v["currency"] != r.original.amount.currency.code().to_ascii_lowercase()
        {
            return Err(Failure::Rejected);
        }
        Ok(match field(v, "status")? {
            "succeeded" => {
                let mut amount = r.original.amount.clone();
                amount.minor_units = v["amount"].as_i64().ok_or(Failure::UnknownOutcome)?.into();
                RefundFact::Completed(r, amount)
            }
            "failed" | "canceled" => RefundFact::Failed(r),
            _ => RefundFact::Pending(r),
        })
    }
    pub fn refund(
        &self,
        rail: &Rail,
        r: RefundRequest,
    ) -> Result<PreparedRefund<'static>, Failure> {
        let id = r.action.id.get().to_string();
        let response = json_response(
            self.request(rail, reqwest::Method::POST, "refunds")
                .header("idempotency-key", format!("refund-{id}"))
                .form(&[
                    ("payment_intent", &r.action.original.transaction),
                    ("amount", &r.amount.minor_units.to_string()),
                    ("metadata[refund]", &id),
                ]),
        )?;
        Ok(Box::pin(async move {
            let v = response.await?;
            Self::result(r.action, &v)
        }))
    }
    pub async fn query_refund(&self, rail: &Rail, r: RefundRef) -> Result<RefundFact, Failure> {
        let v = json_response(self.request(rail, reqwest::Method::GET, "refunds").query(&[
            ("payment_intent", r.original.transaction.as_str()),
            ("limit", "100"),
        ]))?
        .await?;
        let id = r.id.get().to_string();
        match v["data"]
            .as_array()
            .and_then(|a| a.iter().find(|v| v["metadata"]["refund"] == id))
        {
            Some(v) => Self::result(r, v),
            None => Ok(RefundFact::Unknown(r)),
        }
    }
}
