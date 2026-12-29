//! Gateway owns admission accounting. Storage locks the corresponding minute rows and
//! commits their increments together with the new attempt, using one database timestamp.
use core_types::{AccountId, GroupId, InstantUtc, TimeError, UserId};
use getset::CopyGetters;

/// Declaration order is the lock order. A retry only charges the new account.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum RateScope {
    User(UserId),
    UserGroup(UserId, GroupId),
    Account(AccountId),
}

impl RateScope {
    pub(crate) fn admission(user: UserId, group: GroupId, account: AccountId) -> [Self; 3] {
        [
            Self::User(user),
            Self::UserGroup(user, group),
            Self::Account(account),
        ]
    }
}

#[derive(Debug, CopyGetters)]
#[getset(get_copy = "pub")]
pub struct RpmBucket {
    scope: RateScope,
    start: InstantUtc,
    limit: u32,
    used: u32,
}

impl RpmBucket {
    pub fn minute_start(at: InstantUtc) -> Result<InstantUtc, TimeError> {
        const MINUTE: i64 = 60_000_000;
        let micros = at.as_micros();
        InstantUtc::from_micros(micros - micros.rem_euclid(MINUTE))
    }

    /// The observed count can already exceed a recently reduced limit.
    pub fn new(scope: RateScope, at: InstantUtc, limit: u32, used: u32) -> Result<Self, TimeError> {
        Ok(Self {
            scope,
            start: Self::minute_start(at)?,
            limit,
            used,
        })
    }

    /// A zero group override exempts only that layer. Rejection leaves the count unchanged.
    #[must_use]
    pub fn try_consume(&mut self) -> bool {
        if self.limit == 0 && matches!(self.scope, RateScope::UserGroup(..)) {
            return true;
        }
        if self.used >= self.limit {
            return false;
        }
        self.used += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admission_scopes_follow_lock_order() {
        let user = UserId::try_from(1).unwrap();
        let group = GroupId::try_from(2).unwrap();
        let account = AccountId::try_from(3).unwrap();
        let scopes = RateScope::admission(user, group, account);
        assert_eq!(
            scopes,
            [
                RateScope::User(user),
                RateScope::UserGroup(user, group),
                RateScope::Account(account)
            ]
        );
        assert!(scopes.is_sorted());
    }

    #[test]
    fn floors_database_time_and_honors_limits() {
        let at = InstantUtc::from_micros(-1).unwrap();
        let user = UserId::try_from(1).unwrap();
        let group = RateScope::UserGroup(user, GroupId::try_from(2).unwrap());
        let mut exempt = RpmBucket::new(group, at, 0, 0).unwrap();
        assert_eq!(exempt.start().as_micros(), -60_000_000);
        assert!(exempt.try_consume());
        assert_eq!(exempt.used(), 0);

        let scope = RateScope::User(user);
        let mut bucket = RpmBucket::new(scope, at, 2, 1).unwrap();
        assert!(bucket.try_consume());
        assert!(!bucket.try_consume());
        assert_eq!(bucket.used(), 2);
        for (limit, used) in [(0, 0), (1, 2), (u32::MAX, u32::MAX)] {
            assert!(
                !RpmBucket::new(scope, at, limit, used)
                    .unwrap()
                    .try_consume()
            );
        }
    }
}
