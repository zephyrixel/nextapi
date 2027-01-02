use crate::{Funding, MeterSpec, PricingError, Rate};
use core_types::{AccountId, Amount, GrantId, GroupId, SubscriptionId, UserId};

/// A billable call may use either a subscription or a wallet. Only the
/// transaction taking the funds can tell which one was actually reserved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FundingMode {
    Billable,
    MeterOnly,
}

impl FundingMode {
    pub fn from_usage_only(usage_only: bool) -> Self {
        if usage_only {
            Self::MeterOnly
        } else {
            Self::Billable
        }
    }

    /// Hard grant limits apply to every billed call. Meter-only tariffs
    /// opt in independently of account and platform limits.
    pub fn grant_limit(self, grant: GrantId, enforce: bool) -> Option<GrantId> {
        (self == Self::Billable || enforce).then_some(grant)
    }
}

impl Funding {
    /// Decode only the original quote. No current entitlement participates.
    pub fn frozen(
        user: UserId,
        group: GroupId,
        usage_only: bool,
        subscription: Option<SubscriptionId>,
    ) -> Option<Self> {
        match (usage_only, subscription) {
            (true, None) => Some(Self::MeterOnly),
            (false, None) => Some(Self::Wallet(user)),
            (false, Some(root)) => Some(Self::Subscription { user, group, root }),
            (true, Some(_)) => None,
        }
    }

    pub fn wallet(&self) -> Option<UserId> {
        match self {
            Self::Wallet(user) => Some(*user),
            _ => None,
        }
    }

    pub fn subscription(&self) -> Option<SubscriptionId> {
        match self {
            Self::Subscription { root, .. } => Some(*root),
            _ => None,
        }
    }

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
    meter: MeterSpec,
    funding: FundingMode,
) -> Result<HoldPlan, PricingError> {
    let mut target = rate.maximum(bound)?;
    // Zero-duration cache reads and deletes still need a provisional hold.
    if target.atoms() == 0 && meter == MeterSpec::CACHE {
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

/// Check each prerequisite as soon as its lock is acquired. A missing
/// wallet or an expired review hold must stop before locking subscriptions.
pub struct Billable {
    user: UserId,
    group: GroupId,
}

impl Billable {
    pub fn locked(wallet: Option<UserId>, group: GroupId) -> Option<Self> {
        Some(Self {
            user: wallet?,
            group,
        })
    }

    pub fn clear_review(self, has_expired_review_hold: bool) -> Option<Self> {
        (!has_expired_review_hold).then_some(self)
    }

    /// An active subscription with no current allowance blocks the call.
    /// Never silently switch that liability to the wallet.
    pub fn fund(self, subscription: Option<SubscriptionId>, windows: &[i64]) -> Option<Funding> {
        if subscription.is_some() && windows.is_empty() {
            return None;
        }
        Funding::frozen(self.user, self.group, false, subscription)
    }
}

impl HoldAdjustment {
    /// Changing accounts never moves grant or subscription reservations.
    pub const REPLACED_SCOPES: [&'static str; 2] = ["account", "platform"];

    pub fn additional(&self, current: &Amount) -> Result<Option<Amount>, core_types::AmountError> {
        if self.target.atoms() <= current.atoms() {
            return Ok(None);
        }
        self.target.checked_sub(current).map(Some)
    }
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
    fn active_subscription_never_falls_back_to_wallet_or_overrides_meter_only() {
        let user = UserId::try_from(1).unwrap();
        let group = GroupId::try_from(2).unwrap();
        let root = SubscriptionId::try_from(3).unwrap();
        let payer = || Billable::locked(Some(user), group).unwrap();
        assert!(Billable::locked(None, group).is_none());
        assert!(payer().clear_review(true).is_none());
        assert!(payer().fund(Some(root), &[]).is_none());
        assert_eq!(payer().fund(None, &[]), Some(Funding::Wallet(user)));
        assert_eq!(
            payer().fund(Some(root), &[7]),
            Some(Funding::Subscription { user, group, root })
        );
        assert_eq!(
            Funding::frozen(user, group, true, None),
            Some(Funding::MeterOnly)
        );
        assert!(Funding::frozen(user, group, true, Some(root)).is_none());
    }

    #[test]
    fn cache_minimum_is_provisional() {
        let plan = reserve(&rate(), 0, MeterSpec::CACHE, FundingMode::MeterOnly).unwrap();
        assert_eq!(plan.target.atoms(), 1);
        assert_eq!(plan.funding, FundingMode::MeterOnly);
        assert_eq!(
            change_hold(&rate(), 0, HoldChange::Extend)
                .unwrap()
                .target
                .atoms(),
            0
        );
        assert!(reserve(&rate(), 0, MeterSpec::TOKENS, FundingMode::Billable).is_err());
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
