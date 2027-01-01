pub mod oauth;
pub mod tools;

use access::{Actor, delegation::Binding};
use application::{
    mcp::{Access, Store},
    write::Failure,
};
use axum::{
    Router,
    extract::State,
    routing::{delete, get, post},
};
use std::{future::Future, pin::Pin, sync::Arc};
use tokio_util::sync::CancellationToken;

use super::{error::Error, session::digest};

type Result<T, E = Error> = std::result::Result<T, E>;
type ToolResponse = Pin<Box<dyn Future<Output = Result<Value, Value>> + Send>>;
pub type Dispatch =
    Arc<dyn Fn(Actor, Binding, tools::Operation, tools::Arguments) -> ToolResponse + Send + Sync>;

type ThrottleResponse = Pin<Box<dyn Future<Output = Result<(), Failure>> + Send>>;
pub type Throttle = Arc<dyn Fn(i64) -> ThrottleResponse + Send + Sync>;

fn random_value() -> String {
    use rand::{Rng, rngs::OsRng};
    hex::encode(OsRng.r#gen::<[u8; 32]>())
}

#[derive(Clone)]
pub struct Connection<S> {
    pub mcp: S,
    pub throttle: Throttle,
    pub origin: String,
    pub admin_only: bool,
    pub version: &'static str,
}

pub fn routes<S: Store>(
    connection: Connection<S>,
    shutdown: CancellationToken,
    dispatch: Dispatch,
) -> Router {
    Router::new().route(
        "/api/v2/mcp",
        post(message)
            .with_state((connection.clone(), dispatch))
            .merge(get(stream::<S>).with_state((connection.clone(), shutdown)))
            .merge(delete(close::<S>).with_state(connection)),
    )
}

use axum::{
    Json,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

pub const PROTOCOLS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

#[derive(Deserialize)]
pub struct Message {
    pub jsonrpc: String,
    pub method: String,
    pub id: Option<Value>,
    #[serde(default)]
    pub params: Value,
}

pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (kind, token) = headers
        .get("authorization")?
        .to_str()
        .ok()?
        .split_once(' ')?;
    (kind.eq_ignore_ascii_case("bearer")
        && !token.is_empty()
        && headers.get_all("authorization").iter().count() == 1)
        .then_some(token)
}

pub fn challenge(site_origin: &str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(
            "www-authenticate",
            format!("Bearer resource_metadata=\"{site_origin}/.well-known/oauth-protected-resource/api/v2/mcp\""),
        )],
    ).into_response()
}

pub fn rpc_error(id: Value, code: i32, message: &str) -> Response {
    Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})).into_response()
}

async fn access<S: Store>(
    connection: &Connection<S>,
    h: &HeaderMap,
) -> Result<(Access, Vec<u8>), Response> {
    let Some(raw) = bearer(h) else {
        return Err(challenge(&connection.origin));
    };
    let hash = digest(raw);
    let a = connection
        .mcp
        .mcp_access(&hash)
        .await
        .map_err(|e| match e {
            Failure::Authentication => challenge(&connection.origin),
            _ => Error::from(e).into_response(),
        })?;
    if !access::site::visible(connection.admin_only, a.actor.admin) {
        return Err(Error::Forbidden.into_response());
    }
    (connection.throttle)(a.actor.id)
        .await
        .map_err(|e| Error::from(e).into_response())?;
    Ok((a, hash))
}
fn header<'a>(h: &'a HeaderMap, name: &str) -> Result<Option<&'a str>> {
    if h.get_all(name).iter().count() > 1 {
        return Err(Error::InvalidInput);
    }
    h.get(name)
        .map(|v| v.to_str().map_err(|_| Error::InvalidInput))
        .transpose()
}
fn session(h: &HeaderMap) -> Result<Vec<u8>> {
    Ok(digest(
        header(h, "mcp-session-id")?.ok_or(Error::InvalidInput)?,
    ))
}
async fn stream<S: Store>(
    State((connection, shutdown)): State<(Connection<S>, tokio_util::sync::CancellationToken)>,
    h: HeaderMap,
) -> Result<Response, Response> {
    let (a, hash) = access(&connection, &h).await?;
    let key = session(&h).map_err(IntoResponse::into_response)?;
    let version = header(&h, "mcp-protocol-version").map_err(IntoResponse::into_response)?;
    let (_, revision) = connection
        .mcp
        .resume_mcp(a.delegation, &key, &hash, version, false, true)
        .await
        .map_err(|e| Error::from(e).into_response())?;
    // This server has no unsolicited notifications. Open a resumable event stream,
    // checking revocation without retaining a database connection.
    let state = (connection.mcp, shutdown, key, hash, true);
    let events = futures_util::stream::unfold(
        state,
        move |(mcp, shutdown, key, hash, first)| async move {
            if !first {
                tokio::select! {_=shutdown.cancelled()=>return None,_=tokio::time::sleep(std::time::Duration::from_secs(20))=>{}}
                if !matches!(mcp.stream_active(&key, &hash, revision).await, Ok(true)) {
                    return None;
                }
            }
            Some((
                Ok::<_, std::convert::Infallible>(
                    axum::response::sse::Event::default().comment("keepalive"),
                ),
                (mcp, shutdown, key, hash, false),
            ))
        },
    );
    Ok(axum::response::Sse::new(events).into_response())
}
async fn close<S: Store>(
    State(connection): State<Connection<S>>,
    h: HeaderMap,
) -> Result<StatusCode, Response> {
    let (a, hash) = access(&connection, &h).await?;
    let version = header(&h, "mcp-protocol-version").map_err(IntoResponse::into_response)?;
    connection
        .mcp
        .close_mcp(
            a.delegation,
            &session(&h).map_err(IntoResponse::into_response)?,
            &hash,
            version,
        )
        .await
        .map_err(|e| Error::from(e).into_response())?;
    Ok(StatusCode::NO_CONTENT)
}
async fn message<S: Store>(
    State((connection, dispatch_tools)): State<(Connection<S>, Dispatch)>,
    h: HeaderMap,
    Json(msg): Json<Message>,
) -> Result<Response, Response> {
    let (a, hash) = access(&connection, &h).await?;
    let id = msg.id.unwrap_or(Value::Null);
    if id.is_f64() || !(msg.params.is_object() || msg.params.is_null()) {
        return Ok(rpc_error(Value::Null, -32600, "Invalid request"));
    }
    if msg.jsonrpc != "2.0" || !(id.is_string() || id.is_number() || id.is_null()) {
        return Ok(rpc_error(Value::Null, -32600, "Invalid request"));
    }
    let success =
        |value: Value| Json(json!({"jsonrpc":"2.0","id":id,"result":value})).into_response();
    if msg.method == "initialize" && !id.is_null() {
        if h.contains_key("mcp-session-id") {
            return Ok(rpc_error(id, -32600, "Unexpected session"));
        }
        let Some(requested) = msg.params["protocolVersion"].as_str() else {
            return Ok(rpc_error(id, -32602, "Missing protocolVersion"));
        };
        let version = if PROTOCOLS.contains(&requested) {
            requested
        } else {
            PROTOCOLS[0]
        };
        let key = random_value();
        connection
            .mcp
            .open_mcp(a.delegation, &hash, &digest(&key), version)
            .await
            .map_err(|e| Error::from(e).into_response())?;
        let body = success(
            json!({"protocolVersion":version,"serverInfo":{"name":"nextapi","version":connection.version},"capabilities":{"tools":{"listChanged":false}}}),
        );
        return Ok(([("mcp-session-id", key)], body).into_response());
    }
    let session = session(&h).map_err(IntoResponse::into_response)?;
    let version = header(&h, "mcp-protocol-version").map_err(IntoResponse::into_response)?;
    let (ready, _) = connection
        .mcp
        .resume_mcp(
            a.delegation,
            &session,
            &hash,
            version,
            id.is_null() && msg.method == "notifications/initialized",
            false,
        )
        .await
        .map_err(|e| Error::from(e).into_response())?;
    if id.is_null() {
        return Ok(StatusCode::ACCEPTED.into_response());
    }
    if msg.method == "ping" {
        return Ok(success(json!({})));
    }
    if !ready {
        return Ok(rpc_error(id, -32600, "Session is not initialized"));
    }
    match msg.method.as_str() {
        "tools/list" => Ok(success(
            json!({"tools":tools::list(a.actor.admin,&a.tools)}),
        )),
        "tools/call" => {
            if msg.params.as_object().is_none_or(|params| {
                params
                    .keys()
                    .any(|k| !matches!(k.as_str(), "name" | "arguments" | "_meta"))
            }) {
                return Ok(rpc_error(id, -32602, "Unexpected parameter"));
            }
            let Some(tool) = msg.params["name"].as_str().and_then(tools::lookup) else {
                return Ok(rpc_error(id, -32602, "Unknown tool"));
            };
            let allowed = tool.allowed(a.actor.admin, &a.tools);
            connection
                .mcp
                .audit_tool(a.actor.id, a.delegation, tool.name, allowed)
                .await
                .map_err(|e| Error::from(e).into_response())?;
            if !allowed {
                return Ok(rpc_error(id, -32602, "Insufficient scope"));
            }
            let binding = Binding {
                delegation: a.delegation,
                tool: tool.name,
                session,
                access: hash,
            };
            let args = msg
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let result = match tool.parse(args) {
                Ok(arguments) => dispatch_tools(a.actor, binding, tool.op, arguments).await,
                Err(error) => Err(json!(error)),
            };
            let (failed, value) = match result {
                Ok(v) => (false, v),
                Err(e) => (true, json!({"error":e})),
            };
            Ok(success(
                json!({"isError":failed,"content":[{"type":"text","text":value.to_string()}]}),
            ))
        }
        _ => Ok(rpc_error(id, -32601, "Method not found")),
    }
}
pub mod views;
