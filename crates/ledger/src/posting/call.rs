use crate::{Funding, MeterSpec, PricingError, Rate, Usage};
use core_types::Amount;

/// The price version and multiplier roles frozen by the quote and attempt.
/// The member/tariff override never participates in account cost.
pub struct CallQuote {
    pub meter: MeterSpec,
    pub rate: Rate,
    pub customer_factor: String,
    pub account_multiplier: String,
    pub funding: Funding,
}

impl CallQuote {
    pub fn customer_rate(&self) -> Rate {
        self.rate.clone().with_factor(&self.customer_factor)
    }
}

/// Both amounts are signed. A subscription records a settlement without a
/// wallet entry. A meter-only call has neither.
#[derive(Debug, PartialEq, Eq)]
pub enum CallDebit {
    Wallet(Amount),
    Subscription(Amount),
}

#[derive(Debug, PartialEq, Eq)]
pub struct PostingPlan {
    pub customer_charge: Amount,
    pub account_cost: Amount,
    /// Apply to the original hold lines, including hard limits, even when
    /// there is no customer debit. The database owns the release amounts.
    pub window_usage: Amount,
    pub debit: Option<CallDebit>,
}

pub fn settle(quote: &CallQuote, usage: Usage) -> Result<PostingPlan, PricingError> {
    quote.meter.validate(&usage)?;
    let window_usage = quote
        .rate
        .charge_with(&usage, Some(&quote.customer_factor))?;
    let account_cost = quote
        .rate
        .charge_with(&usage, Some(&quote.account_multiplier))?;
    if window_usage.atoms() < 0 || account_cost.atoms() < 0 {
        return Err(PricingError::InvalidRule);
    }
    let amount = |atoms| {
        Amount::from_atoms(window_usage.currency().clone(), atoms)
            .map_err(|_| PricingError::Overflow)
    };
    let debit = || amount(-window_usage.atoms());
    let (customer_charge, debit) = match quote.funding {
        Funding::Wallet(_) => (window_usage.clone(), Some(CallDebit::Wallet(debit()?))),
        Funding::Subscription { .. } => (
            window_usage.clone(),
            Some(CallDebit::Subscription(debit()?)),
        ),
        Funding::MeterOnly => (amount(0)?, None),
    };
    Ok(PostingPlan {
        customer_charge,
        account_cost,
        window_usage,
        debit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charge::usd;
    use core_types::{GroupId, SubscriptionId, UserId};

    fn quote() -> CallQuote {
        CallQuote {
            meter: MeterSpec::TOKENS,
            rate: Rate {
                unit: "2".into(),
                output_unit: Some("3".into()),
                cached_unit: Some("0.5".into()),
                flex_multiplier: Some("0.8".into()),
                denominator: 10,
                factors: vec!["1.2".into(), "0.5".into()],
                steps: vec![],
            },
            customer_factor: "1.25".into(),
            account_multiplier: "0.5".into(),
            funding: Funding::Wallet(UserId::try_from(1).unwrap()),
        }
    }

    fn usage() -> Usage {
        Usage {
            tier: Some("flex".into()),
            total: 8,
            input: Some(6),
            cached_input: Some(2),
            cache_written: Some(1),
        }
    }

    #[test]
    fn shared_factors_and_discounts_apply_before_each_role_is_rounded() {
        let mut quote = quote();
        let wallet = settle(&quote, usage()).unwrap();
        assert_eq!(
            wallet,
            PostingPlan {
                window_usage: usd("0.9").unwrap(),
                customer_charge: usd("0.9").unwrap(),
                account_cost: usd("0.36").unwrap(),
                debit: Some(CallDebit::Wallet(usd("-0.9").unwrap())),
            }
        );
        quote.funding = Funding::Subscription {
            user: UserId::try_from(1).unwrap(),
            group: GroupId::try_from(2).unwrap(),
            root: SubscriptionId::try_from(3).unwrap(),
        };
        let subscription = settle(&quote, usage()).unwrap();
        assert_eq!(
            subscription,
            PostingPlan {
                debit: Some(CallDebit::Subscription(usd("-0.9").unwrap())),
                ..wallet
            }
        );
        quote.funding = Funding::MeterOnly;
        assert_eq!(
            settle(&quote, usage()).unwrap(),
            PostingPlan {
                customer_charge: usd("0").unwrap(),
                debit: None,
                ..subscription
            }
        );
    }

    #[test]
    fn cost_is_independent_of_the_customer_override() {
        let mut quote = quote();
        quote.customer_factor = "2".into();
        let plan = settle(&quote, usage()).unwrap();
        assert_eq!(plan.account_cost, usd("0.36").unwrap());
        assert_eq!(plan.customer_charge, usd("1.44").unwrap());
        quote.account_multiplier.clear();
        assert_eq!(settle(&quote, usage()), Err(PricingError::InvalidRule));
    }
}
