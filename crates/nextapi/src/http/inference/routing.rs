//! One capability decision for discovery, price preview and invocation.
use super::*;
use crate::Deployment;
use providers::connector::{Model, Protocol, Request};
use storage::pg::catalog::Catalog;

pub(crate) enum Route<'a> {
    Remote {
        provider: &'a str,
        protocol: Protocol,
        model: &'a Model,
    },
    #[cfg(feature = "fixtures")]
    Fixture,
}

pub(super) enum Target {
    Pool(std::collections::BTreeMap<core_types::AccountId, Target>),
    Remote {
        provider: String,
        request: Request,
    },
    #[cfg(feature = "fixtures")]
    Fixture(Format),
}

impl Deployment {
    pub(crate) fn route(&self, platform: &str, alias: &str, operation: &str) -> Option<Route<'_>> {
        match self {
            Self::Integration(config) => config.oauth.iter().find_map(|(name, client)| {
                if client.upstream()? != platform {
                    return None;
                }
                let (protocol, model) = client.route(alias, operation)?;
                Some(Route::Remote {
                    provider: name,
                    protocol,
                    model,
                })
            }),
            #[cfg(feature = "fixtures")]
            Self::Fixtures { .. } => (matches!(platform, "simulated" | "compatible")
                && !matches!(operation, "embeddings" | "generateContent"))
            .then_some(Route::Fixture),
        }
    }
}

impl<'a> Route<'a> {
    pub(crate) fn select(&self, catalog: &mut Catalog) {
        if catalog
            .basis_name
            .as_deref()
            .is_some_and(|name| name != self.model(&catalog.route.model))
        {
            catalog
                .selection
                .excluded
                .append(&mut catalog.selection.candidates);
            return;
        }
        match self {
            Self::Remote { provider, .. } => catalog.require_provider(provider),
            #[cfg(feature = "fixtures")]
            Self::Fixture => {}
        }
    }

    pub(crate) fn available(&self, row: &storage::pg::catalog::Model) -> bool {
        if row
            .basis_name
            .as_deref()
            .is_some_and(|name| name != self.model(&row.model))
        {
            return false;
        }
        let providers = &row.providers;
        match self {
            Self::Remote { provider, .. } => providers.iter().any(|p| p == provider),
            #[cfg(feature = "fixtures")]
            Self::Fixture => !providers.is_empty(),
        }
    }

    pub(crate) fn model<'b>(&'b self, _alias: &'b str) -> &'b str {
        match self {
            Self::Remote { model, .. } => &model.upstream,
            #[cfg(feature = "fixtures")]
            Self::Fixture => _alias,
        }
    }

    pub(crate) fn limit(&self) -> u32 {
        match self {
            Self::Remote { model, .. } => model.context_tokens,
            #[cfg(feature = "fixtures")]
            Self::Fixture => 30,
        }
    }

    pub(super) fn prepare(&self, _platform: &str, input: &Input) -> Result<(Target, u32)> {
        match self {
            Self::Remote {
                provider,
                protocol,
                model,
            } => {
                let request = protocol
                    .prepare(model, input)
                    .ok_or(ErrorCode::Unsatisfied)?;
                Ok((
                    Target::Remote {
                        provider: (*provider).to_owned(),
                        request,
                    },
                    model.context_tokens,
                ))
            }
            #[cfg(feature = "fixtures")]
            Self::Fixture => {
                let Input::Conversation(input, format) = input else {
                    return Err(ErrorCode::Unsatisfied);
                };
                if !providers::simulated::SimulatedConnector::supports_history(
                    _platform, *format, input,
                ) {
                    return Err(ErrorCode::Unsatisfied);
                }
                Ok((
                    Target::Fixture(*format),
                    input.max_tokens.unwrap_or(30).max(30),
                ))
            }
        }
    }
}

use storage::pg::routing::{Rule, matching};

impl Deployment {
    fn choices<'a>(
        &'a self,
        platform: &str,
        model: &str,
        operation: &str,
        policy: (&[Rule], bool, &[String]),
    ) -> Result<Vec<Route<'a>>> {
        let (rules, mixed, platforms) = policy;
        if let Some(rule) = matching(rules, model, operation) {
            let alias = rule.rewrite.as_deref().unwrap_or(model);
            return rule
                .platforms
                .iter()
                .map(|p| {
                    self.route(p, alias, operation)
                        .ok_or(ErrorCode::Unsatisfied)
                })
                .collect();
        }
        if mixed {
            let mut owners = platforms
                .iter()
                .filter_map(|p| self.route(p, model, operation));
            let owner = owners.next().ok_or(ErrorCode::Unsatisfied)?;
            if owners.next().is_some() {
                return Err(ErrorCode::Conflict);
            }
            Ok(vec![owner])
        } else {
            Ok(vec![
                self.route(platform, model, operation)
                    .ok_or(ErrorCode::Unsatisfied)?,
            ])
        }
    }
    pub(crate) fn discover(
        &self,
        row: &storage::pg::catalog::Model,
        operation: &str,
    ) -> Option<Route<'_>> {
        self.choices(
            &row.platform,
            &row.model,
            operation,
            (&row.rules, row.composite, &row.platforms),
        )
        .ok()?
        .into_iter()
        .find(|r| r.available(row))
    }
    pub(crate) fn resolve(&self, c: &mut Catalog, operation: &str) -> Result<Vec<Route<'_>>> {
        let mut routes = self.choices(
            c.route.platform.as_str(),
            &c.route.model,
            operation,
            (&c.rules, c.composite, &c.platforms),
        )?;
        routes.retain(|r| {
            c.basis_name
                .as_deref()
                .is_none_or(|name| name == r.model(&c.route.model))
        });
        if routes.is_empty() {
            return Err(ErrorCode::Unsatisfied);
        }
        let mut allowed = Vec::new();
        let candidates = std::mem::take(&mut c.selection.candidates);
        for route in &routes {
            allowed.extend(
                candidates
                    .iter()
                    .copied()
                    .filter(|a| route.accepts(c.provider(*a))),
            );
        }
        c.selection
            .excluded
            .extend(candidates.into_iter().filter(|a| !allowed.contains(a)));
        c.selection.candidates = allowed;
        Ok(routes)
    }
}

impl Route<'_> {
    pub(crate) fn accepts(&self, name: Option<&str>) -> bool {
        match self {
            Self::Remote { provider, .. } => Some(*provider) == name,
            #[cfg(feature = "fixtures")]
            Self::Fixture => name.is_none(),
        }
    }
}

impl Target {
    pub(super) fn for_account(&self, account: core_types::AccountId) -> Result<&Self> {
        match self {
            Self::Pool(entries) => entries.get(&account).ok_or(ErrorCode::Unsatisfied),
            _ => Ok(self),
        }
    }
}
