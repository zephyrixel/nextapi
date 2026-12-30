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
