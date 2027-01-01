use super::*;
use crate::http::session::Session;
use application::mcp::{Approval, Exchange};
use axum::{
    Extension, Form,
    extract::{FromRequestParts, Path},
    http::request::Parts,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use url::Url;

type Confirmation<'a> = Pin<Box<dyn Future<Output = Result<(), Response>> + Send + 'a>>;
pub type Confirm =
    Arc<dyn for<'a> Fn(&'a Actor, HeaderMap, String) -> Confirmation<'a> + Send + Sync>;

pub fn public_routes<S: Store>(origin: String, store: S) -> Router {
    Router::new()
        .route(
            "/.well-known/oauth-protected-resource",
            get(resource).with_state(origin.clone()),
        )
        .route(
            "/.well-known/oauth-protected-resource/api/v2/mcp",
            get(resource).with_state(origin.clone()),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(server).with_state(origin.clone()),
        )
        .route(
            "/api/v2/mcp/oauth/register",
            post(register::<S>).with_state(store.clone()),
        )
        .route(
            "/api/v2/mcp/oauth/token",
            post(token::<S>).with_state((origin, store.clone())),
        )
        .route(
            "/api/v2/mcp/oauth/revoke",
            post(revoke::<S>).with_state(store),
        )
}

pub fn control_routes<S: Store>(origin: String, store: S, confirm: Confirm) -> Router {
    Router::new()
        .route(
            "/me/mcp",
            get(connections::<S>).with_state((store.clone(), origin.clone())),
        )
        .route(
            "/me/mcp/revoked",
            delete(purge::<S>).with_state(store.clone()),
        )
        .route(
            "/me/mcp/{id}",
            delete(remove::<S>).with_state(store.clone()),
        )
        .route(
            "/me/mcp/consent",
            post(consent::<S>).with_state((origin, store, confirm)),
        )
}

struct User(Actor);

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        let Extension(session) = Extension::<Session>::from_request_parts(parts, state)
            .await
            .map_err(|_| Error::Unavailable)?;
        Ok(Self(session.user(parts).await?))
    }
}

fn rejection(failure: Failure) -> Response {
    Error::from(failure).into_response()
}

async fn resource(State(site_origin): State<String>) -> Json<Value> {
    Json(
        json!({"resource":format!("{}/api/v2/mcp",site_origin),"authorization_servers":[site_origin],"bearer_methods_supported":["header"],"scopes_supported":tools::names()}),
    )
}
async fn server(State(site_origin): State<String>) -> Json<Value> {
    let o = &site_origin;
    Json(
        json!({"issuer":o,"authorization_endpoint":format!("{o}/mcp/authorize"),"token_endpoint":format!("{o}/api/v2/mcp/oauth/token"),
 "registration_endpoint":format!("{o}/api/v2/mcp/oauth/register"),"revocation_endpoint":format!("{o}/api/v2/mcp/oauth/revoke"),
 "response_types_supported":["code"],"grant_types_supported":["authorization_code","refresh_token"],"code_challenge_methods_supported":["S256"],
 "token_endpoint_auth_methods_supported":["none"],"revocation_endpoint_auth_methods_supported":["none"],"scopes_supported":tools::names()}),
    )
}
fn redirect(raw: &str) -> Option<Url> {
    let url = Url::parse(raw).ok()?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"));
    (raw.len() <= 2048
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && (url.scheme() == "https" || (local && url.scheme() == "http"))
        && !url
            .query_pairs()
            .any(|(k, _)| matches!(k.as_ref(), "state" | "code" | "error" | "iss")))
    .then_some(url)
}
#[derive(Deserialize)]
struct Registration {
    client_name: Option<String>,
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: Option<String>,
    grant_types: Option<Vec<String>>,
    response_types: Option<Vec<String>>,
}
fn failure(code: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({"error":code}))).into_response()
}
async fn register<S: Store>(State(mcp): State<S>, Json(b): Json<Registration>) -> Response {
    let name = b.client_name.unwrap_or_else(|| "MCP client".into());
    if name.trim().is_empty()
        || name.len() > 128
        || name.contains(char::is_control)
        || !(1..=8).contains(&b.redirect_uris.len())
        || b.redirect_uris.iter().any(|s| redirect(s).is_none())
        || b.token_endpoint_auth_method.is_some_and(|m| m != "none")
        || b.grant_types.is_some_and(|list| {
            list.iter()
                .any(|s| !matches!(s.as_str(), "authorization_code" | "refresh_token"))
        })
        || b.response_types.is_some_and(|list| list != ["code"])
    {
        return failure("invalid_client_metadata");
    }
    let client = random_value();
    if let Err(e) = mcp.register_mcp(&client, &name, &b.redirect_uris).await {
        return Error::from(e).into_response();
    }
    (StatusCode::CREATED,Json(json!({"client_id":client,"client_name":name,"redirect_uris":b.redirect_uris,
     "token_endpoint_auth_method":"none","response_types":["code"],"grant_types":["authorization_code","refresh_token"]}))).into_response()
}
#[derive(Deserialize)]
struct Consent {
    client_id: String,
    redirect_uri: String,
    response_type: String,
    code_challenge: String,
    code_challenge_method: String,
    resource: Option<String>,
    state: Option<String>,
    scope: Option<String>,
    approved: Option<Vec<String>>,
    password: Option<String>,
}
fn audience(site_origin: &str, resource: Option<&str>) -> bool {
    resource.is_none_or(|s| s == format!("{}/api/v2/mcp", site_origin))
}
async fn consent<S: Store>(
    State((site_origin, mcp, confirm)): State<(String, S, Confirm)>,
    User(actor): User,
    h: HeaderMap,
    Json(b): Json<Consent>,
) -> Result<Json<Value>, Response> {
    let client = mcp.mcp_client(&b.client_id).await.map_err(rejection)?;
    let mut url = redirect(&b.redirect_uri).ok_or_else(|| Error::InvalidInput.into_response())?;
    if b.response_type != "code"
        || !client.redirects.contains(&b.redirect_uri)
        || b.code_challenge_method != "S256"
        || b.code_challenge.len() != 43
        || !URL_SAFE_NO_PAD
            .decode(&b.code_challenge)
            .is_ok_and(|v| v.len() == 32)
        || !audience(&site_origin, b.resource.as_deref())
        || b.state.as_ref().is_some_and(|v| v.len() > 2048)
    {
        return Err(Error::InvalidInput.into_response());
    }
    let scopes = if let Some(raw) = b.scope {
        let list: Vec<String> = raw.split_ascii_whitespace().map(String::from).collect();
        if list.is_empty()
            || list.len() > 37
            || list.iter().collect::<std::collections::BTreeSet<_>>().len() != list.len()
            || list
                .iter()
                .any(|s| tools::lookup(s).is_none_or(|t| !actor.admin && t.admin()))
        {
            return Err(Error::Forbidden.into_response());
        }
        list
    } else {
        tools::names()
            .into_iter()
            .filter(|s| tools::lookup(s).is_some_and(|t| !t.admin() && !t.write))
            .map(String::from)
            .collect()
    };
    let Some(approved) = b.approved else {
        return Ok(Json(
            json!({"client":client.name,"redirect_uri":b.redirect_uri,"tools":tools::list(actor.admin,&scopes)}),
        ));
    };
    if let Some(state) = b.state {
        url.query_pairs_mut().append_pair("state", &state);
    }
    url.query_pairs_mut().append_pair("iss", &site_origin);
    if approved.is_empty() {
        url.query_pairs_mut().append_pair("error", "access_denied");
    } else {
        if approved.len() > 37
            || approved
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != approved.len()
            || approved.iter().any(|s| !scopes.contains(s))
        {
            return Err(Error::Forbidden.into_response());
        }
        if approved
            .iter()
            .any(|s| tools::lookup(s).is_some_and(|t| t.write || t.admin()))
        {
            let password = b.password.ok_or_else(|| Error::Forbidden.into_response())?;
            confirm(&actor, h, password).await?;
        }
        let code = random_value();
        mcp.approve_mcp(
            &actor,
            Approval {
                client: &b.client_id,
                redirect: &b.redirect_uri,
                challenge: &b.code_challenge,
                code: &digest(&code),
                scopes: &approved,
            },
        )
        .await
        .map_err(rejection)?;
        url.query_pairs_mut().append_pair("code", &code);
    }
    Ok(Json(json!({"location":url.as_str()})))
}
#[derive(Deserialize)]
struct Token {
    grant_type: String,
    client_id: String,
    code: Option<String>,
    code_verifier: Option<String>,
    redirect_uri: Option<String>,
    resource: Option<String>,
    refresh_token: Option<String>,
    scope: Option<String>,
}
async fn token<S: Store>(
    State((site_origin, mcp)): State<(String, S)>,
    Form(b): Form<Token>,
) -> Response {
    if !audience(&site_origin, b.resource.as_deref()) {
        return failure("invalid_target");
    }
    if b.scope.is_some() {
        return failure("invalid_scope");
    }
    let challenge;
    let (exchange, raw) = match b.grant_type.as_str() {
        "authorization_code" => {
            let (Some(code), Some(v), Some(uri)) =
                (b.code, b.code_verifier, b.redirect_uri.as_deref())
            else {
                return failure("invalid_request");
            };
            if !(43..=128).contains(&v.len())
                || !v
                    .bytes()
                    .all(|x| x.is_ascii_alphanumeric() || b"-._~".contains(&x))
            {
                return failure("invalid_grant");
            }
            challenge = URL_SAFE_NO_PAD.encode(digest(v));
            (
                Exchange::Code {
                    redirect: uri,
                    challenge: &challenge,
                },
                code,
            )
        }
        "refresh_token" => match b.refresh_token {
            Some(r) => (Exchange::Refresh, r),
            None => return failure("invalid_request"),
        },
        _ => return failure("unsupported_grant_type"),
    };
    let access = random_value();
    let refresh = random_value();
    match mcp.exchange_mcp(&b.client_id,exchange,&digest(raw),&digest(&access),&digest(&refresh)).await{
    Ok(scopes)=>Json(json!({"access_token":access,"token_type":"Bearer","expires_in":3600,"refresh_token":refresh,"scope":scopes.join(" ")})).into_response(),
    Err(Failure::Authentication)=>failure("invalid_grant"),
    Err(e)=>Error::from(e).into_response()
 }
}
#[derive(Deserialize)]
struct Revoke {
    client_id: Option<String>,
    token: String,
}
async fn revoke<S: Store>(State(mcp): State<S>, Form(b): Form<Revoke>) -> Result<StatusCode> {
    mcp.revoke_mcp(None, b.client_id.as_deref(), Some(&digest(b.token)))
        .await?;
    Ok(StatusCode::OK)
}
async fn connections<S: Store>(
    State((mcp, site_origin)): State<(S, String)>,
    User(actor): User,
) -> Result<Json<Value>> {
    Ok(Json(
        json!({"endpoint":format!("{}/api/v2/mcp",site_origin),"connections":mcp.connections(actor.id).await?,"scopes":tools::names().into_iter().filter(|s|actor.admin||!access::delegation::admin_tool(s)).collect::<Vec<_>>()}),
    ))
}
async fn purge<S: Store>(State(mcp): State<S>, User(actor): User) -> Result<Json<Value>> {
    Ok(Json(json!({"removed":mcp.purge_mcp(actor.id).await?})))
}

async fn remove<S: Store>(
    State(mcp): State<S>,
    User(actor): User,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    mcp.revoke_mcp(Some((actor.id, id)), None, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redirects_are_exact_and_have_no_reserved_parameters() {
        for s in [
            "http://example.org/",
            "https://example.org/#fragment",
            "https://example.org/?code=1",
            "file:///tmp",
        ] {
            assert!(redirect(s).is_none())
        }
        assert!(redirect("http://127.0.0.1:8989/callback").is_some());
    }
}
