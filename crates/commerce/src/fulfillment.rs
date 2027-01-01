use core_types::{ItemId, OrderId, SettlementId};
use ledger::{Benefit, BenefitPlan};

pub enum FulfillmentState {
    Pending,
    PausedForRefund,
    Granted(SettlementId),
    Failed,
    Review,
}

pub struct Fulfillment {
    pub order: OrderId,
    pub item: ItemId,
    pub benefit: Benefit,
    pub state: FulfillmentState,
}

pub struct Fulfill {
    pub order: OrderId,
    pub generation: u64,
    pub operation: u64,
}

pub struct Fulfilled {
    pub order: OrderId,
    pub items: Vec<Fulfillment>,
}

pub enum FulfillError {
    NotPaid,
    RefundPending,
    Stale,
    InvalidBenefit,
    CommitUnknown,
    Unavailable,
}

pub fn plan(item: &Fulfillment) -> Result<BenefitPlan, FulfillError> {
    match item.state {
        FulfillmentState::PausedForRefund => return Err(FulfillError::RefundPending),
        FulfillmentState::Pending | FulfillmentState::Failed => {}
        _ => return Err(FulfillError::Stale),
    }
    ledger::grant(
        ledger::GrantSource::Order {
            order: item.order,
            item: item.item,
        },
        item.benefit.clone(),
    )
    .map_err(|_| FulfillError::InvalidBenefit)
}

pub enum Voucher {
    Capacity(i32),
    Subscription { group: i64, days: i32 },
    Wallet,
}

impl Voucher {
    pub fn from_terms(
        capacity: Option<i32>,
        group: Option<i64>,
        days: Option<i32>,
    ) -> Option<Self> {
        match (capacity, group, days) {
            (Some(delta), None, None) => Some(Self::Capacity(delta)),
            (None, Some(group), Some(days)) => Some(Self::Subscription { group, days }),
            (None, None, None) => Some(Self::Wallet),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_types::{GroupId, RefundId};
    use ledger::{
        FeeKind, GrantSource, OriginalGrant, ReverseAction, ReverseError, charge::usd, reverse,
    };

    fn order(benefit: Benefit) -> Fulfillment {
        Fulfillment {
            order: OrderId::try_from(1).unwrap(),
            item: ItemId::try_from(2).unwrap(),
            benefit,
            state: FulfillmentState::Pending,
        }
    }

    fn refund() -> ReverseAction {
        ReverseAction::Refund(RefundId::try_from(3).unwrap())
    }

    #[test]
    fn principal_and_reversal_link_to_their_original_business() {
        let principal = |n| Benefit::Principal(usd(n).unwrap());
        let item = order(principal("10"));
        let Ok(grant) = plan(&item) else {
            panic!("valid principal")
        };
        assert!(
            matches!(grant.source, Some(GrantSource::Order { order, item: id }) if order == item.order && id == item.item)
        );
        assert_eq!(grant.entries.len(), 1);
        assert!(matches!(grant.entries[0].kind, FeeKind::Principal));
        assert_eq!(grant.entries[0].amount, usd("10").unwrap());
        let original = OriginalGrant {
            settlement: SettlementId::try_from(4).unwrap(),
            benefit: grant.benefit,
            recovered: principal("6"),
        };
        let reversal = reverse(&original, refund(), principal("4")).unwrap();
        assert!(reversal.source.is_none());
        assert_eq!(reversal.entries.len(), 1);
        let entry = &reversal.entries[0];
        assert!(matches!(entry.kind, FeeKind::Reversal));
        assert_eq!(entry.original, Some(original.settlement));
        assert_eq!(entry.amount, usd("-4").unwrap());
        assert!(matches!(
            reverse(&original, refund(), principal("5")),
            Err(ReverseError::ExceedsRemaining)
        ));
    }

    #[test]
    fn subscription_days_do_not_create_wallet_entries() {
        let days = |days| Benefit::Subscription {
            group: GroupId::try_from(1).unwrap(),
            days,
        };
        let mut item = order(days(10));
        let Ok(grant) = plan(&item) else {
            panic!("valid subscription")
        };
        assert!(grant.entries.is_empty());
        let original = OriginalGrant {
            settlement: SettlementId::try_from(4).unwrap(),
            benefit: grant.benefit,
            recovered: days(6),
        };
        assert!(
            reverse(&original, refund(), days(4))
                .unwrap()
                .entries
                .is_empty()
        );
        assert!(matches!(
            reverse(&original, refund(), days(5)),
            Err(ReverseError::ExceedsRemaining)
        ));
        item.state = FulfillmentState::PausedForRefund;
        assert!(matches!(plan(&item), Err(FulfillError::RefundPending)));
    }
}
