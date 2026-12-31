use crate::{Dimension, Funding, PricingError, Rate};
use core_types::{AccountId, Amount};

/// A billable call may use either a subscription or a wallet. Only the
/// transaction taking the funds can tell which one was actually reserved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FundingMode {
    Billable,
    MeterOnly,
}

impl Funding {
    pub fn mode(&self) -> FundingMode {
        match self {
            Self::Wallet(_) | Self::Subscription { .. } => FundingMode::Billable,
            Self::MeterOnly => FundingMode::MeterOnly,
        }
    }
}

pub struct HoldPlan {
    pub funding: FundingMode,
    pub target: Amount,
}

pub fn reserve(
    rate: &Rate,
    bound: u32,
    dimension: &Dimension,
    funding: FundingMode,
) -> Result<HoldPlan, PricingError> {
    let mut target = rate.maximum(bound)?;
    // Zero-duration cache reads and deletes still need a provisional hold.
    if target.atoms() == 0 && *dimension == Dimension::CacheStorage {
        target =
            Amount::from_atoms(target.currency().clone(), 1).map_err(|_| PricingError::Overflow)?;
    }
    if target.atoms() <= 0 {
        return Err(PricingError::InvalidRule);
    }
    Ok(HoldPlan { funding, target })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldChange {
    Extend,
    Replace(AccountId),
}

/// An absolute target, never a delta. Only adjust_hold knows the locked
/// high-water mark and the actual wallet and window lines to move.
pub struct HoldAdjustment {
    pub target: Amount,
    pub replacement: Option<AccountId>,
}

pub fn change_hold(
    rate: &Rate,
    bound: u32,
    change: HoldChange,
) -> Result<HoldAdjustment, PricingError> {
    let target = rate.maximum(bound)?;
    if target.atoms() < 0 {
        return Err(PricingError::InvalidRule);
    }
    let replacement = match change {
        HoldChange::Extend => None,
        HoldChange::Replace(account) => Some(account),
    };
    Ok(HoldAdjustment {
        target,
        replacement,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PriceStep, charge::usd};

    fn rate() -> Rate {
        Rate {
            unit: "2".into(),
            output_unit: None,
            cached_unit: None,
            flex_multiplier: None,
            denominator: 1,
            factors: vec![],
            steps: vec![PriceStep {
                units_from: 10,
                unit_price: "1".into(),
            }],
        }
    }

    #[test]
    fn cache_minimum_is_provisional() {
        let plan = reserve(&rate(), 0, &Dimension::CacheStorage, FundingMode::MeterOnly).unwrap();
        assert_eq!(plan.target.atoms(), 1);
        assert_eq!(plan.funding, FundingMode::MeterOnly);
        assert_eq!(
            change_hold(&rate(), 0, HoldChange::Extend)
                .unwrap()
                .target
                .atoms(),
            0
        );
        assert!(reserve(&rate(), 0, &Dimension::TotalTokens, FundingMode::Billable).is_err());
    }

    #[test]
    fn replacing_and_extending_use_the_same_peak_before_a_discount() {
        let account = AccountId::try_from(12).unwrap();
        let extend = change_hold(&rate(), 10, HoldChange::Extend).unwrap();
        let replace = change_hold(&rate(), 10, HoldChange::Replace(account)).unwrap();
        assert_eq!(extend.target, usd("18").unwrap());
        assert_eq!(replace.target, extend.target);
        assert_eq!(extend.replacement, None);
        assert_eq!(replace.replacement, Some(account));
    }
}
