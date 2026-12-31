use crate::*;
use core_types::{Amount, Currency, InstantUtc, OrderId, UserId};

#[derive(Debug)]
pub enum PaymentIssue {
    Missing,
    Conflict,
    NoRail,
    Unavailable,
    Invalid,
}

pub(crate) fn principal(minor: i64) -> Result<Amount, PaymentIssue> {
    let usd = Currency::parse("USD").map_err(|_| PaymentIssue::Invalid)?;
    Amount::from_atoms(usd, i128::from(minor) * 1_000_000).map_err(|_| PaymentIssue::Invalid)
}

/// Only the publication's title and bonus can supersede the rail's base offer.
pub fn original<'a, R: PaymentRail>(rails: &'a [R], quote: &Quote) -> Result<&'a R, PaymentIssue> {
    rails
        .iter()
        .find(|rail| {
            let mut base = rail.quote();
            if let Some((_, revision)) = quote.product_revision.split_once(':')
                && revision == base.product_revision
            {
                base.product_revision.clone_from(&quote.product_revision);
                base.title.clone_from(&quote.title);
                base.bonus_minor = quote.bonus_minor;
            }
            base == *quote
        })
        .ok_or(PaymentIssue::NoRail)
}

pub trait OrderWriter: Sync {
    type Operation;
    type Error: From<PaymentIssue>;
    fn place(
        &self,
        op: Self::Operation,
        place: Place<'_>,
        offers: Offers,
    ) -> impl Future<Output = Result<Placed, Self::Error>> + Send;
    fn save_checkout(
        &self,
        order: OrderId,
        remote: Option<String>,
        sealed: Vec<u8>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn dispatch_wechat(
        &self,
        order: OrderId,
        browser: &[u8],
    ) -> impl Future<Output = Result<InstantUtc, Self::Error>> + Send;
}

pub struct PlaceOrder;

impl PlaceOrder {
    pub async fn execute<S: OrderWriter, R: PaymentRail>(
        store: &S,
        op: S::Operation,
        place: Place<'_>,
        rails: Option<&[R]>,
        seal: impl FnOnce(OrderId, CheckoutAction) -> Option<Vec<u8>>,
    ) -> Result<OrderId, S::Error> {
        let mut candidates = Vec::new();
        let offers = match rails {
            None => Offers::Simulated,
            Some(rails) => {
                let mut offers = Vec::new();
                for rail in rails {
                    if rail.method() == place.method && rail.instance().accepts_new {
                        let quote = rail.quote();
                        if quote.product_id == place.product_id {
                            candidates.push(rail);
                            offers.push((quote, rail.daily_limit()));
                        }
                    }
                }
                Offers::Published(offers)
            }
        };
        let (order, index, expires_at) = match store.place(op, place, offers).await? {
            Placed::Existing(order)
            | Placed::New {
                order, offer: None, ..
            } => return Ok(order),
            Placed::New {
                order,
                offer: Some(index),
                expires_at,
            } => (order, index, expires_at),
        };
        // A replay or an uncertain commit never grants another create.
        if place.method != "wxpay_jsapi" {
            let rail = candidates[index];
            let request = ChargeRequest {
                order,
                expires_at,
                amount: rail.price().clone(),
            };
            if let Ok(checkout) = rail.create(request).await {
                Self::save(store, order, checkout, seal).await?;
            }
        }
        Ok(order)
    }

    pub async fn prepay<S: OrderWriter, R: PayerRail>(
        store: &S,
        rail: &R,
        order: OrderId,
        code: &str,
        browser: &[u8],
        seal: impl FnOnce(OrderId, CheckoutAction) -> Option<Vec<u8>>,
    ) -> Result<(), S::Error> {
        let Ok(payer) = rail.wechat_payer(code).await else {
            return Ok(());
        };
        let expires_at = store.dispatch_wechat(order, browser).await?;
        let request = ChargeRequest {
            order,
            expires_at,
            amount: rail.price().clone(),
        };
        if let Ok(bridge) = rail.wechat_prepay(request, payer).await {
            let checkout = Checkout {
                remote: None,
                action: CheckoutAction::WechatBridge(bridge),
            };
            Self::save(store, order, checkout, seal).await?;
        }
        Ok(())
    }

    async fn save<S: OrderWriter>(
        store: &S,
        order: OrderId,
        checkout: Checkout,
        seal: impl FnOnce(OrderId, CheckoutAction) -> Option<Vec<u8>>,
    ) -> Result<(), S::Error> {
        let sealed = seal(order, checkout.action).ok_or(PaymentIssue::Unavailable)?;
        store.save_checkout(order, checkout.remote, sealed).await
    }
}

pub struct Charge {
    pub order: OrderId,
    pub quote: Quote,
    pub remote: Option<String>,
}

impl Charge {
    pub fn reference(&self) -> ChargeRef {
        ChargeRef {
            order: self.order,
            instance: InstanceId(self.quote.instance_id as u64),
            merchant: self.quote.merchant.clone(),
            remote: self.remote.clone(),
        }
    }
}

pub enum Evidence {
    Capture(top_up::Payment),
    External(Receipt, u64),
}

pub trait PaymentWriter: Sync {
    type Error: From<PaymentIssue> + Into<NoticeOutcome>;
    fn unpaid(
        &self,
        owner: UserId,
        order: OrderId,
    ) -> impl Future<Output = Result<Option<Charge>, Self::Error>> + Send;
    fn capture(
        &self,
        owner: UserId,
        order: OrderId,
    ) -> impl Future<Output = Result<Option<top_up::Payment>, Self::Error>> + Send;
    fn confirm(&self, evidence: Evidence) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

pub struct ConfirmPayment;

impl ConfirmPayment {
    pub async fn capture<S: PaymentWriter>(
        store: &S,
        payment: top_up::Payment,
    ) -> Result<(), S::Error> {
        store.confirm(Evidence::Capture(payment)).await
    }

    pub async fn query<S: PaymentWriter, R: PaymentRail>(
        store: &S,
        rails: Option<&[R]>,
        owner: UserId,
        order: OrderId,
    ) -> Result<(), S::Error> {
        let Some(rails) = rails else {
            if let Some(payment) = store.capture(owner, order).await? {
                Self::capture(store, payment).await?;
            }
            return Ok(());
        };
        if let Some(charge) = store.unpaid(owner, order).await? {
            let rail = original(rails, &charge.quote)?;
            if let VerifiedFact::Paid(receipt) = rail
                .query(charge.reference())
                .await
                .map_err(|_| PaymentIssue::Unavailable)?
            {
                if receipt.charge.order != order {
                    return Err(PaymentIssue::Conflict.into());
                }
                store
                    .confirm(Evidence::External(receipt, rail.instance().revision))
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn notify<S: PaymentWriter, R: PaymentRail>(
        store: &S,
        rails: &[R],
        method: &str,
        revision: Option<u64>,
        notice: BoundedNotice,
    ) -> Result<RailReply, S::Error> {
        let mut candidates = rails.iter().filter(|r| {
            r.method() == method && revision.is_none_or(|rev| rev == r.instance().revision)
        });
        let rail = candidates.next().ok_or(PaymentIssue::Missing)?;
        if candidates.next().is_some() {
            return Err(PaymentIssue::Conflict.into());
        }
        let instance = rail.instance();
        let fact = match rail.verify(notice).await {
            Ok(NoticeEvidence::Verified(fact)) => Ok(fact),
            Ok(NoticeEvidence::RequiresQuery(reference)) => {
                let order = reference.order;
                match rail.query(reference).await {
                    Ok(VerifiedFact::Paid(r)) if r.charge.order == order => {
                        Ok(VerifiedFact::Paid(r))
                    }
                    _ => Err(NoticeOutcome::Retry),
                }
            }
            Err(VerifyError::Unavailable) => Err(NoticeOutcome::Retry),
            Err(_) => Err(NoticeOutcome::Rejected),
        };
        let outcome = match fact {
            Ok(VerifiedFact::Paid(receipt)) => store
                .confirm(Evidence::External(receipt, instance.revision))
                .await
                .map_or_else(Into::into, |()| NoticeOutcome::Persisted),
            Ok(_) => NoticeOutcome::Rejected,
            Err(outcome) => outcome,
        };
        Ok(rail.acknowledge(outcome))
    }

    /// The caller holds the order and checkout locks. A duplicate never grants credit.
    pub fn plan(
        order: CreditOrder<'_>,
        checkout: &Charge,
        previous: Option<&str>,
        receipt: &Receipt,
        revision: u64,
    ) -> Result<Option<Amount>, PaymentIssue> {
        let q = &checkout.quote;
        if order.instance != q.instance_id
            || receipt.charge.order != checkout.order
            || receipt.charge.instance.0 != q.instance_id as u64
            || receipt.charge.merchant != q.merchant
            || revision != q.revision as u64
            || receipt.amount.minor_units != i128::from(q.minor)
            || receipt.amount.scale != 2
            || receipt.amount.currency.code() != q.currency
            || receipt.transaction.trim().is_empty()
            || checkout.remote.is_some() && checkout.remote != receipt.charge.remote
            || q.principal_minor.checked_add(q.bonus_minor) != Some(order.credit)
            || order.currency != "USD"
            || order.product != q.product_id
        {
            return Err(PaymentIssue::Conflict);
        }
        if order.paid {
            return if previous == Some(&receipt.transaction) {
                Ok(None)
            } else {
                Err(PaymentIssue::Conflict)
            };
        }
        principal(order.credit).map(Some)
    }
}

pub struct CreditOrder<'a> {
    pub instance: i64,
    pub product: &'a str,
    pub credit: i64,
    pub currency: &'a str,
    pub paid: bool,
}
