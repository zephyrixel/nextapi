use super::{
    Input,
    action::{Action, Kind, Search},
};
use serde::Deserialize;
use serde_json::{Value, json};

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

impl QueryBody {
    pub fn input(self, kind: Search) -> Option<Input> {
        let limit = self.max_results.unwrap_or(5);
        if self.query.trim().is_empty()
            || self.query.len() > 8192
            || !(1..=20).contains(&limit)
            || self.connector && kind == Search::X
        {
            return None;
        }
        let mut a = Action::new(
            Kind::Search(kind),
            self.model,
            json!({"query":self.query,"max_results":limit}),
        );
        a.limit = limit;
        a.proxy = self.connector;
        Some(a.input())
    }
}

pub fn alpha(body: Value) -> Option<Input> {
    let model = body["model"].as_str()?.to_owned();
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
        return None;
    }
    Some(Action::new(Kind::Search(Search::Alpha), model, body).input())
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
    pub fn input(self) -> Option<Input> {
        let kind = match self.tools[0].r#type.as_str() {
            "web_search" => Search::Web,
            "x_search" => Search::X,
            _ => return None,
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
            return None;
        }
        let mut a = Action::new(Kind::Search(kind), self.model, json!({"query":self.input}));
        a.native = true;
        Some(a.input())
    }
}
