use chrono::{DateTime, Utc};
use core_types::{InstantUtc, OrderId, UserId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderState {
    Pending,
    Cancelled,
    Expired,
    Paid,
    Late,
}

impl OrderState {
    pub fn at<T: Ord>(
        paid_at: Option<T>,
        cancelled_at: Option<T>,
        expires_at: T,
        observed_at: T,
    ) -> Self {
        match paid_at {
            Some(paid) if cancelled_at.is_some() || paid >= expires_at => Self::Late,
            Some(_) => Self::Paid,
            None if cancelled_at.is_some() => Self::Cancelled,
            None if observed_at >= expires_at => Self::Expired,
            None => Self::Pending,
        }
    }

    pub fn paid(self) -> bool {
        matches!(self, Self::Paid | Self::Late)
    }
}

#[derive(Clone, Copy)]
pub struct Place<'a> {
    pub buyer: UserId,
    pub authority_revision: i64,
    pub product_id: &'a str,
    pub product_revision: &'a str,
    pub method: &'a str,
}

pub struct Publication {
    pub method: String,
    pub product: String,
    pub base_revision: String,
    pub revision: i64,
    pub title: String,
    pub bonus_minor: i64,
    pub enabled: bool,
}

impl Publication {
    pub fn applies_to(&self, base: &str) -> bool {
        self.enabled && self.base_revision == base
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Quote {
    pub product_id: String,
    pub product_revision: String,
    pub title: String,
    pub principal_minor: i64,
    pub bonus_minor: i64,
    pub rate_ppm: i64,
    pub fee_bps: i32,
    pub timeout_minutes: i32,
    pub instance_id: i64,
    pub merchant: String,
    pub revision: i64,
    pub currency: String,
    pub minor: i64,
}

impl Quote {
    pub fn credit_minor(&self) -> Option<i64> {
        self.principal_minor.checked_add(self.bonus_minor)
    }

    pub fn published(mut self, publication: Option<&Publication>) -> Option<Self> {
        if let Some(p) = publication {
            if !p.applies_to(&self.product_revision) {
                return None;
            }
            self.bonus_minor = p.bonus_minor;
            self.title.clone_from(&p.title);
            self.product_revision = format!("{}:{}", p.revision, p.base_revision);
        }
        Some(self)
    }
}

pub enum Offers {
    Simulated,
    Published(Vec<(Quote, Option<i64>)>),
}

impl Place<'_> {
    pub fn accepts(&self, product: &str, revision: &str) -> bool {
        self.product_id == product && self.product_revision == revision
    }

    /// Cancelled checkouts can still be paid. Count them in the issued amount.
    /// Prefer the least issued amount, breaking ties by rail revision.
    pub fn select(
        &self,
        instance: i64,
        offers: Vec<(Quote, Option<i64>)>,
        publication: Option<&Publication>,
        issued: &[(i64, i64)],
    ) -> Option<(usize, Quote)> {
        offers
            .into_iter()
            .enumerate()
            .filter(|(_, (quote, _))| quote.instance_id == instance)
            .filter_map(|(index, (quote, limit))| {
                let quote = quote.published(publication)?;
                if !self.accepts(&quote.product_id, &quote.product_revision) {
                    return None;
                }
                let used = issued
                    .iter()
                    .find(|(rev, _)| *rev == quote.revision)
                    .map_or(0, |(_, amount)| *amount);
                let total = used.checked_add(quote.minor)?;
                limit
                    .is_none_or(|max| total <= max)
                    .then_some((index, quote, used))
            })
            .min_by_key(|(_, quote, used)| (*used, quote.revision))
            .map(|(index, quote, _)| (index, quote))
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum Placed {
    New {
        order: OrderId,
        offer: Option<usize>,
        expires_at: InstantUtc,
    },
    Existing(OrderId),
}

pub fn valid_product_edit(title: &str, principal: i64, bonus: i64) -> bool {
    !title.trim().is_empty()
        && title.len() <= 96
        && !title.chars().any(char::is_control)
        && (0..=principal).contains(&bonus)
}

pub fn tier_tender(
    principal: i64,
    currency: &str,
    rate: i64,
    fee: i32,
    timeout: i32,
) -> Option<i64> {
    if !(1..=999_999_999_999).contains(&principal)
        || !(1..=1_000_000_000).contains(&rate)
        || (currency == "USD" && rate != 1_000_000)
        || !(0..=10_000).contains(&fee)
        || !(1..=1440).contains(&timeout)
    {
        return None;
    }
    let numerator = i128::from(principal) * i128::from(rate) * i128::from(10_000 + fee);
    i64::try_from((numerator + 9_999_999_999) / 10_000_000_000).ok()
}

pub struct Summary {
    pub id: i64,
    pub product: String,
    pub minor_units: i64,
    pub currency: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
}

pub struct Order {
    pub summary: Summary,
    pub state: OrderState,
    pub next_action: Option<NextAction>,
}

pub struct PlacedOrder {
    pub order: Order,
    pub pending_external_action: bool,
}

impl Order {
    pub fn placed(self, channel_configured: bool) -> PlacedOrder {
        PlacedOrder {
            pending_external_action: channel_configured
                && self
                    .next_action
                    .as_ref()
                    .is_some_and(NextAction::is_pending),
            order: self,
        }
    }
}

impl Summary {
    /// List and detail use the same cutoff. Only a pending order can expose an action.
    pub fn at(self, at: DateTime<Utc>) -> Order {
        let state = self.state(at);
        Order {
            summary: self,
            state,
            next_action: (state == OrderState::Pending)
                .then_some(NextAction::Checkout(crate::CheckoutAction::Pending)),
        }
    }

    pub fn state(&self, at: DateTime<Utc>) -> OrderState {
        OrderState::at(self.paid_at, self.cancelled_at, self.expires_at, at)
    }

    pub fn revision(&self) -> i32 {
        1 + i32::from(self.paid_at.is_some()) + i32::from(self.cancelled_at.is_some())
    }
}

pub struct Query {
    pub before: Option<i64>,
    pub at: DateTime<Utc>,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    pub paid: Option<bool>,
    pub limit: i64,
}

pub struct PendingCheckout {
    pub quote: Quote,
    pub sealed_action: Option<Vec<u8>>,
    pub prepay_dispatched: bool,
}

pub enum NextAction {
    Checkout(crate::CheckoutAction),
    WechatAuthorization,
}

impl NextAction {
    pub fn is_pending(&self) -> bool {
        matches!(self, Self::Checkout(crate::CheckoutAction::Pending))
    }
}

pub fn next_action(stored: Option<NextAction>, awaiting_wechat: bool) -> NextAction {
    match (stored, awaiting_wechat) {
        (Some(action), _) => action,
        (None, true) => NextAction::WechatAuthorization,
        (None, false) => NextAction::Checkout(crate::CheckoutAction::Pending),
    }
}
