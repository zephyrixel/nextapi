#[derive(Debug, Eq, PartialEq, thiserror::Error)]
pub enum IdError {
    #[error("database identifiers must be positive")]
    NonPositive,
}

/// Declare domain-specific identifiers using the database's positive bigint range.
///
/// IDs are nominal even when their physical representation matches.
///
/// ```compile_fail
/// use core_types::{AccountId, UserId};
/// fn load_user(_: UserId) {}
/// load_user(AccountId::try_from(1).unwrap());
/// ```
#[macro_export]
macro_rules! define_ids {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(i64);

        impl TryFrom<i64> for $name {
            type Error = $crate::IdError;

            fn try_from(value: i64) -> Result<Self, Self::Error> {
                (value > 0).then_some(Self(value)).ok_or($crate::IdError::NonPositive)
            }
        }

        impl $name {
            pub fn get(self) -> i64 { self.0 }
        }
    )+};
}

define_ids!(
    UserId,
    GrantId,
    GroupId,
    AccountId,
    PlatformId,
    CapacityId,
    PriceId,
    RouteId,
    CallId,
    AttemptId,
    SessionId,
    JobId,
    ItemId,
    OrderId,
    RefundId,
    SettlementId,
    SubscriptionId,
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_use_positive_bigints_without_loss() {
        for value in [i64::MIN, -1, 0] {
            assert_eq!(CallId::try_from(value), Err(IdError::NonPositive));
        }
        for value in [1, 9_007_199_254_740_993, i64::MAX] {
            assert_eq!(CallId::try_from(value).unwrap().get(), value);
        }
    }
}
