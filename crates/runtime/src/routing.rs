//! Pool-backed route policy shared by discovery, preview and invocation.
use crate::Error;
use gateway::invoke::Catalog;
use gateway::invoke::Route as _;
use providers::adaptation::{Intent, Purpose};
use providers::connector::{Model, Protocol, Request};
use std::{collections::BTreeMap, sync::Arc};
#[cfg(feature = "fixtures")]
use wire::chat::Format;
use wire::native::Input;
type Result<T, E = Error> = std::result::Result<T, E>;

pub enum Route<'a> {
    Remote {
        provider: &'a str,
        platform: &'static str,
        protocol: Protocol,
        model: &'a Model,
    },
    #[cfg(feature = "fixtures")]
    Fixture,
}

pub enum Target {
    Remote {
        provider: String,
        request: Request,
    },
    #[cfg(feature = "fixtures")]
    Fixture(Format),
}

type Providers = BTreeMap<String, providers::oauth::Provider>;

#[derive(Clone)]
pub enum ModelRoutes {
    Integration(Arc<Providers>),
    #[cfg(feature = "fixtures")]
    Fixtures,
}

impl ModelRoutes {
    pub fn providers(&self) -> Option<&Providers> {
        match self {
            Self::Integration(providers) => Some(providers),
            #[cfg(feature = "fixtures")]
            Self::Fixtures => None,
        }
    }

    pub fn supports_platform(&self, name: &str) -> bool {
        Self::supports_in(self.providers(), name)
    }

    pub fn supports_in(providers: Option<&Providers>, name: &str) -> bool {
        match providers {
            Some(providers) => providers
                .values()
                .any(|client| client.upstream() == Some(name)),
            None => matches!(name, "simulated" | "compatible"),
        }
    }

    pub fn model(&self, platform: &str, alias: &str) -> Option<&Model> {
        providers::models::Directory::new(self.providers()?).model(platform, alias)
    }

    pub fn route(
        &self,
        group: i64,
        platform: &str,
        alias: &str,
        operation: &str,
    ) -> Option<Route<'_>> {
        match self {
            Self::Integration(providers) => providers::models::Directory::new(providers)
                .route(group, platform, alias, operation)
                .map(|(provider, platform, protocol, model)| Route::Remote {
                    provider,
                    platform,
                    protocol,
                    model,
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
    fn platform(&self) -> Option<&str> {
        match self {
            Self::Remote { platform, .. } => Some(platform),
            #[cfg(feature = "fixtures")]
            Self::Fixture => None,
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
                    .map_err(Error::from)?;
                Ok((
                    Target::Remote {
                        provider: (*provider).to_owned(),
                        request,
                    },
                    match input {
                        Input::Action(a) => {
                            a.bound(model.context_tokens).ok_or(Error::InvalidInput)?
                        }
                        _ => model.context_tokens,
                    },
                ))
            }
            #[cfg(feature = "fixtures")]
            Self::Fixture => {
                let Input::Conversation(input, format) = input else {
                    return Err(Error::Unsatisfied);
                };
                if !providers::simulated::SimulatedConnector::supports_history(
                    _platform, *format, input,
                ) {
                    return Err(Error::Unsatisfied);
                }
                Ok((
                    Target::Fixture(*format),
                    input.max_tokens.unwrap_or(30).max(30),
                ))
            }
        }
    }
}

use pool::{
    routes::{Match, RouteLookupError},
    selection::RankedRoutes,
};

impl ModelRoutes {
    fn choices<'a>(
        &'a self,
        group: i64,
        operation: &str,
        matched: &Match<'_>,
    ) -> Result<Vec<Route<'a>>> {
        matched
            .resolve(|platform, alias| self.route(group, platform, alias, operation))
            .map_err(|error| match error {
                RouteLookupError::Unavailable => Error::Unsatisfied,
                RouteLookupError::Ambiguous => Error::Conflict,
            })
    }
    pub fn discover(
        &self,
        row: &storage::pg::catalog::Model,
        operation: &str,
        dedicated: bool,
    ) -> Option<Route<'_>> {
        let matched = Match::new(
            &row.rules,
            row.composite,
            &row.platforms,
            &row.platform,
            &row.model,
            operation,
        );
        self.choices(row.group_id, operation, &matched)
            .ok()?
            .into_iter()
            .find(|route| {
                pool::routes::grant_supports(dedicated, route.platform())
                    && gateway::pricing::discoverable(
                        route,
                        &row.model,
                        row.basis_name.as_deref(),
                        row.factor.as_ref(),
                        row.margin,
                        &row.sources,
                    )
            })
    }
    pub fn resolve<'a>(
        &'a self,
        c: &mut Catalog,
        operation: &str,
        dedicated: bool,
    ) -> Result<(RankedRoutes<Route<'a>>, Option<pool::routes::Rule>)> {
        let matched = Match::new(
            &c.rules,
            c.composite,
            &c.platforms,
            c.route.platform.as_str(),
            &c.route.model,
            operation,
        );
        let mut routes = self.choices(c.group.get(), operation, &matched)?;
        let rule = matched.rule.cloned();
        routes.retain(|r| {
            pool::routes::grant_supports(dedicated, r.platform())
                && gateway::pricing::matches_basis(c.basis_name.as_deref(), r.model(&c.route.model))
        });
        if routes.is_empty() {
            return Err(Error::Unsatisfied);
        }
        Ok((
            c.rank_routes(routes, |provider, route| route.accepts(provider)),
            rule,
        ))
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

pub mod pricing;

pub async fn public_prices(
    members: &storage::PgMembers,
    model_routes: &ModelRoutes,
    groups: &[core_types::GroupId],
) -> std::result::Result<Vec<application::site::PublicPrice>, application::write::Failure> {
    use application::write::Failure;
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    let mut prices = Vec::new();
    for row in members.public_prices(groups).await? {
        let meter = ledger::MeterSpec::named(&row.dimension).ok_or(Failure::Invalid)?;
        if inference::CallOperation::NAMED
            .iter()
            .any(|&(op, operation)| {
                op != "live"
                    && gateway::meter::spec(operation) == meter
                    && model_routes
                        .route(row.group_id.get(), &row.platform, &row.model, op)
                        .is_some()
            })
        {
            prices.push(row);
        }
    }
    Ok(prices)
}

impl application::catalog::Availability for ModelRoutes {
    fn group_platform(&self, platform: Option<&str>) -> bool {
        self.providers().is_none_or(|providers| {
            providers
                .values()
                .any(|provider| provider.upstream().is_some() && provider.upstream() == platform)
        })
    }

    fn adapter_model(&self, adapter: &str, model: &str) -> bool {
        self.model(adapter, model).is_some()
    }

    fn account_mode(&self, platform: &str, mode: &str) -> bool {
        match mode {
            "local" => self.providers().is_none() && matches!(platform, "simulated" | "compatible"),
            "oauth" | "direct" => self.providers().is_some_and(|providers| {
                providers.values().any(|provider| {
                    provider.upstream() == Some(platform) && provider.direct() == (mode == "direct")
                })
            }),
            _ => false,
        }
    }
}

#[derive(Clone)]
pub struct Discovery {
    pub catalog: storage::PgCatalog,
    pub routes: ModelRoutes,
}

impl application::catalog::Capabilities for Discovery {
    async fn capabilities(
        &self,
        user: i64,
        groups: &[i64],
        operation: &str,
        meter: ledger::MeterSpec,
    ) -> Result<Vec<application::catalog::Capability>, application::write::Failure> {
        let models = self.catalog.models(user, groups, meter).await?;
        Ok(models
            .into_iter()
            .filter_map(|row| {
                let route = self.routes.discover(&row, operation, false)?;
                let access_mode = match self.routes.providers() {
                    Some(config)
                        if config.values().any(|provider| {
                            provider.upstream() == Some(&row.platform)
                                && provider.direct()
                                && provider.models().contains_key(&row.model)
                        }) =>
                    {
                        "direct"
                    }
                    Some(_) => "oauth",
                    None => "local",
                };
                let limit = route.limit();
                Some(application::catalog::Capability {
                    platform: row.platform,
                    model: row.model,
                    access_mode,
                    limit,
                    fallback: row.is_fallback,
                    billable: row.billable,
                })
            })
            .collect())
    }
}
