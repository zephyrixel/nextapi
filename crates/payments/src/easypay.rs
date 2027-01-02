//! EasyPay's classic form protocol. The legacy digest alone never credits an order.
use super::*;
use md5::{Digest, Md5};
use subtle::ConstantTimeEq;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Easypay {
    pub secret: String,
    pub payment_type: String,
}

impl Easypay {
    fn sign(&self, fields: &Form) -> [u8; 16] {
        Md5::new()
            .chain_update(canonical(fields, true))
            .chain_update(&self.secret)
            .finalize()
            .into()
    }
    pub fn create(&self, rail: &Rail, o: ChargeRequest) -> Result<Checkout, Failure> {
        let mut fields = Form::from([
            ("pid".into(), rail.instance.merchant.clone()),
            ("type".into(), self.payment_type.clone()),
            ("name".into(), rail.product.title.clone()),
            ("money".into(), decimal(o.amount.minor_units)),
            ("out_trade_no".into(), o.order.get().to_string()),
            ("notify_url".into(), rail.notify.clone()),
            (
                "return_url".into(),
                format!("{}/checkout/{}", rail.origin, o.order.get()),
            ),
            ("sign_type".into(), "MD5".into()),
        ]);
        fields.insert("sign".into(), hex::encode(self.sign(&fields)));
        let encoded = serde_urlencoded::to_string(fields).map_err(|_| Failure::Rejected)?;
        Ok(Checkout {
            remote: None,
            action: CheckoutAction::Redirect(format!("{}/submit.php?{encoded}", rail.base)),
        })
    }
    pub async fn verify(&self, rail: &Rail, n: &BoundedNotice) -> Result<VerifiedFact, Invalid> {
        let fields = form(match n.method {
            NoticeMethod::Get if n.body.is_empty() => &n.raw_query,
            NoticeMethod::Post if n.raw_query.is_empty() => &n.body,
            _ => return Err(Invalid::Malformed),
        })?;
        let get = |k: &str| fields.get(k).map(String::as_str).ok_or(Invalid::Malformed);
        let sig = hex::decode(get("sign")?).map_err(|_| Invalid::Malformed)?;
        if get("sign_type")? != "MD5" || !bool::from(self.sign(&fields).as_slice().ct_eq(&sig)) {
            return Err(Invalid::Invalid);
        }
        if get("pid")? != rail.instance.merchant || get("type")? != self.payment_type {
            return Err(Invalid::WrongMerchant);
        }
        if get("trade_status")? != "TRADE_SUCCESS" {
            return Err(Invalid::Unsupported);
        }
        let fact = rail.paid(
            get("out_trade_no")?,
            None,
            get("trade_no")?,
            minor(get("money")?)?,
            "CNY",
            ConfirmationSource::Notification,
        )?;
        let VerifiedFact::Paid(receipt) = fact else {
            return Err(Invalid::Invalid);
        };
        let id = receipt.charge.order;
        let checked = self
            .query(rail, receipt.charge)
            .await
            .map_err(|_| Invalid::Unavailable)?;
        match checked {
            VerifiedFact::Paid(ref r)
                if r.transaction == receipt.transaction && r.charge.order == id =>
            {
                Ok(checked)
            }
            VerifiedFact::Pending(_) => Err(Invalid::Unavailable),
            _ => Err(Invalid::Invalid),
        }
    }
    pub async fn query(&self, rail: &Rail, r: ChargeRef) -> Result<VerifiedFact, Failure> {
        let v = json_response(rail.client.get(format!("{}/api.php", rail.base)).query(&[
            ("act", "order"),
            ("pid", &rail.instance.merchant),
            ("key", &self.secret),
            ("out_trade_no", &r.order.get().to_string()),
        ]))?
        .await?;
        if v["code"] != 1 && v["code"] != "1" {
            return Err(Failure::UnknownOutcome);
        }
        if v["pid"] != rail.instance.merchant
            && v["pid"].as_u64().map(|i| i.to_string()).as_ref() != Some(&rail.instance.merchant)
            || v["out_trade_no"].as_str() != Some(r.order.get().to_string().as_str())
            || v["type"] != self.payment_type
        {
            return Err(Failure::Rejected);
        }
        if v["status"] != 1 && v["status"] != "1" {
            return Ok(VerifiedFact::Pending(r));
        }
        rail.paid(
            field(&v, "out_trade_no")?,
            None,
            field(&v, "trade_no")?,
            minor(field(&v, "money")?).map_err(|_| Failure::Rejected)?,
            "CNY",
            ConfirmationSource::Query,
        )
        .map_err(|_| Failure::Rejected)
    }
    pub fn refund(
        &self,
        rail: &Rail,
        r: RefundRequest,
    ) -> Result<PreparedRefund<'static>, Failure> {
        let response = json_response(
            rail.client
                .post(format!("{}/api.php?act=refund", rail.base))
                .form(&[
                    ("pid", &rail.instance.merchant),
                    ("key", &self.secret),
                    ("trade_no", &r.action.original.transaction),
                    ("money", &decimal(r.amount.minor_units)),
                ]),
        )?;
        Ok(Box::pin(async move {
            let v = response.await?;
            if v["code"] == 1 || v["code"] == "1" {
                Ok(RefundFact::Completed(r.action, r.amount))
            } else {
                Ok(RefundFact::Unknown(r.action))
            }
        }))
    }
}
