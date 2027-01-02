//! Read-only configured model and protocol lookup.
use crate::{
    connector::{Model, Protocol},
    oauth::Provider,
};
use std::collections::{BTreeMap, BTreeSet};

pub struct Directory<'a>(&'a BTreeMap<String, Provider>);

impl<'a> Directory<'a> {
    pub fn new(providers: &'a BTreeMap<String, Provider>) -> Self {
        Self(providers)
    }

    pub fn unique_aliases(&self) -> bool {
        let mut aliases = BTreeSet::new();
        self.0.values().all(|provider| {
            provider
                .models()
                .keys()
                .all(|alias| aliases.insert((provider.upstream(), alias)))
        })
    }

    fn matching(
        &self,
        platform: &str,
        alias: &str,
    ) -> impl Iterator<Item = (&'a str, &'a Provider, &'a Model)> {
        self.0.iter().filter_map(move |(name, provider)| {
            if provider.upstream()? != platform {
                return None;
            }
            Some((name.as_str(), provider, provider.models().get(alias)?))
        })
    }

    pub fn direct(&self, platform: &str, alias: &str) -> bool {
        self.matching(platform, alias)
            .any(|(_, provider, _)| provider.direct())
    }

    pub fn model(&self, platform: &str, alias: &str) -> Option<&'a Model> {
        self.matching(platform, alias)
            .next()
            .map(|(_, _, model)| model)
    }

    pub fn route(
        &self,
        group: i64,
        platform: &str,
        alias: &str,
        operation: &str,
    ) -> Option<(&'a str, &'static str, Protocol, &'a Model)> {
        self.matching(platform, alias)
            .find_map(|(name, provider, model)| {
                if operation == "proxy_search" && provider.search_quota(group).is_none() {
                    return None;
                }
                Some((
                    name,
                    provider.upstream()?,
                    provider.model_protocol(model, operation)?,
                    model,
                ))
            })
    }
}
