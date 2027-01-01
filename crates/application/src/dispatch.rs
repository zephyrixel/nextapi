use crate::write::{AuthenticatedWrite, Failure};
use core_types::{Amount, GroupId, UserId};
use gateway::invoke::PublicRule;
use std::{collections::BTreeSet, future::Future};

pub struct Policy {
    pub oauth_only: bool,
    pub antigravity_only: bool,
    pub privacy_providers: Option<Vec<String>>,
    pub min_margin_bps: i32,
    pub buffer_bps: i32,
    pub revision: i64,
}

impl Policy {
    pub fn valid(&self, providers: impl Fn(&str) -> bool) -> bool {
        let mut seen = BTreeSet::new();
        (0..=10000).contains(&self.min_margin_bps)
            && (0..=10000 - self.min_margin_bps).contains(&self.buffer_bps)
            && self.privacy_providers.as_ref().is_none_or(|names| {
                names.len() <= 128
                    && names
                        .iter()
                        .all(|name| seen.insert(name) && providers(name))
            })
    }
}

pub trait Read: Clone + Send + Sync + 'static {
    fn dispatch_policy(
        &self,
        group: GroupId,
    ) -> impl Future<Output = Result<Policy, Failure>> + Send;
    fn error_rules(
        &self,
        group: GroupId,
    ) -> impl Future<Output = Result<Vec<PublicRule>, Failure>> + Send;
}

pub trait Edit: Clone + Send + Sync + 'static {
    fn update_dispatch(
        &self,
        write: AuthenticatedWrite,
        group: i64,
        policy: Policy,
        rules: Vec<PublicRule>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}

pub trait MemberFactors: Clone + Send + Sync + 'static {
    fn update_factors(
        &self,
        write: AuthenticatedWrite,
        group: i64,
        users: Vec<UserId>,
        factor: Option<Amount>,
    ) -> impl Future<Output = Result<(), Failure>> + Send;
}
