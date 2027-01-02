use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub endpoint: String,
    pub pattern: String,
    pub prefix: bool,
    pub priority: u32,
    pub platforms: Vec<String>,
    pub rewrite: Option<String>,
}
pub fn matching<'a>(rules: &'a [Rule], model: &str, operation: &str) -> Option<&'a Rule> {
    rules
        .iter()
        .filter(|r| {
            (r.endpoint == "*" || r.endpoint == operation)
                && if r.prefix {
                    model.starts_with(&r.pattern)
                } else {
                    model == r.pattern
                }
        })
        .min_by_key(|r| {
            (
                r.prefix,
                r.endpoint == "*",
                std::cmp::Reverse(r.pattern.len()),
                r.priority,
            )
        })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Publication {
    pub mixed: bool,
    pub sort_order: i32,
    pub rules: Vec<Rule>,
    /// Omission keeps the current presentation policy. An empty list restores public names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_upstream: Option<Vec<String>>,
}

pub enum Rejection {
    Invalid,
    Unsupported,
}

pub struct CheckedPublication(Publication);

pub enum Compatibility {
    NoExplicitAdapters,
    AllAccountsSupported,
}

impl Publication {
    pub fn check(
        self,
        supports_endpoint: impl Fn(&str) -> bool,
        supports_platform: impl Fn(&str) -> bool,
        has_alias: impl Fn(&str, &str) -> bool,
    ) -> Result<CheckedPublication, Rejection> {
        if self.rules.len() > 128 || (!self.mixed && !self.rules.is_empty()) {
            return Err(Rejection::Invalid);
        }
        let mut keys = BTreeSet::new();
        for rule in &self.rules {
            if rule.endpoint != "*" && !supports_endpoint(&rule.endpoint) {
                return Err(Rejection::Unsupported);
            }
            if rule.endpoint == "images"
                || !keys.insert((&rule.endpoint, &rule.pattern, rule.prefix, rule.priority))
                || rule.platforms.is_empty()
                || !rule
                    .platforms
                    .iter()
                    .all(|platform| supports_platform(platform))
                || rule.platforms.iter().collect::<BTreeSet<_>>().len() != rule.platforms.len()
                || !valid_name(&rule.pattern)
            {
                return Err(Rejection::Invalid);
            }
            if let Some(alias) = &rule.rewrite {
                if !valid_name(alias) {
                    return Err(Rejection::Invalid);
                }
                if self
                    .rules
                    .iter()
                    .any(|other| other.rewrite.is_some() && other.pattern == *alias)
                    || !rule
                        .platforms
                        .iter()
                        .all(|platform| has_alias(platform, alias))
                {
                    return Err(Rejection::Unsupported);
                }
            }
        }
        Ok(CheckedPublication(self))
    }
}

impl CheckedPublication {
    pub fn compatibility(&self) -> Compatibility {
        if self.0.mixed {
            Compatibility::NoExplicitAdapters
        } else {
            Compatibility::AllAccountsSupported
        }
    }

    pub fn into_policy(self) -> Publication {
        self.0
    }
}

fn valid_name(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 128
}

pub enum RouteLookupError {
    Unavailable,
    Ambiguous,
}

pub struct Match<'a> {
    pub rule: Option<&'a Rule>,
    pub platforms: &'a [String],
    pub default_platform: &'a str,
    pub alias: &'a str,
    pub mixed: bool,
}

impl<'a> Match<'a> {
    pub fn new(
        rules: &'a [Rule],
        mixed: bool,
        platforms: &'a [String],
        default_platform: &'a str,
        name: &'a str,
        operation: &str,
    ) -> Self {
        let rule = matching(rules, name, operation);
        Self {
            rule,
            platforms,
            default_platform,
            alias: rule.and_then(|r| r.rewrite.as_deref()).unwrap_or(name),
            mixed,
        }
    }

    pub fn resolve<R>(
        &self,
        mut lookup: impl FnMut(&str, &str) -> Option<R>,
    ) -> Result<Vec<R>, RouteLookupError> {
        if let Some(rule) = self.rule {
            return rule
                .platforms
                .iter()
                .map(|platform| lookup(platform, self.alias).ok_or(RouteLookupError::Unavailable))
                .collect();
        }
        if !self.mixed {
            return lookup(self.default_platform, self.alias)
                .map(|route| vec![route])
                .ok_or(RouteLookupError::Unavailable);
        }
        let mut owners = self
            .platforms
            .iter()
            .filter_map(|platform| lookup(platform, self.alias));
        let route = owners.next().ok_or(RouteLookupError::Unavailable)?;
        if owners.next().is_some() {
            return Err(RouteLookupError::Ambiguous);
        }
        Ok(vec![route])
    }
}

/// Resolve the declared adapter of a named route before consulting the model
/// directory. Publication has no operation and binds the declared route.
pub fn model_platform<'a>(
    default: &'a str,
    adapters: &'a [(String, String)],
    model: &str,
) -> &'a str {
    adapters
        .iter()
        .find(|(alias, _)| alias == model)
        .map_or(default, |(_, platform)| platform)
}

pub fn valid_fallback(model: &str, has_default_route: bool, has_active_price: bool) -> bool {
    model != "default" && !has_default_route && has_active_price
}

/// The same requirement is used for a single route and a group's set of adapters.
pub fn required_channel(dedicated: bool) -> Option<&'static str> {
    dedicated.then_some("antigravity")
}

pub fn grant_supports(dedicated: bool, platform: Option<&str>) -> bool {
    required_channel(dedicated).is_none_or(|required| platform == Some(required))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_endpoint_breaks_ties_after_exact_match() {
        let make = |pat: &str, prefix, endpoint: &str, priority| Rule {
            pattern: pat.into(),
            prefix,
            endpoint: endpoint.into(),
            priority,
            platforms: vec![],
            rewrite: None,
        };
        let rules = [
            make("a", true, "chat", 1),
            make("ab", false, "*", 2),
            make("ab", false, "chat", 4),
            make("ab", false, "chat", 3),
        ];
        assert_eq!(matching(&rules, "ab", "chat").map(|v| v.priority), Some(3));
        assert_eq!(
            matching(&rules, "ab", "messages").map(|v| v.priority),
            Some(2)
        );
        assert!(matching(&rules, "abc", "messages").is_none());
    }
}
