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

    pub(crate) fn unique_aliases(&self) -> bool {
        let mut aliases = BTreeSet::new();
        self.0.values().all(|provider| {
            provider
                .models()
                .keys()
                .all(|alias| aliases.insert((provider.upstream(), alias)))
        })
    }

    pub fn realtime_models(&self) -> Vec<(String, String)> {
        self.0
            .iter()
            .flat_map(|(name, provider)| {
                provider
                    .models()
                    .keys()
                    .filter(|model| provider.route(model, "realtime").is_some())
                    .map(|model| (name.clone(), model.clone()))
            })
            .collect()
    }

    pub fn has_upstream(&self, name: &str) -> bool {
        self.0.get(name).and_then(Provider::upstream).is_some()
    }

    pub fn supports_platform(&self, name: &str) -> bool {
        self.0
            .values()
            .any(|provider| provider.upstream() == Some(name))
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

    /// Image producers and new submissions must agree on protocol support.
    fn image_protocol(provider: &Provider, model: &Model) -> Option<&'static str> {
        ["images", "gemini_batch", "vertex_batch"]
            .into_iter()
            .find(|op| provider.model_protocol(model, op).is_some())
    }

    pub fn has_images(&self) -> bool {
        self.0.values().any(|provider| {
            provider
                .models()
                .values()
                .any(|model| Self::image_protocol(provider, model).is_some())
        })
    }

    pub fn image(&self, platform: &str, alias: &str) -> Option<(&'a str, &'static str, &'a Model)> {
        self.matching(platform, alias)
            .find_map(|(name, provider, model)| {
                Some((name, Self::image_protocol(provider, model)?, model))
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
