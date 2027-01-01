use crate::write::{AuthenticatedWrite, Failure};
use core_types::{GroupId, UserId};
use std::future::Future;

pub struct Change {
    members: Vec<(UserId, i64)>,
    groups: Option<Vec<GroupId>>,
    capacity: Option<i32>,
    rpm: Option<i32>,
}

impl Change {
    pub fn checked(
        members: Vec<(UserId, i64)>,
        groups: Option<Vec<GroupId>>,
        capacity: Option<i32>,
        rpm: Option<i32>,
    ) -> Result<Self, Failure> {
        if !(1..=100).contains(&members.len())
            || groups.as_ref().is_some_and(|groups| groups.len() > 100)
            || groups.is_none() && capacity.is_none() && rpm.is_none()
            || !pool::capacity::valid_member_limits(capacity, rpm)
        {
            return Err(Failure::Invalid);
        }
        Ok(Self {
            members,
            groups,
            capacity,
            rpm,
        })
    }

    pub fn targets(&self) -> &[(UserId, i64)] {
        &self.members
    }

    pub fn check_targets(&self, locked_targets: usize) -> Result<(), Failure> {
        if locked_targets != self.members.len() {
            return Err(Failure::Stale);
        }
        Ok(())
    }

    pub fn decide(&self, present_groups: usize) -> Result<Edit<'_>, Failure> {
        if let Some(groups) = &self.groups
            && groups.len() != present_groups
        {
            return Err(Failure::Denied);
        }
        Ok(Edit {
            replace_groups: self.groups.as_deref(),
            capacity: self.capacity,
            rpm: self.rpm,
        })
    }

    pub fn requested_groups(&self) -> Option<&[GroupId]> {
        self.groups.as_deref()
    }
}

pub struct Edit<'a> {
    /// Keep these groups and invalidate grants and subscriptions outside them.
    pub replace_groups: Option<&'a [GroupId]>,
    pub capacity: Option<i32>,
    pub rpm: Option<i32>,
}

pub struct MemberChannel {
    pub group_id: core_types::GroupId,
    pub name: String,
    pub platform: String,
    pub models: Vec<String>,
}

pub trait Create: Clone + Send + Sync + 'static {
    fn create_member(
        &self,
        write: AuthenticatedWrite,
        name: String,
        verifier: String,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub trait Manage: Clone + Send + Sync + 'static {
    fn change_members(
        &self,
        write: AuthenticatedWrite,
        change: Change,
    ) -> impl Future<Output = Result<(), Failure>> + Send;

    fn maintain_member(
        &self,
        write: AuthenticatedWrite,
        member: i64,
        expected: i64,
        name: Option<String>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;

    fn change_rpm(
        &self,
        write: AuthenticatedWrite,
        member: i64,
        group: GroupId,
        rpm: Option<i32>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;

    fn set_enabled(
        &self,
        write: AuthenticatedWrite,
        member: i64,
        revision: i64,
        enabled: bool,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}

pub trait Identities: Clone + Send + Sync + 'static {
    fn identity_issuers(
        &self,
        user: i64,
    ) -> impl Future<Output = Result<Vec<String>, Failure>> + Send;
}

pub trait MemberChannels: Clone + Send + Sync + 'static {
    fn member_channels(
        &self,
        user: UserId,
    ) -> impl Future<Output = Result<Vec<MemberChannel>, Failure>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_memberships_differs_from_leaving_them_alone() {
        let targets = || vec![(42.try_into().unwrap(), 2)];
        let capacity_only = Change::checked(targets(), None, Some(0), None)
            .ok()
            .unwrap();
        let clear_groups = Change::checked(targets(), Some(vec![]), None, None)
            .ok()
            .unwrap();

        assert!(
            capacity_only
                .decide(0)
                .ok()
                .unwrap()
                .replace_groups
                .is_none()
        );
        assert_eq!(
            clear_groups.decide(0).ok().unwrap().replace_groups,
            Some(&[][..])
        );
        assert!(matches!(clear_groups.check_targets(0), Err(Failure::Stale)));
        assert!(matches!(
            Change::checked(targets(), None, None, None),
            Err(Failure::Invalid)
        ));
        assert!(matches!(
            Change::checked(targets(), None, None, Some(0)),
            Err(Failure::Invalid)
        ));
        let missing_group =
            Change::checked(targets(), Some(vec![5.try_into().unwrap()]), None, None)
                .ok()
                .unwrap();
        assert!(matches!(missing_group.decide(0), Err(Failure::Denied)));
    }
}
