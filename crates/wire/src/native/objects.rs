use super::{
    Input,
    action::{Action, Cache, Kind},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn reference(input: &Input) -> Option<(&'static str, Option<i64>)> {
    match input {
        Input::Generate { body, .. } => body.cached_content.as_deref().map(|name| {
            (
                "cache",
                name.strip_prefix("cachedContents/")
                    .and_then(|id| id.parse().ok())
                    .filter(|&id| id > 0),
            )
        }),
        Input::Action(action) => action.reference.map(|id| {
            (
                if action.kind == Kind::Interaction {
                    "interaction"
                } else {
                    "cache"
                },
                Some(id),
            )
        }),
        _ => None,
    }
}

pub fn public_reference(body: &mut Value, kind: &str, id: i64) {
    if kind == "cache" {
        body["name"] = format!("cachedContents/{id}").into();
    } else {
        body["id"] = id.to_string().into();
    }
}

pub fn requested_expiry(action: &Action) -> Option<DateTime<Utc>> {
    action.body.get("expireTime")?.as_str()?.parse().ok()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interaction {
    model: String,
    input: String,
    pub previous_interaction_id: Option<String>,
    system_instruction: Option<String>,
    #[serde(default)]
    stream: bool,
    store: Option<bool>,
}

impl Interaction {
    pub fn input(self, previous: Option<i64>) -> Option<Input> {
        if self.stream
            || self.store == Some(false)
            || self.input.trim().is_empty()
            || self.input.len() > 65536
        {
            return None;
        }
        let mut body = json!({"input":self.input,"store":true});
        if let Some(system) = self.system_instruction {
            body["system_instruction"] = system.into()
        }
        let mut a = Action::new(Kind::Interaction, self.model, body);
        a.reference = previous;
        Some(a.input())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Create {
    model: String,
    display_name: Option<String>,
    contents: Vec<Content>,
    system_instruction: Option<Content>,
    pub ttl: Option<String>,
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Content {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    parts: Vec<Text>,
}
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Text {
    text: String,
}

impl Create {
    pub fn input(self, ttl: u32) -> Option<Input> {
        if self.contents.is_empty()
            || self
                .contents
                .iter()
                .chain(&self.system_instruction)
                .any(|c| {
                    c.role
                        .as_deref()
                        .is_some_and(|r| !matches!(r, "user" | "model" | "system"))
                        || c.parts.is_empty()
                        || c.parts.iter().any(|p| p.text.is_empty())
                })
        {
            return None;
        }
        let model = self
            .model
            .strip_prefix("models/")
            .unwrap_or(&self.model)
            .to_owned();
        let mut body = json!({"contents":self.contents,"ttl":format!("{ttl}s")});
        if let Some(system) = self.system_instruction {
            body["systemInstruction"] = json!(system)
        }
        if let Some(name) = self.display_name {
            body["displayName"] = name.into()
        }
        let mut a = Action::new(Kind::Cache(Cache::Create), model, body);
        a.seconds = ttl;
        Some(a.input())
    }
}

pub fn read(cache: Cache, id: i64) -> Input {
    let mut action = Action::new(Kind::Cache(cache), String::new(), json!({}));
    action.reference = Some(id);
    action.input()
}

pub fn update(id: i64, expiry: DateTime<Utc>) -> Input {
    let mut action = Action::new(
        Kind::Cache(Cache::Update),
        String::new(),
        json!({"expireTime":expiry}),
    );
    action.reference = Some(id);
    action.input()
}
