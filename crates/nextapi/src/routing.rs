//! Pool-backed route policy shared by discovery, preview and invocation.
use crate::{
    Deployment,
    http::{adaptation_error, dto::ErrorCode},
};
use gateway::invoke::Route as _;
use providers::adaptation::{Intent, Purpose};
use providers::connector::{Model, Protocol, Request};
use std::{collections::BTreeMap, sync::Arc};
use storage::pg::catalog::Catalog;
#[cfg(feature = "fixtures")]
use wire::chat::Format;
use wire::native::Input;
type Result<T> = std::result::Result<T, ErrorCode>;

pub(crate) enum Route<'a> {
    Remote {
        provider: &'a str,
        platform: &'static str,
        protocol: Protocol,
        model: &'a Model,
    },
    #[cfg(feature = "fixtures")]
    Fixture,
}

pub(super) enum Target {
    Remote {
        provider: String,
        request: Request,
    },
    #[cfg(feature = "fixtures")]
    Fixture(Format),
}

type Providers = BTreeMap<String, providers::oauth::Provider>;

#[derive(Clone)]
pub(crate) enum ModelRoutes {
    Integration(Arc<Providers>),
    #[cfg(feature = "fixtures")]
    Fixtures,
}

impl From<&Deployment> for ModelRoutes {
    fn from(deployment: &Deployment) -> Self {
        match deployment {
            Deployment::Integration(config) => Self::Integration(config.oauth.clone()),
            #[cfg(feature = "fixtures")]
            Deployment::Fixtures { .. } => Self::Fixtures,
        }
    }
}

impl ModelRoutes {
    pub(crate) fn providers(&self) -> Option<&Providers> {
        match self {
            Self::Integration(providers) => Some(providers),
            #[cfg(feature = "fixtures")]
            Self::Fixtures => None,
        }
    }

    pub(crate) fn supports_platform(&self, name: &str) -> bool {
        Self::supports_in(self.providers(), name)
    }

    pub(crate) fn supports_in(providers: Option<&Providers>, name: &str) -> bool {
        match providers {
            Some(providers) => providers
                .values()
                .any(|client| client.upstream() == Some(name)),
            None => matches!(name, "simulated" | "compatible"),
        }
    }

    pub(crate) fn model(&self, platform: &str, alias: &str) -> Option<&Model> {
        self.providers()?
            .values()
            .filter(|p| p.upstream() == Some(platform))
            .find_map(|p| p.models().get(alias))
    }

    pub(crate) fn route(
        &self,
        group: i64,
        platform: &str,
        alias: &str,
        operation: &str,
    ) -> Option<Route<'_>> {
        match self {
            Self::Integration(providers) => providers.iter().find_map(|(name, client)| {
                let upstream = client.upstream()?;
                if upstream != platform
                    || operation == "proxy_search" && client.search_quota(group).is_none()
                {
                    return None;
                }
                let (protocol, model) = client.route(alias, operation)?;
                Some(Route::Remote {
                    provider: name,
                    platform: upstream,
                    protocol,
                    model,
                })
            }),
            #[cfg(feature = "fixtures")]
            Self::Fixtures => (matches!(platform, "simulated" | "compatible")
                && matches!(
                    operation,
                    "chat" | "messages" | "responses" | "images" | "live"
                ))
            .then_some(Route::Fixture),
        }
    }
}

impl<'a> Route<'a> {
    fn allowed(&self, dedicated: bool) -> bool {
        !dedicated
            || matches!(
                self,
                Self::Remote {
                    platform: "antigravity",
                    ..
                }
            )
    }

    fn available(&self, row: &storage::pg::catalog::Model) -> bool {
        if row
            .basis_name
            .as_deref()
            .is_some_and(|name| name != self.model(&row.model))
        {
            return false;
        }
        match self {
            Self::Remote { provider, .. } => {
                let Ok(factor) = ::ledger::charge::usd(&row.factor) else {
                    return false;
                };
                row.providers.iter().zip(&row.costs).any(|(name, cost)| {
                    name == provider
                        && ::ledger::charge::usd(cost).ok().is_some_and(|cost| {
                            pool::selection::profitable(&cost, &factor, row.margin)
                        })
                })
            }
            #[cfg(feature = "fixtures")]
            Self::Fixture => !row.providers.is_empty(),
        }
    }

    pub(crate) fn prepare(
        &self,
        _platform: &str,
        input: &Input,
        display_upstream: bool,
        intent: &Intent,
    ) -> Result<(Target, u32)> {
        match self {
            Self::Remote {
                provider,
                platform,
                protocol,
                model,
            } => {
                let request = protocol
                    .prepare(
                        model,
                        input,
                        platform,
                        display_upstream,
                        intent,
                        Purpose::Generate,
                    )
                    .map_err(adaptation_error)?;
                Ok((
                    Target::Remote {
                        provider: (*provider).to_owned(),
                        request,
                    },
                    match input {
                        Input::Action(a) => a
                            .bound(model.context_tokens)
                            .ok_or(ErrorCode::InvalidInput)?,
                        _ => model.context_tokens,
                    },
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

use pool::routes::{Rule, matching};

impl ModelRoutes {
    fn choices<'a>(
        &'a self,
        group: i64,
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
                    self.route(group, p, alias, operation)
                        .ok_or(ErrorCode::Unsatisfied)
                })
                .collect();
        }
        if mixed {
            let mut owners = platforms
                .iter()
                .filter_map(|p| self.route(group, p, model, operation));
            let owner = owners.next().ok_or(ErrorCode::Unsatisfied)?;
            if owners.next().is_some() {
                return Err(ErrorCode::Conflict);
            }
            Ok(vec![owner])
        } else {
            Ok(vec![
                self.route(group, platform, model, operation)
                    .ok_or(ErrorCode::Unsatisfied)?,
            ])
        }
    }
    pub(crate) fn discover(
        &self,
        row: &storage::pg::catalog::Model,
        operation: &str,
        dedicated: bool,
    ) -> Option<Route<'_>> {
        self.choices(
            row.group_id,
            &row.platform,
            &row.model,
            operation,
            (&row.rules, row.composite, &row.platforms),
        )
        .ok()?
        .into_iter()
        .find(|r| r.allowed(dedicated) && r.available(row))
    }
    pub(crate) fn resolve(
        &self,
        c: &mut Catalog,
        operation: &str,
        dedicated: bool,
    ) -> Result<Vec<Route<'_>>> {
        let mut routes = self.choices(
            c.group.get(),
            c.route.platform.as_str(),
            &c.route.model,
            operation,
            (&c.rules, c.composite, &c.platforms),
        )?;
        routes.retain(|r| {
            r.allowed(dedicated)
                && c.basis_name
                    .as_deref()
                    .is_none_or(|name| name == r.model(&c.route.model))
        });
        if routes.is_empty() {
            return Err(ErrorCode::Unsatisfied);
        }
        let ranks = c
            .selection
            .candidates
            .iter()
            .filter_map(|&account| {
                let provider = c.provider(account);
                routes
                    .iter()
                    .position(|route| route.accepts(provider))
                    .map(|rank| (account, rank))
            })
            .collect();
        c.selection.route_order(&ranks);
        Ok(routes)
    }
}

impl gateway::invoke::Route for Route<'_> {
    fn limit(&self) -> u32 {
        match self {
            Self::Remote { model, .. } => model.context_tokens,
            #[cfg(feature = "fixtures")]
            Self::Fixture => 30,
        }
    }

    fn model<'b>(&'b self, _alias: &'b str) -> &'b str {
        match self {
            Self::Remote { model, .. } => &model.upstream,
            #[cfg(feature = "fixtures")]
            Self::Fixture => _alias,
        }
    }

    fn accepts(&self, name: Option<&str>) -> bool {
        match self {
            Self::Remote { provider, .. } => Some(*provider) == name,
            #[cfg(feature = "fixtures")]
            Self::Fixture => name.is_none(),
        }
    }
}
