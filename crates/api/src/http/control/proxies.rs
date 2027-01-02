use crate::http::{
    dto::parse_instant,
    error::{Error, ErrorEnvelope},
    session::Admin,
    write::{authenticated, id, revision, text},
};
use application::proxies::{Commands, Inventory};
type Clear = crate::http::Operation<(application::write::AuthenticatedWrite, i64, String), ()>;
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{delete, get, post, put},
};
use pool::resources::proxies::{Directory, Route};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;
type Configured = Arc<Option<Directory>>;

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

#[utoipa::path(get,path="/api/v2/admin/proxies",tag="proxies",operation_id="proxyDirectory",
 responses((status=200,body=ProxyDirectory),(status="default",body=ErrorEnvelope)))]
pub async fn list<S: Inventory>(
    State((inventory, directory)): State<(S, Configured)>,
    Admin(_): Admin,
) -> Result<Json<ProxyDirectory>> {
    let directory = directory.as_ref().as_ref().ok_or(Error::Unsatisfied)?;
    let routes = inventory.routes().await?;
    let names: Vec<_> = directory
        .keys()
        .cloned()
        .chain(routes.iter().map(|r| r.name.clone()))
        .collect();
    let quality = inventory.quality(&names).await?;
    Ok(Json(ProxyDirectory {
        routes: routes
            .into_iter()
            .map(|r| ProxyRoute {
                id: Some(r.id.to_string()),
                revision: Some(r.revision.to_string()),
                name: r.name,
                transport: r.transport,
                fallback: r.fallback,
                expires_at: r
                    .expires_at
                    .and_then(|t| chrono::DateTime::from_timestamp_micros(t.as_micros()))
                    .map(|t| t.to_rfc3339()),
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

#[utoipa::path(put,path="/api/v2/admin/proxies",tag="proxies",operation_id="saveProxy",request_body=ProxyRoute,
 params(("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn save<S: Commands>(
    State((commands, directory)): State<(S, Configured)>,
    Admin(actor): Admin,
    h: HeaderMap,
    Json(input): Json<ProxyRoute>,
) -> Result<StatusCode> {
    let directory = directory.as_ref().as_ref().ok_or(Error::Unsatisfied)?;
    let key = input.id.as_deref().map(id).transpose()?;
    let cmd = authenticated(&actor, &h, key, &input)?;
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
        expires_at: input.expires_at.as_deref().map(parse_instant).transpose()?,
    };
    let groups = route.allowed_groups(directory).ok_or(Error::InvalidInput)?;
    commands.save(cmd, route, groups).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete,path="/api/v2/admin/proxies/{id}",tag="proxies",operation_id="removeProxy",params(("id"=String,Path),
 ("Idempotency-Key"=String,Header),("If-Match"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn remove<S: Commands>(
    State(commands): State<S>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &h, Some(key), &())?;
    commands.delete(cmd, key, revision(&h)?).await?;
    Ok(StatusCode::NO_CONTENT)
}
#[utoipa::path(post,path="/api/v2/admin/accounts/{id}/clear-limit",tag="proxies",operation_id="clearModelLimit",request_body=String,
 params(("id"=String,Path),("Idempotency-Key"=String,Header)),responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn clear(
    State(clear): State<Clear>,
    Admin(actor): Admin,
    h: HeaderMap,
    Path(key): Path<i64>,
    Json(model): Json<String>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &h, Some(key), &model)?;
    clear((cmd, key, text(model)?)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes<I: Inventory, C: Commands>(
    inventory: I,
    commands: C,
    limits: Clear,
    directory: Option<Directory>,
) -> Router {
    let directory = Arc::new(directory);
    Router::new()
        .route(
            "/admin/proxies",
            get(list::<I>)
                .with_state((inventory, directory.clone()))
                .merge(put(save::<C>).with_state((commands.clone(), directory))),
        )
        .route(
            "/admin/proxies/{id}",
            delete(remove::<C>).with_state(commands),
        )
        .route(
            "/admin/accounts/{id}/clear-limit",
            post(clear).with_state(limits),
        )
}
