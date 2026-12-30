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
                let protocol = client.protocol()?;
                if !protocol.supports(operation) {
                    return None;
                }
                Some(Route::Remote {
                    provider: name,
                    protocol,
                    model: client.models().get(alias)?,
                })
            }),
            #[cfg(feature = "fixtures")]
            Self::Fixtures { .. } => {
                matches!(platform, "simulated" | "compatible").then_some(Route::Fixture)
            }
        }
    }
}

impl<'a> Route<'a> {
    pub(crate) fn select(&self, catalog: &mut Catalog) {
        match self {
            Self::Remote { provider, .. } => catalog.require_provider(provider),
            #[cfg(feature = "fixtures")]
            Self::Fixture => {}
        }
    }

    pub(crate) fn available(&self, providers: &[String]) -> bool {
        match self {
            Self::Remote { provider, .. } => providers.iter().any(|p| p == provider),
            #[cfg(feature = "fixtures")]
            Self::Fixture => !providers.is_empty(),
        }
    }

    pub(crate) fn model(&self, _alias: &'a str) -> &'a str {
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

    pub(super) fn prepare(
        &self,
        _platform: &str,
        input: &Chat,
        format: Format,
    ) -> Result<(Target, u32)> {
        match self {
            Self::Remote {
                provider,
                protocol,
                model,
            } => {
                let request = protocol
                    .prepare(model, input, format)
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
                if !providers::simulated::SimulatedConnector::supports_history(
                    _platform, format, input,
                ) {
                    return Err(ErrorCode::Unsatisfied);
                }
                Ok((
                    Target::Fixture(format),
                    input.max_tokens.unwrap_or(30).max(30),
                ))
            }
        }
    }
}
