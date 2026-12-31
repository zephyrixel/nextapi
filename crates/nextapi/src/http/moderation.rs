//! Raw inputs live only in this bounded check. No prompt, detector response
//! or keyword is included in a persisted event or client-facing error.
use super::{common::*, dto::ErrorCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use gateway::chat::Invocation;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use storage::pg::moderation::{Decision, Guard};
use tokio::sync::Semaphore;
use wire::native::Input;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetectorConfig {
    endpoint: String,
    credential: String,
    engine: String,
    models: Vec<String>,
    images: bool,
    #[serde(default)]
    questions: BTreeMap<String, String>,
}
pub struct Detector {
    config: DetectorConfig,
    client: reqwest::Client,
}
impl Detector {
    pub fn new(config: DetectorConfig, local: bool) -> std::result::Result<Self, &'static str> {
        if outbound::endpoint(&config.endpoint, local).is_none_or(|url| url.query().is_some())
            || config.credential.trim().is_empty()
            || config.models.is_empty()
            || !matches!(config.engine.as_str(), "moderation" | "typesafe" | "safety")
            || (config.engine == "typesafe" && (config.images || config.questions.is_empty()))
        {
            return Err("invalid moderation endpoint");
        }
        Ok(Self {
            config,
            client: outbound::client(Duration::from_secs(5)).map_err(|_| "moderation transport")?,
        })
    }
    pub fn engine(&self) -> &str {
        &self.config.engine
    }
    pub fn models(&self) -> &[String] {
        &self.config.models
    }
    pub fn images(&self) -> bool {
        self.config.images
    }

    pub async fn detect(&self, model: &str, content: &str, image: Option<&str>) -> Result<i32> {
        if !self.config.models.iter().any(|v| v == model) || image.is_some() && !self.config.images
        {
            return Err(ErrorCode::Unsatisfied);
        }
        let payload = match self.engine() {
            "typesafe" => {
                let questions = self
                    .config
                    .questions
                    .iter()
                    .map(|(key, v)| (key, json!({"type":"noul","instructions":v})))
                    .collect::<BTreeMap<_, _>>();
                json!({"model":model,"state":content,"questions":questions})
            }
            "safety" => json!({"model":model,"text":content,"image":image}),
            _ => {
                if let Some(data) = image {
                    json!({"model":model,"input":[{"type":"image_url","image_url":{"url":data}}]})
                } else {
                    json!({"model":model,"input":content})
                }
            }
        };
        let mut reply = self
            .client
            .post(&self.config.endpoint)
            .bearer_auth(&self.config.credential)
            .json(&payload)
            .send()
            .await
            .map_err(|_| ErrorCode::Upstream)?;
        if !reply.status().is_success() {
            return Err(ErrorCode::Upstream);
        }
        let mut body = Vec::new();
        while let Some(bytes) = reply.chunk().await.map_err(|_| ErrorCode::Upstream)? {
            if body.len() + bytes.len() > 65536 {
                return Err(ErrorCode::Upstream);
            }
            body.extend_from_slice(&bytes);
        }
        let v: Value = serde_json::from_slice(&body).map_err(|_| ErrorCode::Upstream)?;
        let scores = match self.engine() {
            "typesafe" => &v["answers"],
            "safety" => &v["scores"],
            _ => &v["results"][0]["category_scores"],
        }
        .as_object()
        .filter(|values| !values.is_empty())
        .ok_or(ErrorCode::Upstream)?;
        if self.engine() == "typesafe"
            && self
                .config
                .questions
                .keys()
                .any(|k| !scores.contains_key(k))
        {
            return Err(ErrorCode::Upstream);
        }
        let mut highest = 0;
        for value in scores.values() {
            let score = if self.engine() == "typesafe" {
                &value["noul"]
            } else {
                value
            };
            let score = score
                .as_f64()
                .filter(|s| (0.0..=1.0).contains(s))
                .ok_or(ErrorCode::Upstream)?;
            highest = highest.max((score * 10000.0).round() as i32);
        }
        Ok(highest)
    }
}

pub fn detector<'a>(app: &'a Services, name: &str) -> Result<&'a Detector> {
    app.integrations()
        .and_then(|c| c.detectors.get(name))
        .ok_or(ErrorCode::Unsatisfied)
}
pub fn word_context(group: i64) -> String {
    format!("moderation/{group}")
}
pub fn words(app: &Services, group: i64, bytes: &mut Option<Vec<u8>>) -> Result<Vec<String>> {
    let Some(bytes) = bytes else {
        return Ok(vec![]);
    };
    let plain = app
        .integrations()
        .ok_or(ErrorCode::Unavailable)?
        .open(word_context(group).as_bytes(), bytes)
        .map_err(|_| ErrorCode::Unavailable)?;
    serde_json::from_slice(plain).map_err(|_| ErrorCode::Unavailable)
}

pub enum Material<'a> {
    Prompt(&'a Input),
    Media(&'a str, Option<&'a [u8]>),
}
impl Material<'_> {
    fn extract(&self, recent: usize) -> (String, Option<String>) {
        match self {
            Self::Prompt(Input::Conversation(c, _)) => {
                let start = if recent == 0 {
                    0
                } else {
                    c.messages
                        .iter()
                        .enumerate()
                        .rev()
                        .filter(|(_, m)| matches!(m, ::inference::chat::Message::User { .. }))
                        .nth(recent - 1)
                        .map_or(0, |(i, _)| i)
                };
                (
                    c.messages[start..]
                        .iter()
                        .filter_map(|m| m.content())
                        .collect::<Vec<_>>()
                        .join("\n"),
                    None,
                )
            }
            Self::Prompt(Input::Action(action)) => {
                let body = &action.body;
                if action.kind == wire::native::action::Kind::SystemOne {
                    return (body.to_string(), None);
                }
                let mut texts: Vec<_> = [
                    "query",
                    "input",
                    "text",
                    "prompt",
                    "instructions",
                    "system_instruction",
                ]
                .iter()
                .filter_map(|key| body[*key].as_str())
                .collect();
                for content in body["contents"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .chain(body.get("systemInstruction"))
                {
                    if let Some(parts) = content["parts"].as_array() {
                        texts.extend(parts.iter().filter_map(|p| p["text"].as_str()));
                    }
                }
                (texts.join("\n"), None)
            }
            Self::Prompt(Input::Embeddings(e)) => (e.texts().join("\n"), None),
            Self::Prompt(Input::Generate { body, .. }) => (body.prompt_text(recent), None),
            Self::Media(prompt, source) => (
                prompt.to_string(),
                source.map(|s| format!("data:image/png;base64,{}", STANDARD.encode(s))),
            ),
        }
    }
}
#[derive(Clone)]
struct Subject {
    invocation: Invocation,
    session: Option<Vec<u8>>,
    revision: i64,
}
impl Subject {
    async fn record(
        &self,
        app: &Services,
        kind: &'static str,
        outcome: &'static str,
        score: Option<i32>,
    ) -> Result<()> {
        let i = &self.invocation;
        app.store
            .record_decision(Decision {
                call: i.id.get(),
                user: i.user.get(),
                grant: i.grant.get(),
                group: i.group.get(),
                revision: self.revision,
                session: self.session.as_deref(),
                kind,
                outcome,
                score,
            })
            .await?;
        Ok(())
    }
}

pub async fn provider_refusal(
    app: &Services,
    i: &Invocation,
    session: Option<&[u8]>,
) -> Result<()> {
    if let Some(g) = app
        .store
        .guard(i.group.get(), i.user.get(), session)
        .await?
        && g.policy.mode != "off"
    {
        let subject = Subject {
            invocation: i.clone(),
            session: session.map(Vec::from),
            revision: id(&g.policy.revision)?,
        };
        subject
            .record(
                app,
                "provider",
                if g.exempt || g.policy.mode == "observe" {
                    "observed"
                } else {
                    "blocked"
                },
                None,
            )
            .await?;
    }
    Ok(())
}

pub async fn inspect(
    app: &Services,
    i: &Invocation,
    session: Option<&[u8]>,
    account: Option<i64>,
    material: Material<'_>,
) -> Result<()> {
    let Some(mut guard) = app
        .store
        .guard(i.group.get(), i.user.get(), session)
        .await?
    else {
        return Ok(());
    };
    let policy = &guard.policy;
    if policy.mode == "off" {
        return Ok(());
    }
    if guard.blocked {
        return Err(ErrorCode::Forbidden);
    }
    if guard.exempt || account.is_some_and(|a| policy.excluded.contains(&a.to_string())) {
        return Ok(());
    }
    let sample = rand::random::<u64>() % 10000;
    if sample >= policy.sample_bps as u64 {
        return Ok(());
    }
    let subject = Subject {
        invocation: i.clone(),
        session: session.map(Vec::from),
        revision: id(&policy.revision)?,
    };
    let observe = policy.mode == "observe";
    let permit = app.moderation.clone().try_acquire_owned();
    let Ok(permit) = permit else {
        subject.record(app, "overload", "error", None).await?;
        return if observe {
            Ok(())
        } else {
            Err(ErrorCode::Capacity)
        };
    };
    let (text, image) = material.extract(policy.recent_turns as usize);
    let keywords = words(app, i.group.get(), &mut guard.sealed)?;
    let service = app.clone();
    let task = async move {
        let _permit = permit;
        scan(&service, &subject, guard, text, image, keywords).await
    };
    if observe {
        app.tasks.spawn(async move {
            let _ = task.await;
        });
        Ok(())
    } else {
        task.await
    }
}

async fn scan(
    app: &Services,
    subject: &Subject,
    guard: Guard,
    content: String,
    image: Option<String>,
    keywords: Vec<String>,
) -> Result<()> {
    let p = guard.policy;
    let action = if p.mode == "observe" {
        "observed"
    } else {
        "blocked"
    };
    if !keywords.is_empty() {
        let normalized = content.to_lowercase();
        if keywords.iter().any(|k| normalized.contains(k)) {
            subject.record(app, "keyword", action, None).await?;
            return Err(ErrorCode::Forbidden);
        }
    }
    if image.is_some() && !p.scan_images {
        subject.record(app, "unavailable", "error", None).await?;
        return Err(ErrorCode::Unsatisfied);
    }
    let Some(name) = p.detector.as_deref() else {
        subject.record(app, "keyword", "pass", None).await?;
        return Ok(());
    };
    let mut hit = false;
    for (kind, text, input) in [
        ("text", content.as_str(), None),
        ("image", "", image.as_deref()),
    ] {
        if text.is_empty() && input.is_none() {
            continue;
        }
        let result = async {
            detector(app, name)?
                .detect(
                    p.model.as_deref().ok_or(ErrorCode::Unsatisfied)?,
                    text,
                    input,
                )
                .await
        }
        .await;
        let score = match result {
            Ok(score) => score,
            Err(error) => {
                subject.record(app, "unavailable", "error", None).await?;
                return Err(error);
            }
        };
        let triggered = score >= p.threshold;
        subject
            .record(
                app,
                kind,
                if triggered { action } else { "pass" },
                Some(score),
            )
            .await?;
        hit |= triggered;
    }
    if hit {
        Err(ErrorCode::Forbidden)
    } else {
        Ok(())
    }
}

pub fn queue() -> Arc<Semaphore> {
    Arc::new(Semaphore::new(16))
}
