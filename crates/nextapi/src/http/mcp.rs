//! Streamable HTTP management endpoint. Browser consent uses the control
//! session. Transport requests can use only an explicitly delegated bearer.
mod oauth;
mod tools;
use super::{common::*, dto::ErrorCode};
use access::delegation::Binding;
use api::http::mcp::{Message, PROTOCOLS, bearer, challenge, rpc_error};
use axum::{
    Router,
    routing::{delete, get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use storage::pg::mcp::Access;

crate::substate! {
    Connection {
        mcp: storage::PgMcp,
        waiting: std::sync::Arc<storage::RedisWaitRoom>,
        integrations: crate::integrations::Configured,
        origin: String,
    }
}

pub fn routes() -> Router<Services> {
    Router::new()
        .route(
            "/.well-known/oauth-protected-resource",
            get(oauth::resource),
        )
        .route(
            "/.well-known/oauth-protected-resource/api/v2/mcp",
            get(oauth::resource),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(oauth::server),
        )
        .route("/api/v2/mcp/oauth/register", post(oauth::register))
        .route("/api/v2/mcp/oauth/token", post(oauth::token))
        .route("/api/v2/mcp/oauth/revoke", post(oauth::revoke))
        .route("/api/v2/mcp", post(message).get(stream).delete(close))
}
pub fn control() -> Router<Services> {
    Router::new()
        .route("/me/mcp", get(oauth::connections))
        .route("/me/mcp/revoked", delete(oauth::purge))
        .route("/me/mcp/{id}", delete(oauth::remove))
        .route("/me/mcp/consent", post(oauth::consent))
}
async fn access(connection: &Connection, h: &HeaderMap) -> Result<(Access, Vec<u8>), Response> {
    let Some(raw) = bearer(h) else {
        return Err(challenge(&connection.origin));
    };
    let hash = digest(raw);
    let a = connection
        .mcp
        .mcp_access(&hash)
        .await
        .map_err(|e| match e {
            storage::StorageError::Authentication => challenge(&connection.origin),
            _ => ErrorCode::from(e).into_response(),
        })?;
    if !access::site::visible(
        connection
            .integrations
            .as_ref()
            .is_some_and(|c| c.publication.admin_only),
        a.actor.admin,
    ) {
        return Err(ErrorCode::Forbidden.into_response());
    }
    connection
        .waiting
        .throttle_subject("mcp", a.actor.id, 300)
        .await
        .map_err(|e| ErrorCode::from(e).into_response())?;
    Ok((a, hash))
}
fn header<'a>(h: &'a HeaderMap, name: &str) -> Result<Option<&'a str>> {
    if h.get_all(name).iter().count() > 1 {
        return Err(ErrorCode::InvalidInput);
    }
    h.get(name)
        .map(|v| v.to_str().map_err(|_| ErrorCode::InvalidInput))
        .transpose()
}
fn session(h: &HeaderMap) -> Result<Vec<u8>> {
    Ok(digest(
        header(h, "mcp-session-id")?.ok_or(ErrorCode::InvalidInput)?,
    ))
}
async fn stream(
    State(connection): State<Connection>,
    State(shutdown): State<tokio_util::sync::CancellationToken>,
    h: HeaderMap,
) -> Result<Response, Response> {
    let (a, hash) = access(&connection, &h).await?;
    let key = session(&h).map_err(IntoResponse::into_response)?;
    let version = header(&h, "mcp-protocol-version").map_err(IntoResponse::into_response)?;
    let (_, revision) = connection
        .mcp
        .resume_mcp(a.delegation, &key, &hash, version, false, true)
        .await
        .map_err(|e| ErrorCode::from(e).into_response())?;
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
async fn close(State(connection): State<Connection>, h: HeaderMap) -> Result<StatusCode, Response> {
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
        .map_err(|e| ErrorCode::from(e).into_response())?;
    Ok(StatusCode::NO_CONTENT)
}
async fn message(
    State(connection): State<Connection>,
    State(services): State<Services>,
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
            .map_err(|e| ErrorCode::from(e).into_response())?;
        let body = success(
            json!({"protocolVersion":version,"serverInfo":{"name":"nextapi","version":env!("CARGO_PKG_VERSION")},"capabilities":{"tools":{"listChanged":false}}}),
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
        .map_err(|e| ErrorCode::from(e).into_response())?;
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
                .map_err(|e| ErrorCode::from(e).into_response())?;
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
            let result = tools::invoke(&services, a, binding, tool, args).await;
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
