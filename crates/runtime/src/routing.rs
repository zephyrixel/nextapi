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

    pub fn realtime_models(&self) -> Vec<(String, String)> {
        let mut models = Vec::new();
        if let Some(directory) = self.providers() {
            for (name, client) in directory.iter() {
                models.extend(
                    client
                        .models()
                        .keys()
                        .filter(|model| client.route(model, "realtime").is_some())
                        .map(|model| (name.clone(), model.clone())),
                );
            }
        }
        models
    }

    pub fn has_provider(&self, name: &str) -> bool {
        self.providers()
            .and_then(|providers| providers.get(name))
            .and_then(|provider| provider.upstream())
            .is_some()
    }

    pub fn supports_platform(&self, name: &str) -> bool {
        Self::supports_in(self.providers(), name)
    }

    pub fn supports_in(providers: Option<&Providers>, name: &str) -> bool {
        match providers {
            Some(providers) => providers
                .values()
                .any(|client| client.upstream() == Some(name)),
            None => pool::resources::local_platform(name),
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
            Self::Fixtures => (pool::resources::local_platform(platform)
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
                    .map_err(crate::error::adaptation)?;
                Ok((
                    Target::Remote {
                        provider: (*provider).to_owned(),
                        request,
                    },
                    match input {
                        Input::Action(a) => a.bound(model.context_tokens).ok_or(Error::Invalid)?,
                        _ => model.context_tokens,
                    },
                ))
            }
            #[cfg(feature = "fixtures")]
            Self::Fixture => {
                let Input::Conversation(input, format) = input else {
                    return Err(Error::Denied);
                };
                if !providers::simulated::SimulatedConnector::supports_history(
                    _platform, *format, input,
                ) {
                    return Err(Error::Denied);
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
                RouteLookupError::Unavailable => Error::Denied,
                RouteLookupError::Ambiguous => Error::Conflict,
            })
    }
    pub fn discover(
        &self,
        row: &gateway::discovery::Model,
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
            return Err(Error::Denied);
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
    (members, model_routes): (storage::PgMembers, ModelRoutes),
    groups: Vec<core_types::GroupId>,
) -> Result<Vec<application::site::PublicPrice>, application::write::Failure> {
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    let rows = members.public_prices(&groups).await?;
    application::site::visible_prices(rows, |row, op| {
        model_routes
            .route(row.group_id.get(), &row.platform, &row.model, op)
            .is_some()
    })
}

impl application::catalog::Availability for ModelRoutes {
    fn platform(&self, platform: Option<&str>) -> pool::resources::Platform {
        use pool::resources::Platform;
        let mut modes = Platform::default();
        if let Some(directory) = self.providers() {
            for provider in directory
                .values()
                .filter(|p| p.upstream().is_some() && p.upstream() == platform)
            {
                modes.direct |= provider.direct();
                modes.oauth |= !provider.direct();
            }
        } else {
            modes.local = true;
        }
        modes
    }

    fn adapter_model(&self, adapter: &str, model: &str) -> bool {
        self.model(adapter, model).is_some()
    }
}

#[derive(Clone)]
pub struct Discovery {
    pub catalog: storage::PgCatalog,
    pub routes: ModelRoutes,
}

impl Discovery {
    pub async fn capabilities(
        self,
        (user, groups, operation, meter): (i64, Vec<i64>, String, ledger::MeterSpec),
    ) -> Result<Vec<gateway::discovery::Capability>, Error> {
        let models = self.catalog.models(user, &groups, meter).await?;
        let directory = self
            .routes
            .providers()
            .map(providers::models::Directory::new);
        Ok(models
            .into_iter()
            .filter_map(|row| {
                let route = self.routes.discover(&row, &operation, false)?;
                let direct = directory
                    .as_ref()
                    .is_some_and(|d| d.direct(&row.platform, &row.model));
                Some(row.capability(route.limit(), direct))
            })
            .collect())
    }

    pub async fn discover(
        self,
        (invocation, query): (gateway::chat::Invocation, gateway::discovery::Query),
    ) -> Result<Vec<gateway::discovery::Entry>, Error> {
        let models = self
            .catalog
            .models(
                invocation.user.get(),
                &[invocation.group.get()],
                gateway::meter::spec(inference::CallOperation::Generate),
            )
            .await?;
        Ok(query.select(models, |row, op| {
            self.routes
                .discover(row, op, query.dedicated)
                .map(|route| matches!(route,Route::Remote{model,..} if model.pinned))
        }))
    }
}
