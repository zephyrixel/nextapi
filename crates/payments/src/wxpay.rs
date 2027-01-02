use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use crypto::{Private, Public};
use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wxpay {
    pub app_id: String,
    pub serial: String,
    pub platform_serial: String,
    pub api_key: String,
    pub jsapi: Option<Jsapi>,
    private_key: Private,
    platform_key: Public,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Jsapi {
    authorize_url: String,
    token_url: String,
    app_secret: String,
}

impl Jsapi {
    pub fn valid(&self, local: bool) -> bool {
        !self.app_secret.trim().is_empty()
            && [&self.authorize_url, &self.token_url]
                .iter()
                .all(|v| outbound::endpoint(v, local).is_some_and(|u| u.query().is_none()))
    }
}

impl Rail {
    fn jsapi(&self) -> Result<(&Wxpay, &Jsapi), Failure> {
        let Channel::Wxpay(c) = &self.channel else {
            return Err(Failure::Rejected);
        };
        Ok((c, c.jsapi.as_ref().ok_or(Failure::Rejected)?))
    }
}

impl PayerRail for Rail {
    fn wechat_url(&self, state: &str) -> Result<String, Failure> {
        let (wx, js) = self.jsapi()?;
        let mut url = reqwest::Url::parse(&js.authorize_url).map_err(|_| Failure::Rejected)?;
        url.query_pairs_mut()
            .append_pair("appid", &wx.app_id)
            .append_pair(
                "redirect_uri",
                &format!("{}/api/v2/wechat/payment/callback", self.origin),
            )
            .append_pair("response_type", "code")
            .append_pair("scope", "snsapi_base")
            .append_pair("state", state);
        url.set_fragment(Some("wechat_redirect"));
        Ok(url.into())
    }

    async fn wechat_payer(&self, code: &str) -> Result<String, Failure> {
        let (wx, js) = self.jsapi()?;
        let payload = json_response(self.client.get(&js.token_url).query(&[
            ("appid", wx.app_id.as_str()),
            ("secret", js.app_secret.as_str()),
            ("code", code),
            ("grant_type", "authorization_code"),
        ]))?
        .await?;
        let payer = field(&payload, "openid")?;
        if payload.get("errcode").is_some() || !valid_id(payer) {
            return Err(Failure::Rejected);
        }
        Ok(payer.to_owned())
    }

    async fn wechat_prepay(
        &self,
        request: ChargeRequest,
        payer: String,
    ) -> Result<Bridge, Failure> {
        let (wx, _) = self.jsapi()?;
        if request.amount != self.price
            || request.expires_at.as_micros() <= Utc::now().timestamp_micros()
        {
            return Err(Failure::Rejected);
        }
        let mut body = wx.order(self, &request)?;
        body["payer"] = json!({"openid":payer});
        let v = wx
            .call(self, "/v3/pay/transactions/jsapi", Some(body))?
            .await?;
        let prepay = field(&v, "prepay_id")?;
        if !valid_id(prepay) {
            return Err(Failure::UnknownOutcome);
        }
        let package = format!("prepay_id={prepay}");
        let timestamp = Utc::now().timestamp().to_string();
        let nonce = hex::encode(rand::random::<[u8; 16]>());
        let message = format!("{}\n{timestamp}\n{nonce}\n{package}\n", wx.app_id);
        Ok(Bridge {
            app_id: wx.app_id.clone(),
            timestamp,
            nonce,
            package,
            signature: wx.private_key.sign(message.as_bytes())?,
        })
    }
}

impl Wxpay {
    fn validate(
        &self,
        time: &str,
        nonce: &str,
        serial: &str,
        sig: &str,
        body: &[u8],
    ) -> Result<(), Invalid> {
        if serial != self.platform_serial || nonce.is_empty() {
            return Err(Invalid::Invalid);
        }
        crypto::fresh(time, false)?;
        let mut message = format!("{time}\n{nonce}\n").into_bytes();
        message.extend_from_slice(body);
        message.push(b'\n');
        self.platform_key.verify(&message, sig)
    }
    fn call<'a>(
        &'a self,
        rail: &Rail,
        path: &str,
        business: Option<Value>,
    ) -> Result<impl Future<Output = Result<Value, Failure>> + use<'a>, Failure> {
        let method = if business.is_some() {
            reqwest::Method::POST
        } else {
            reqwest::Method::GET
        };
        let body = business.map(|v| v.to_string()).unwrap_or_default();
        let time = Utc::now().timestamp();
        let nonce = hex::encode(rand::random::<[u8; 16]>());
        let message = format!("{method}\n{path}\n{time}\n{nonce}\n{body}\n");
        let signature = self.private_key.sign(message.as_bytes())?;
        let auth = format!(
            r#"WECHATPAY2-SHA256-RSA2048 mchid="{}",nonce_str="{nonce}",timestamp="{time}",serial_no="{}",signature="{signature}""#,
            rail.instance.merchant, self.serial
        );
        let response = prepare(
            rail.client
                .request(method, format!("{}{path}", rail.base))
                .header("authorization", auth)
                .header("accept", "application/json")
                .header("content-type", "application/json")
                .body(body),
        )?;
        Ok(async move {
            let (headers, data) = response.await?;
            let get = |k: &str| {
                headers
                    .get(k)
                    .and_then(|v| v.to_str().ok())
                    .ok_or(Failure::UnknownOutcome)
            };
            self.validate(
                get("wechatpay-timestamp")?,
                get("wechatpay-nonce")?,
                get("wechatpay-serial")?,
                get("wechatpay-signature")?,
                &data,
            )
            .map_err(|_| Failure::UnknownOutcome)?;
            serde_json::from_slice(&data).map_err(|_| Failure::UnknownOutcome)
        })
    }
    fn order(&self, rail: &Rail, o: &ChargeRequest) -> Result<Value, Failure> {
        let expiry = chrono::DateTime::from_timestamp_micros(o.expires_at.as_micros())
            .ok_or(Failure::Rejected)?;
        Ok(
            json!({"time_expire":expiry.to_rfc3339_opts(chrono::SecondsFormat::Secs,false),"appid":self.app_id,"mchid":rail.instance.merchant,"description":rail.product.title,
            "out_trade_no":format!("order_{}",o.order.get()),"notify_url":rail.notify,
            "amount":{"total":o.amount.minor_units,"currency":"CNY"}}),
        )
    }
    pub async fn create(&self, rail: &Rail, o: ChargeRequest) -> Result<Checkout, Failure> {
        if self.jsapi.is_some() {
            return Err(Failure::Rejected);
        }
        let body = self.order(rail, &o)?;
        let v = self
            .call(rail, "/v3/pay/transactions/native", Some(body))?
            .await?;
        Ok(Checkout {
            remote: None,
            action: CheckoutAction::QrCode(field(&v, "code_url")?.into()),
        })
    }
    fn paid(
        &self,
        rail: &Rail,
        v: &Value,
        source: ConfirmationSource,
    ) -> Result<VerifiedFact, Invalid> {
        if v["appid"] != self.app_id || v["mchid"] != rail.instance.merchant {
            return Err(Invalid::WrongMerchant);
        }
        if v["trade_state"] != "SUCCESS"
            || v["trade_type"]
                != if self.jsapi.is_some() {
                    "JSAPI"
                } else {
                    "NATIVE"
                }
        {
            return Err(Invalid::Unsupported);
        }
        rail.paid(
            string(v, "out_trade_no")?
                .strip_prefix("order_")
                .ok_or(Invalid::Invalid)?,
            None,
            string(v, "transaction_id")?,
            v["amount"]["total"]
                .as_i64()
                .ok_or(Invalid::Malformed)?
                .into(),
            string(&v["amount"], "currency")?,
            source,
        )
    }
    pub fn verify(&self, rail: &Rail, n: &BoundedNotice) -> Result<VerifiedFact, Invalid> {
        self.validate(
            header(n, "wechatpay-timestamp")?,
            header(n, "wechatpay-nonce")?,
            header(n, "wechatpay-serial")?,
            header(n, "wechatpay-signature")?,
            &n.body,
        )?;
        let event: Value = serde_json::from_slice(&n.body).map_err(|_| Invalid::Malformed)?;
        let r = &event["resource"];
        if event["event_type"] != "TRANSACTION.SUCCESS"
            || r["original_type"] != "transaction"
            || r["algorithm"] != "AEAD_AES_256_GCM"
        {
            return Err(Invalid::Unsupported);
        }
        let mut bytes = STANDARD
            .decode(string(r, "ciphertext")?)
            .map_err(|_| Invalid::Malformed)?;
        let nonce = Nonce::try_assume_unique_for_key(string(r, "nonce")?.as_bytes())
            .map_err(|_| Invalid::Malformed)?;
        let key = LessSafeKey::new(
            UnboundKey::new(&aead::AES_256_GCM, self.api_key.as_bytes())
                .map_err(|_| Invalid::Invalid)?,
        );
        let plain = key
            .open_in_place(
                nonce,
                Aad::from(r["associated_data"].as_str().unwrap_or("").as_bytes()),
                &mut bytes,
            )
            .map_err(|_| Invalid::Invalid)?;
        self.paid(
            rail,
            &serde_json::from_slice(plain).map_err(|_| Invalid::Malformed)?,
            ConfirmationSource::Notification,
        )
    }
    pub async fn query(&self, rail: &Rail, r: ChargeRef) -> Result<VerifiedFact, Failure> {
        if !valid_id(&rail.instance.merchant) {
            return Err(Failure::Rejected);
        }
        let path = format!(
            "/v3/pay/transactions/out-trade-no/order_{}?mchid={}",
            r.order.get(),
            rail.instance.merchant
        );
        let v = self.call(rail, &path, None)?.await?;
        if v["out_trade_no"].as_str() != Some(format!("order_{}", r.order.get()).as_str())
            || v["mchid"] != rail.instance.merchant
            || v["appid"] != self.app_id
        {
            return Err(Failure::Rejected);
        }
        match field(&v, "trade_state")? {
            "SUCCESS" => self
                .paid(rail, &v, ConfirmationSource::Query)
                .map_err(|_| Failure::Rejected),
            "CLOSED" | "REVOKED" => Ok(VerifiedFact::Closed(r)),
            _ => Ok(VerifiedFact::Pending(r)),
        }
    }
    pub fn refund(
        &self,
        rail: &Rail,
        r: RefundRef,
        amount: Option<Tender>,
    ) -> Result<PreparedRefund<'_>, Failure> {
        let id = format!("refund_{}", r.id.get());
        let response = if let Some(a) = amount {
            self.call(rail,"/v3/refund/domestic/refunds",Some(json!({"transaction_id":r.original.transaction,"out_refund_no":id,
                "amount":{"refund":a.minor_units,"total":r.original.amount.minor_units,"currency":"CNY"}})))?
        } else {
            self.call(rail, &format!("/v3/refund/domestic/refunds/{id}"), None)?
        };
        Ok(Box::pin(async move {
            let v = response.await?;
            if v["transaction_id"] != r.original.transaction
                || v["out_refund_no"] != id
                || v["amount"]["currency"] != "CNY"
            {
                return Err(Failure::Rejected);
            }
            Ok(match field(&v, "status")? {
                "SUCCESS" => {
                    let mut actual = r.original.amount.clone();
                    actual.minor_units = v["amount"]["refund"]
                        .as_i64()
                        .ok_or(Failure::UnknownOutcome)?
                        .into();
                    RefundFact::Completed(r, actual)
                }
                "CLOSED" => RefundFact::Failed(r),
                _ => RefundFact::Pending(r),
            })
        }))
    }
}
