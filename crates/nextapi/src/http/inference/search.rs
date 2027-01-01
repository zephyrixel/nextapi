use super::*;
use serde::Deserialize;
use serde_json::{Value, json};
use wire::native::action::{Action, Kind, Search};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueryBody {
    model: String,
    #[serde(alias = "input")]
    query: String,
    max_results: Option<usize>,
    #[serde(default)]
    connector: bool,
}

pub async fn search(
    State(engine): State<crate::invoke::Driver>,
    State(gate): State<InvocationAccess>,
    headers: HeaderMap,
    material: Credential,
    axum::extract::OriginalUri(uri): axum::extract::OriginalUri,
    Json(q): Json<QueryBody>,
) -> Result<Response> {
    let kind = if uri.path().ends_with("/x_search") {
        Search::X
    } else {
        Search::Web
    };
    let limit = q.max_results.unwrap_or(5);
    if q.query.trim().is_empty()
        || q.query.len() > 8192
        || !(1..=20).contains(&limit)
        || q.connector && kind == Search::X
    {
        return Err(ErrorCode::InvalidInput);
    }
    let mut a = Action::new(
        Kind::Search(kind),
        q.model,
        json!({"query":q.query,"max_results":limit}),
    );
    a.limit = limit;
    a.proxy = q.connector;
    run(engine, gate, headers, material, a.input()).await
}

pub async fn alpha(
    State(engine): State<crate::invoke::Driver>,
    State(gate): State<InvocationAccess>,
    headers: HeaderMap,
    material: Credential,
    Json(body): Json<Value>,
) -> Result<Response> {
    let model = body["model"]
        .as_str()
        .ok_or(ErrorCode::InvalidInput)?
        .to_owned();
    if body.as_object().is_none_or(|m| {
        m.len() < 2
            || m.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "model"
                        | "query"
                        | "input"
                        | "tools"
                        | "action"
                        | "search"
                        | "user_location"
                        | "instructions"
                        | "search_context_size"
                        | "request"
                        | "messages"
                )
            })
    }) {
        return Err(ErrorCode::InvalidInput);
    }
    run(
        engine,
        gate,
        headers,
        material,
        Action::new(Kind::Search(Search::Alpha), model, body).input(),
    )
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Native {
    model: String,
    input: String,
    tools: [Tool; 1],
    store: Option<bool>,
    stream: Option<bool>,
    tool_choice: Option<String>,
    include: Option<Vec<String>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tool {
    r#type: String,
}

impl Native {
    pub fn input(self) -> Result<Input> {
        let kind = match self.tools[0].r#type.as_str() {
            "web_search" => Search::Web,
            "x_search" => Search::X,
            _ => return Err(ErrorCode::Unsatisfied),
        };
        if self.input.trim().is_empty()
            || self.input.len() > 65536
            || self.store == Some(true)
            || self.stream == Some(true)
            || self.tool_choice.is_some_and(|s| s != "required")
            || self
                .include
                .is_some_and(|v| kind != Search::Web || v != ["web_search_call.action.sources"])
        {
            return Err(ErrorCode::Unsatisfied);
        }
        let mut a = Action::new(Kind::Search(kind), self.model, json!({"query":self.input}));
        a.native = true;
        Ok(a.input())
    }
}

pub async fn connector(
    State(integrations): State<crate::integrations::Configured>,
    State(search): State<storage::PgSearch>,
    State(waiting): State<std::sync::Arc<storage::RedisWaitRoom>>,
    Admin(actor): Admin,
    Path((provider, group)): Path<(String, i64)>,
    method: axum::http::Method,
    headers: HeaderMap,
) -> Result<Json<Value>> {
    let config = integrations.as_ref().ok_or(ErrorCode::NotFound)?;
    let client = config
        .upstream
        .oauth
        .get(&provider)
        .ok_or(ErrorCode::NotFound)?;
    let quota = client.search_quota(group).ok_or(ErrorCode::Forbidden)?;
    if method == axum::http::Method::POST {
        waiting.throttle_subject("discovery", actor.id, 10).await?;
        client
            .test_search()
            .await
            .map_err(|_| ErrorCode::Upstream)?;
    } else if method == axum::http::Method::DELETE {
        let cmd = command(&actor, &headers, "reset_search", Some(group), &provider)?;
        search.reset_search(cmd, &provider, group).await?;
    }
    let used = search.search_used(&provider, group).await?;
    Ok(Json(
        json!({"provider":provider,"group_id":group.to_string(),"quota":quota,"used":used}),
    ))
}
