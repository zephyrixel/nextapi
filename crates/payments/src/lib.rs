//! Payment clients own the protocol. Only the order service may credit a wallet.
use RailError as Failure;
use VerifyError as Invalid;
use chrono::Utc;
use commerce::*;
use core_types::{Currency, InstantUtc, OrderId};
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

mod airwallex;
mod alipay;
mod crypto;
mod easypay;
mod product;
#[cfg(feature = "fixtures")]
pub mod simulated;
pub use product::Product;
mod stripe;
mod wxpay;

const WECHAT_JSAPI_INSTANCE: u64 = 5;

pub fn requires_wechat_authorization(instance: i64, prepay_dispatched: bool) -> bool {
    u64::try_from(instance) == Ok(WECHAT_JSAPI_INSTANCE) && !prepay_dispatched
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    merchant: String,
    revision: u64,
    api_base: String,
    pub currency: String,
    pub price_minor: i64,
    accepts_new: bool,
    product: Option<Product>,
    daily_limit_minor: Option<i64>,
    channel: Channel,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Channel {
    Stripe(stripe::Stripe),
    Alipay(alipay::Alipay),
    Wxpay(wxpay::Wxpay),
    Easypay(easypay::Easypay),
    Airwallex(airwallex::Airwallex),
}

pub struct Rail {
    pub instance: Instance,
    pub price: Tender,
    pub method: &'static str,
    pub product: Product,
    pub product_revision: String,
    pub daily_limit_minor: Option<i64>,
    base: String,
    notify: String,
    origin: String,
    client: Client,
    channel: Channel,
}

/// Only one revision may accept new purchases of a given product per method.
/// Older revisions remain available to verify notifications and issue refunds.
pub fn configure(
    configs: Vec<Config>,
    origin: &str,
    local: bool,
) -> Result<std::sync::Arc<[Rail]>, &'static str> {
    let mut rails = Vec::new();
    let mut revisions = std::collections::BTreeSet::new();
    let mut active = BTreeMap::new();
    for item in configs {
        let rail = Rail::new(item, origin, local).map_err(|_| "invalid payment configuration")?;
        if !revisions.insert((rail.method, rail.instance.revision))
            || (rail.instance.accepts_new
                && active
                    .insert(
                        (rail.method, rail.product.id.clone()),
                        rail.product_revision.clone(),
                    )
                    .is_some_and(|old| old != rail.product_revision))
        {
            return Err("ambiguous payment configuration");
        }
        rails.push(rail);
    }
    Ok(rails.into())
}

impl Rail {
    pub fn new(config: Config, origin: &str, local: bool) -> Result<Self, Failure> {
        let (id, method, kind) = match &config.channel {
            Channel::Stripe(c) if !c.secret.is_empty() && !c.webhook_secret.is_empty() => {
                (6, "stripe", RailKind::Stripe)
            }
            Channel::Alipay(c) if !c.app_id.is_empty() => (3, "alipay", RailKind::Alipay),
            Channel::Wxpay(c)
                if c.api_key.len() == 32
                    && !c.app_id.is_empty()
                    && !c.serial.is_empty()
                    && !c.platform_serial.is_empty() =>
            {
                match &c.jsapi {
                    Some(js) if js.valid(local) => {
                        (WECHAT_JSAPI_INSTANCE, "wxpay_jsapi", RailKind::Wxpay)
                    }
                    None => (4, "wxpay_native", RailKind::Wxpay),
                    _ => return Err(Failure::Rejected),
                }
            }
            Channel::Easypay(c) if !c.secret.is_empty() && !c.payment_type.is_empty() => {
                (2, "easypay", RailKind::Easypay)
            }
            Channel::Airwallex(c)
                if !c.client_id.is_empty()
                    && !c.api_key.is_empty()
                    && !c.webhook_secret.is_empty() =>
            {
                (7, "airwallex", RailKind::Airwallex)
            }
            _ => return Err(Failure::Rejected),
        };
        let (product, product_revision) = Product::resolve(&config)?;
        if config.merchant.trim().is_empty()
            || config
                .daily_limit_minor
                .is_some_and(|n| n < config.price_minor)
            || config.revision == 0
            || config.revision > i64::MAX as u64
            || !(1..=999_999_999_999).contains(&config.price_minor)
            || !matches!(config.currency.as_str(), "USD" | "CNY")
            || matches!(kind, RailKind::Wxpay | RailKind::Alipay | RailKind::Easypay)
                && config.currency != "CNY"
        {
            return Err(Failure::Rejected);
        }
        let url = outbound::endpoint(&config.api_base, local).ok_or(Failure::Rejected)?;
        if url.origin().ascii_serialization() != config.api_base {
            return Err(Failure::Rejected);
        }
        let client = outbound::client(Duration::from_secs(12)).map_err(|_| Failure::Unavailable)?;
        let instance = Instance {
            id: InstanceId(id),
            kind,
            merchant: config.merchant,
            revision: config.revision,
            accepts_new: config.accepts_new,
            remaining: None,
        };
        let price = Tender {
            currency: Currency::parse(&config.currency).map_err(|_| Failure::Rejected)?,
            minor_units: config.price_minor.into(),
            scale: 2,
        };
        Ok(Self {
            instance,
            price,
            method,
            product,
            product_revision,
            daily_limit_minor: config.daily_limit_minor,
            base: config.api_base,
            notify: format!("{origin}/payments/{method}/{}/notify", config.revision),
            origin: origin.into(),
            client,
            channel: config.channel,
        })
    }
    fn owns(&self, reference: &ChargeRef) -> bool {
        reference.instance == self.instance.id && reference.merchant == self.instance.merchant
    }
    pub fn reference(&self, order: OrderId, remote: Option<String>) -> ChargeRef {
        ChargeRef {
            order,
            merchant: self.instance.merchant.clone(),
            instance: self.instance.id,
            remote,
        }
    }
    fn paid(
        &self,
        order: &str,
        remote: Option<String>,
        transaction: &str,
        minor: i128,
        currency: &str,
        source: ConfirmationSource,
    ) -> Result<VerifiedFact, Invalid> {
        if !valid_id(transaction)
            || minor != self.price.minor_units
            || currency != self.price.currency.code()
        {
            return Err(Invalid::Invalid);
        }
        let order = order
            .parse::<i64>()
            .ok()
            .and_then(|v| OrderId::try_from(v).ok())
            .ok_or(Invalid::Malformed)?;
        Ok(VerifiedFact::Paid(Receipt {
            charge: self.reference(order, remote),
            transaction: transaction.into(),
            amount: self.price.clone(),
            source,
            confirmed_at: InstantUtc::from_micros(Utc::now().timestamp_micros())
                .map_err(|_| Invalid::Unavailable)?,
        }))
    }
    fn validate_refund(&self, r: &RefundRef) -> Result<(), Failure> {
        if !self.owns(&r.original.charge)
            || r.original.amount != self.price
            || !valid_id(&r.original.transaction)
        {
            return Err(Failure::Rejected);
        }
        Ok(())
    }
}

impl PaymentRail for Rail {
    fn instance(&self) -> &Instance {
        &self.instance
    }
    fn method(&self) -> &str {
        self.method
    }
    fn daily_limit(&self) -> Option<i64> {
        self.daily_limit_minor
    }
    fn price(&self) -> &Tender {
        &self.price
    }
    fn quote(&self) -> Quote {
        let i = &self.instance;
        Quote {
            product_id: self.product.id.clone(),
            product_revision: self.product_revision.clone(),
            title: self.product.title.clone(),
            principal_minor: self.product.principal_minor,
            bonus_minor: self.product.bonus_minor,
            rate_ppm: self.product.rate_ppm,
            fee_bps: self.product.fee_bps,
            timeout_minutes: self.product.timeout_minutes,
            instance_id: i.id.0 as i64,
            merchant: i.merchant.clone(),
            revision: i.revision as i64,
            currency: self.price.currency.code().into(),
            minor: self.price.minor_units as i64,
        }
    }

    async fn create(&self, o: ChargeRequest) -> Result<Checkout, Failure> {
        if !self.instance.accepts_new
            || o.amount != self.price
            || o.expires_at.as_micros() <= Utc::now().timestamp_micros()
        {
            return Err(Failure::Rejected);
        }
        match &self.channel {
            Channel::Stripe(c) => c.create(self, o).await,
            Channel::Airwallex(c) => c.create(self, o).await,
            Channel::Easypay(c) => c.create(self, o),
            Channel::Alipay(c) => c.create(self, o).await,
            Channel::Wxpay(c) => c.create(self, o).await,
        }
    }
    async fn verify(&self, n: BoundedNotice) -> Result<NoticeEvidence, Invalid> {
        if n.body.len() > 256 * 1024
            || n.raw_query.len() > 8192
            || n.headers.len() > 128
            || !matches!(self.channel, Channel::Easypay(_))
                && (!matches!(n.method, NoticeMethod::Post) || !n.raw_query.is_empty())
        {
            return Err(Invalid::Malformed);
        }
        let fact = match &self.channel {
            Channel::Stripe(c) => c.verify(self, &n)?,
            Channel::Airwallex(c) => c.verify(self, &n)?,
            Channel::Easypay(c) => c.verify(self, &n).await?,
            Channel::Alipay(c) => c.verify(self, &n)?,
            Channel::Wxpay(c) => c.verify(self, &n)?,
        };
        Ok(NoticeEvidence::Verified(fact))
    }
    async fn query(&self, r: ChargeRef) -> Result<VerifiedFact, Failure> {
        if !self.owns(&r) {
            return Err(Failure::Rejected);
        }
        match &self.channel {
            Channel::Stripe(c) => c.query(self, r).await,
            Channel::Airwallex(c) => c.query(self, r).await,
            Channel::Easypay(c) => c.query(self, r).await,
            Channel::Alipay(c) => c.query(self, r).await,
            Channel::Wxpay(c) => c.query(self, r).await,
        }
    }
    async fn prepare_refund(&self, r: RefundRequest) -> Result<PreparedRefund<'_>, Failure> {
        self.validate_refund(&r.action)?;
        if r.amount.currency != self.price.currency
            || r.amount.scale != 2
            || !(1..=self.price.minor_units).contains(&r.amount.minor_units)
        {
            return Err(Failure::Rejected);
        }
        match &self.channel {
            Channel::Stripe(c) => c.refund(self, r),
            Channel::Airwallex(c) => c.refund(self, r).await,
            Channel::Easypay(c) => c.refund(self, r),
            Channel::Alipay(c) => c.refund(self, r.action, Some(r.amount)),
            Channel::Wxpay(c) => c.refund(self, r.action, Some(r.amount)),
        }
    }
    async fn query_refund(&self, r: RefundRef) -> Result<RefundFact, Failure> {
        self.validate_refund(&r)?;
        match &self.channel {
            Channel::Stripe(c) => c.query_refund(self, r).await,
            Channel::Airwallex(c) => c.query_refund(self, r).await,
            Channel::Easypay(_) => Ok(RefundFact::Unknown(r)),
            Channel::Alipay(c) => c.refund(self, r, None)?.await,
            Channel::Wxpay(c) => c.refund(self, r, None)?.await,
        }
    }
    fn acknowledge(&self, outcome: NoticeOutcome) -> RailReply {
        let (status, content_type, body) = match (&self.channel, outcome) {
            (Channel::Alipay(_) | Channel::Easypay(_), NoticeOutcome::Persisted) => {
                (200, "text/plain", "success")
            }
            (_, NoticeOutcome::Persisted) => (204, "text/plain", ""),
            (Channel::Wxpay(_), NoticeOutcome::Retry) => (
                500,
                "application/json",
                r#"{"code":"FAIL","message":"retry"}"#,
            ),
            (_, NoticeOutcome::Retry) => (503, "text/plain", "fail"),
            (_, NoticeOutcome::Rejected) => (400, "text/plain", "fail"),
        };
        RailReply {
            status,
            content_type: content_type.into(),
            body: body.as_bytes().into(),
        }
    }
}

fn valid_id(s: &str) -> bool {
    (1..=256).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

type Response = (reqwest::header::HeaderMap, Vec<u8>);

// Building never sends. Refunds can persist their dispatch decision between
// preparing a complete request and polling the response future.
fn prepare(
    req: RequestBuilder,
) -> Result<impl Future<Output = Result<Response, Failure>>, Failure> {
    let (client, request) = req.build_split();
    let request = request.map_err(|_| Failure::Rejected)?;
    Ok(async move {
        let mut res = client
            .execute(request)
            .await
            .map_err(|_| Failure::UnknownOutcome)?;
        if !res.status().is_success() {
            return Err(Failure::UnknownOutcome);
        }
        let mut data = Vec::new();
        while let Some(part) = res.chunk().await.map_err(|_| Failure::UnknownOutcome)? {
            if data.len() + part.len() > 512 * 1024 {
                return Err(Failure::UnknownOutcome);
            }
            data.extend_from_slice(&part);
        }
        Ok((std::mem::take(res.headers_mut()), data))
    })
}
async fn send(req: RequestBuilder) -> Result<Response, Failure> {
    prepare(req)?.await
}

fn json_response(
    req: RequestBuilder,
) -> Result<impl Future<Output = Result<Value, Failure>>, Failure> {
    let response = prepare(req)?;
    Ok(
        async move { serde_json::from_slice(&response.await?.1).map_err(|_| Failure::UnknownOutcome) },
    )
}
fn string<'a>(v: &'a Value, key: &str) -> Result<&'a str, Invalid> {
    v[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(Invalid::Malformed)
}
fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str, Failure> {
    string(v, key).map_err(|_| Failure::UnknownOutcome)
}
fn header<'a>(notice: &'a BoundedNotice, name: &str) -> Result<&'a str, Invalid> {
    let mut values = notice
        .headers
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name));
    let value = values.next().ok_or(Invalid::Malformed)?;
    if values.next().is_some() {
        return Err(Invalid::Malformed);
    }
    std::str::from_utf8(&value.1).map_err(|_| Invalid::Malformed)
}
fn decimal(minor: i128) -> String {
    format!("{}.{:02}", minor / 100, minor % 100)
}
fn minor(value: &str) -> Result<i128, Invalid> {
    let (whole, frac) = value.split_once('.').unwrap_or((value, ""));
    if whole.is_empty()
        || whole.len() > 14
        || frac.len() > 2
        || !whole
            .bytes()
            .chain(frac.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return Err(Invalid::Malformed);
    }
    format!("{whole}{frac:0<2}")
        .parse()
        .map_err(|_| Invalid::Malformed)
}
type Form = BTreeMap<String, String>;
fn form(bytes: &[u8]) -> Result<Form, Invalid> {
    let pairs: Vec<(String, String)> =
        serde_urlencoded::from_bytes(bytes).map_err(|_| Invalid::Malformed)?;
    let mut fields = Form::new();
    for (name, value) in pairs {
        if name.is_empty()
            || value.contains(char::REPLACEMENT_CHARACTER)
            || fields.insert(name, value).is_some()
        {
            return Err(Invalid::Malformed);
        }
    }
    Ok(fields)
}
fn canonical(fields: &Form, notice: bool) -> String {
    fields
        .iter()
        .filter(|(k, v)| !v.is_empty() && *k != "sign" && !(notice && *k == "sign_type"))
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_ambiguous_forms_and_fractional_minor_units() {
        for text in ["1.009", "1e2", "-1", "1,00", " 1", "NaN"] {
            assert!(minor(text).is_err())
        }
        assert_eq!(minor("12.5").unwrap(), 1250);
        assert_eq!(minor("12.05").unwrap(), 1205);
        assert!(form(b"amount=1&%61mount=2").is_err());
    }
}
