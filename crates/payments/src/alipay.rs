use super::*;
use crypto::{Private, Public};
use serde_json::value::RawValue;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alipay {
    pub app_id: String,
    private_key: Private,
    platform_key: Public,
    #[serde(default)]
    mobile: bool,
}

impl Alipay {
    fn fields(&self, method: &str, business: Value) -> Form {
        let time = (Utc::now() + chrono::Duration::hours(8))
            .format("%Y-%m-%d %H:%M:%S")
            .to_string();
        Form::from([
            ("app_id".into(), self.app_id.clone()),
            ("method".into(), method.into()),
            ("format".into(), "JSON".into()),
            ("charset".into(), "utf-8".into()),
            ("sign_type".into(), "RSA2".into()),
            ("timestamp".into(), time),
            ("version".into(), "1.0".into()),
            ("biz_content".into(), business.to_string()),
        ])
    }
    fn sign(&self, fields: &mut Form) -> Result<(), Failure> {
        let signature = self.private_key.sign(canonical(fields, false).as_bytes())?;
        fields.insert("sign".into(), signature);
        Ok(())
    }
    fn call<'a>(
        &'a self,
        rail: &Rail,
        mut fields: Form,
    ) -> Result<impl Future<Output = Result<Value, Failure>> + use<'a>, Failure> {
        let key = format!("{}_response", fields["method"].replace('.', "_"));
        self.sign(&mut fields)?;
        let response = prepare(
            rail.client
                .post(format!("{}/gateway.do", rail.base))
                .form(&fields),
        )?;
        Ok(async move {
            let (_, data) = response.await?;
            let response: BTreeMap<String, &RawValue> =
                serde_json::from_slice(&data).map_err(|_| Failure::UnknownOutcome)?;
            let signature: String =
                serde_json::from_str(response.get("sign").ok_or(Failure::UnknownOutcome)?.get())
                    .map_err(|_| Failure::UnknownOutcome)?;
            let raw = response.get(&key).ok_or(Failure::UnknownOutcome)?.get();
            self.platform_key
                .verify(raw.as_bytes(), &signature)
                .map_err(|_| Failure::UnknownOutcome)?;
            let result: Value = serde_json::from_str(raw).map_err(|_| Failure::UnknownOutcome)?;
            if result["code"] != "10000" {
                return Err(Failure::UnknownOutcome);
            }
            Ok(result)
        })
    }
    pub async fn create(&self, rail: &Rail, o: ChargeRequest) -> Result<Checkout, Failure> {
        let id = o.order.get().to_string();
        let mut business = json!({"out_trade_no":id,"total_amount":decimal(o.amount.minor_units),"subject":rail.product.title,"seller_id":rail.instance.merchant});
        let method = if self.mobile {
            business["product_code"] = json!("QUICK_WAP_WAY");
            "alipay.trade.wap.pay"
        } else {
            "alipay.trade.precreate"
        };
        let mut fields = self.fields(method, business);
        fields.insert("notify_url".into(), rail.notify.clone());
        let action = if self.mobile {
            fields.insert(
                "return_url".into(),
                format!("{}/checkout/{id}", rail.origin),
            );
            self.sign(&mut fields)?;
            CheckoutAction::Redirect(format!(
                "{}/gateway.do?{}",
                rail.base,
                serde_urlencoded::to_string(fields).map_err(|_| Failure::Rejected)?
            ))
        } else {
            let v = self.call(rail, fields)?.await?;
            if v["out_trade_no"] != id {
                return Err(Failure::Rejected);
            }
            CheckoutAction::QrCode(field(&v, "qr_code")?.into())
        };
        Ok(Checkout {
            remote: None,
            action,
        })
    }
    pub fn verify(&self, rail: &Rail, n: &BoundedNotice) -> Result<VerifiedFact, Invalid> {
        let fields = form(&n.body)?;
        let get = |k: &str| fields.get(k).map(String::as_str).ok_or(Invalid::Malformed);
        if get("sign_type")? != "RSA2" {
            return Err(Invalid::Invalid);
        }
        self.platform_key
            .verify(canonical(&fields, true).as_bytes(), get("sign")?)?;
        if get("app_id")? != self.app_id || get("seller_id")? != rail.instance.merchant {
            return Err(Invalid::WrongMerchant);
        }
        if !matches!(get("trade_status")?, "TRADE_SUCCESS" | "TRADE_FINISHED") {
            return Err(Invalid::Unsupported);
        }
        rail.paid(
            get("out_trade_no")?,
            None,
            get("trade_no")?,
            minor(get("total_amount")?)?,
            "CNY",
            ConfirmationSource::Notification,
        )
    }
    pub async fn query(&self, rail: &Rail, r: ChargeRef) -> Result<VerifiedFact, Failure> {
        let id = r.order.get().to_string();
        let v = self
            .call(
                rail,
                self.fields("alipay.trade.query", json!({"out_trade_no":id})),
            )?
            .await?;
        if v["out_trade_no"] != id
            || v.get("seller_id")
                .is_some_and(|m| m != &rail.instance.merchant)
        {
            return Err(Failure::Rejected);
        }
        match field(&v, "trade_status")? {
            "TRADE_CLOSED" => Ok(VerifiedFact::Closed(r)),
            "TRADE_SUCCESS" | "TRADE_FINISHED" => rail
                .paid(
                    &id,
                    None,
                    field(&v, "trade_no")?,
                    minor(field(&v, "total_amount")?).map_err(|_| Failure::Rejected)?,
                    "CNY",
                    ConfirmationSource::Query,
                )
                .map_err(|_| Failure::Rejected),
            _ => Ok(VerifiedFact::Pending(r)),
        }
    }
    pub fn refund(
        &self,
        rail: &Rail,
        r: RefundRef,
        amount: Option<Tender>,
    ) -> Result<PreparedRefund<'_>, Failure> {
        let id = r.id.get().to_string();
        let mut biz = json!({"trade_no":r.original.transaction,"out_request_no":id});
        let method = if let Some(a) = &amount {
            biz["refund_amount"] = json!(decimal(a.minor_units));
            "alipay.trade.refund"
        } else {
            "alipay.trade.fastpay.refund.query"
        };
        let response = self.call(rail, self.fields(method, biz))?;
        Ok(Box::pin(async move {
            let v = response.await?;
            if v["trade_no"] != r.original.transaction {
                return Err(Failure::Rejected);
            }
            if amount.is_some() {
                if v["fund_change"] != "Y" {
                    return Ok(RefundFact::Pending(r));
                }
            } else if v["out_request_no"] != id || v["refund_status"] != "REFUND_SUCCESS" {
                return Ok(RefundFact::Unknown(r));
            }
            let mut actual = r.original.amount.clone();
            actual.minor_units = minor(field(
                &v,
                if amount.is_some() {
                    "refund_fee"
                } else {
                    "refund_amount"
                },
            )?)
            .map_err(|_| Failure::UnknownOutcome)?;
            Ok(RefundFact::Completed(r, actual))
        }))
    }
}
