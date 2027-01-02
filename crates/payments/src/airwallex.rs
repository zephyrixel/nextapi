use super::*;
use serde_json::value::RawValue;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Airwallex {
    pub client_id: String,
    pub api_key: String,
    pub webhook_secret: String,
    #[serde(default)]
    live: bool,
}

#[derive(Deserialize)]
struct Event {
    #[serde(alias = "account_id")]
    #[serde(rename = "accountId")]
    account: String,
    name: String,
    data: Object,
}
#[derive(Deserialize)]
struct Object {
    object: Intent,
}
#[derive(Deserialize)]
struct Intent {
    id: String,
    merchant_order_id: String,
    status: String,
    currency: String,
    amount: Box<RawValue>,
    client_secret: Option<String>,
}

#[derive(Deserialize)]
struct Refund {
    request_id: String,
    payment_intent_id: String,
    status: String,
    currency: String,
    amount: Box<RawValue>,
}
#[derive(Deserialize)]
struct List {
    items: Vec<Refund>,
}

impl Airwallex {
    async fn request(
        &self,
        rail: &Rail,
        method: reqwest::Method,
        path: &str,
    ) -> Result<RequestBuilder, Failure> {
        let v = json_response(
            rail.client
                .post(format!("{}/api/v1/authentication/login", rail.base))
                .header("x-client-id", &self.client_id)
                .header("x-api-key", &self.api_key)
                .header("content-type", "application/json"),
        )?
        .await?;
        Ok(rail
            .client
            .request(method, format!("{}/api/v1/pa/{path}", rail.base))
            .bearer_auth(field(&v, "token")?))
    }
    pub async fn create(&self, rail: &Rail, o: ChargeRequest) -> Result<Checkout, Failure> {
        #[derive(serde::Serialize)]
        struct Create<'a> {
            request_id: String,
            merchant_order_id: String,
            currency: &'a str,
            amount: Box<RawValue>,
            return_url: String,
        }
        let id = o.order.get();
        let body = Create {
            request_id: format!("order-{id}"),
            merchant_order_id: id.to_string(),
            currency: o.amount.currency.code(),
            amount: RawValue::from_string(decimal(o.amount.minor_units))
                .map_err(|_| Failure::Rejected)?,
            return_url: format!("{}/checkout/{id}", rail.origin),
        };
        let req = self
            .request(rail, reqwest::Method::POST, "payment_intents/create")
            .await?;
        let intent: Intent = serde_json::from_slice(&send(req.json(&body)).await?.1)
            .map_err(|_| Failure::UnknownOutcome)?;
        if intent.merchant_order_id != body.merchant_order_id
            || !valid_id(&intent.id)
            || intent.currency != body.currency
            || minor(intent.amount.get()).ok() != Some(o.amount.minor_units)
        {
            return Err(Failure::Rejected);
        }
        let reference=json!({"live":self.live,"id":intent.id,"client_secret":intent.client_secret.filter(|v|!v.is_empty()).ok_or(Failure::UnknownOutcome)?,"currency":intent.currency}).to_string();
        Ok(Checkout {
            remote: Some(intent.id),
            action: CheckoutAction::Component { reference },
        })
    }
    fn paid(
        rail: &Rail,
        intent: Intent,
        source: ConfirmationSource,
    ) -> Result<VerifiedFact, Invalid> {
        if intent.status != "SUCCEEDED" {
            return Err(Invalid::Unsupported);
        }
        rail.paid(
            &intent.merchant_order_id,
            Some(intent.id.clone()),
            &intent.id,
            minor(intent.amount.get())?,
            &intent.currency,
            source,
        )
    }
    pub fn verify(&self, rail: &Rail, n: &BoundedNotice) -> Result<VerifiedFact, Invalid> {
        let timestamp = header(n, "x-timestamp")?;
        crypto::fresh(timestamp, true)?;
        if !crypto::hmac(
            &self.webhook_secret,
            timestamp,
            &n.body,
            header(n, "x-signature")?,
        ) {
            return Err(Invalid::Invalid);
        }
        let event: Event = serde_json::from_slice(&n.body).map_err(|_| Invalid::Malformed)?;
        if event.account != rail.instance.merchant {
            return Err(Invalid::WrongMerchant);
        }
        if event.name != "payment_intent.succeeded" {
            return Err(Invalid::Unsupported);
        }
        Self::paid(rail, event.data.object, ConfirmationSource::Notification)
    }
    pub async fn query(&self, rail: &Rail, r: ChargeRef) -> Result<VerifiedFact, Failure> {
        let id = r
            .remote
            .as_deref()
            .filter(|id| valid_id(id))
            .ok_or(Failure::Rejected)?;
        let req = self
            .request(rail, reqwest::Method::GET, &format!("payment_intents/{id}"))
            .await?;
        let intent: Intent =
            serde_json::from_slice(&send(req).await?.1).map_err(|_| Failure::UnknownOutcome)?;
        if intent.id != id || intent.merchant_order_id != r.order.get().to_string() {
            return Err(Failure::Rejected);
        }
        match intent.status.as_str() {
            "SUCCEEDED" => {
                Self::paid(rail, intent, ConfirmationSource::Query).map_err(|_| Failure::Rejected)
            }
            "CANCELLED" => Ok(VerifiedFact::Closed(r)),
            _ => Ok(VerifiedFact::Pending(r)),
        }
    }
    fn result(r: RefundRef, v: Refund) -> Result<RefundFact, Failure> {
        if v.request_id != format!("refund-{}", r.id.get())
            || v.payment_intent_id != r.original.transaction
            || v.currency != r.original.amount.currency.code()
        {
            return Err(Failure::Rejected);
        }
        Ok(match v.status.as_str() {
            "SUCCEEDED" => {
                let mut amount = r.original.amount.clone();
                amount.minor_units = minor(v.amount.get()).map_err(|_| Failure::UnknownOutcome)?;
                RefundFact::Completed(r, amount)
            }
            "FAILED" | "CANCELLED" => RefundFact::Failed(r),
            _ => RefundFact::Pending(r),
        })
    }
    pub async fn refund(
        &self,
        rail: &Rail,
        r: RefundRequest,
    ) -> Result<PreparedRefund<'static>, Failure> {
        #[derive(serde::Serialize)]
        struct Create<'a> {
            request_id: String,
            payment_intent_id: &'a str,
            amount: Box<RawValue>,
        }
        let body = Create {
            request_id: format!("refund-{}", r.action.id.get()),
            payment_intent_id: &r.action.original.transaction,
            amount: RawValue::from_string(decimal(r.amount.minor_units))
                .map_err(|_| Failure::Rejected)?,
        };
        let req = self
            .request(rail, reqwest::Method::POST, "refunds/create")
            .await?;
        let response = prepare(req.json(&body))?;
        Ok(Box::pin(async move {
            let refund =
                serde_json::from_slice(&response.await?.1).map_err(|_| Failure::UnknownOutcome)?;
            Self::result(r.action, refund)
        }))
    }
    pub async fn query_refund(&self, rail: &Rail, r: RefundRef) -> Result<RefundFact, Failure> {
        let req = self
            .request(rail, reqwest::Method::GET, "refunds")
            .await?
            .query(&[("payment_intent_id", &r.original.transaction)]);
        let list: List =
            serde_json::from_slice(&send(req).await?.1).map_err(|_| Failure::UnknownOutcome)?;
        let id = format!("refund-{}", r.id.get());
        match list.items.into_iter().find(|item| item.request_id == id) {
            Some(v) => Self::result(r, v),
            None => Ok(RefundFact::Unknown(r)),
        }
    }
}
