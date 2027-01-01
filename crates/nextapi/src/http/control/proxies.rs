use crate::http::{
    common::*,
    dto::{ErrorCode, ErrorEnvelope},
};
use crate::integrations::Integrations;
use serde::{Deserialize, Serialize};
use storage::pg::proxies::Route;
use utoipa::ToSchema;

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
        let primary = proxies.get(transport).ok_or(ErrorCode::InvalidInput)?;
        if fallback.is_some_and(|f| {
            f == transport
                || !proxies
                    .get(f)
                    .is_some_and(|p| primary.groups.iter().all(|g| p.groups.contains(g)))
        }) {
            return Err(ErrorCode::InvalidInput);
        }
        Ok(&primary.groups)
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

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProxyRoute {
    id: Option<String>,
    revision: Option<String>,
    name: String,
    transport: String,
    fallback: Option<String>,
    expires_at: Option<String>,
}
#[derive(Serialize, ToSchema)]
pub struct Transport {
    name: String,
    samples: i64,
    succeeded: i64,
    p95_ms: Option<i32>,
    accounts: Vec<String>,
}
#[derive(Serialize, ToSchema)]
pub struct ProxyDirectory {
    routes: Vec<ProxyRoute>,
    transports: Vec<Transport>,
}

#[utoipa::path(get,path="/api/v2/admin/proxies",operation_id="proxyDirectory",
 responses((status=200,body=ProxyDirectory),(status="default",body=ErrorEnvelope)))]
pub async fn list(
    State((inventory, policy)): State<(storage::PgResourceInventory, ProxyPolicy)>,
    Admin(_): Admin,
) -> Result<Json<ProxyDirectory>> {
    let config = policy.configured()?;
    let routes = inventory.proxy_routes().await?;
    let names: Vec<_> = config
        .connections
        .proxies
        .keys()
        .cloned()
        .chain(routes.iter().map(|r| r.name.clone()))
        .collect();
    let quality = inventory.proxy_quality(&names).await?;
    Ok(Json(ProxyDirectory {
        routes: routes
            .into_iter()
            .map(|r| ProxyRoute {
                id: Some(r.id.to_string()),
                revision: Some(r.revision.to_string()),
                name: r.name,
                transport: r.transport,
                fallback: r.fallback,
                expires_at: r.expires_at.map(|t| t.to_rfc3339()),
            })
            .collect(),
        transports: quality
            .into_iter()
            .map(|q| Transport {
                name: q.name,
                samples: q.samples,
                succeeded: q.succeeded,
                p95_ms: q.p95,
                accounts: q.linked.iter().map(i64::to_string).collect(),
            })
            .collect(),
    }))
}

#[utoipa::path(put,path="/api/v2/admin/proxies",operation_id="saveProxy",request_body=ProxyRoute,
 params(("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn save(
    State((proxies, policy)): State<(storage::PgProxies, ProxyPolicy)>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(input): Json<ProxyRoute>,
) -> Result<StatusCode> {
    policy.configured()?;
    let key = input.id.as_deref().map(id).transpose()?;
    let cmd = authenticated_write(&actor, &h, key, &input)?;
    if key.is_some() != input.revision.is_some()
        || !input.name.starts_with('@')
        || !(2..=40).contains(&input.name.len())
        || !input.name[1..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return Err(ErrorCode::InvalidInput);
    }
    let groups = policy.groups(&input.transport, input.fallback.as_deref())?;
    let route = Route {
        id: key.unwrap_or_default(),
        revision: input
            .revision
            .as_deref()
            .map(id)
            .transpose()?
            .unwrap_or_default(),
        name: input.name,
        transport: input.transport,
        fallback: input.fallback,
        expires_at: input.expires_at.as_deref().map(instant).transpose()?,
    };
    proxies.save_proxy(cmd, route, groups).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete,path="/api/v2/admin/proxies/{id}",operation_id="removeProxy",params(("id"=String,Path),
 ("Idempotency-Key"=String,Header),("If-Match"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn remove(
    State(proxies): State<storage::PgProxies>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let cmd = authenticated_write(&actor, &h, Some(key), &())?;
    proxies.delete_proxy(cmd, key, revision(&h)?).await?;
    Ok(StatusCode::NO_CONTENT)
}
#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/clear-limit",operation_id="clearModelLimit",request_body=String,
 params(("id"=String,Path),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn clear(
    State(proxies): State<storage::PgProxies>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
    Json(model): Json<String>,
) -> Result<StatusCode> {
    let cmd = authenticated_write(&actor, &h, Some(key), &model)?;
    proxies.clear_limit(cmd, key, text(model)?).await?;
    Ok(StatusCode::NO_CONTENT)
}
