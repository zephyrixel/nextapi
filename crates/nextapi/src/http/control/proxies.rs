use crate::http::{common::*, dto::ErrorCode};
use crate::integrations::Integrations;
use pool::resources::proxies;

#[derive(Clone)]
pub(crate) struct ProxyPolicy {
    pub(crate) config: crate::integrations::Configured,
    pub(crate) routes: storage::ProxyRoutes,
}

impl ProxyPolicy {
    pub(super) fn supports(&self, name: &str) -> bool {
        crate::routing::ModelRoutes::supports_in(
            self.config().map(|c| c.connections.oauth.as_ref()),
            name,
        )
    }

    pub(super) fn config(&self) -> Option<&Integrations> {
        self.config.as_deref()
    }

    pub(super) fn configured(&self) -> Result<&Integrations> {
        self.config().ok_or(ErrorCode::Unsatisfied)
    }

    pub(super) fn groups(&self, transport: &str, fallback: Option<&str>) -> Result<&[i64]> {
        let proxies = &self.configured()?.connections.proxies;
        proxies::groups(transport, fallback, |name| proxies.get(name).map(|p| p.groups.as_slice()))
            .ok_or(ErrorCode::InvalidInput)
    }

    pub(super) async fn allowed_groups(&self, name: &str) -> Result<&[i64]> {
        let config = self.configured()?;
        if name.starts_with('@') {
            let route = self.routes.proxy_route(name).await?;
            let groups = self.groups(&route.transport, None)?;
            config.connections.resolve_route(&route, groups)?;
            Ok(groups)
        } else {
            let groups = self.groups(name, None)?;
            config.connections.proxy(name, groups)?;
            Ok(groups)
        }
    }

    pub(super) async fn check(&self, name: &str, groups: &[i64]) -> Result<()> {
        let config = self.configured()?;
        if name.starts_with('@') {
            config
                .connections
                .resolve_route(&self.routes.proxy_route(name).await?, groups)?;
        } else {
            config.connections.proxy(name, groups)?;
        }
        Ok(())
    }
}

