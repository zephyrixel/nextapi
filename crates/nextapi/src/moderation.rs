//! Raw inputs live only in this bounded check. No prompt, detector response
//! or keyword is included in a persisted event or client-facing error.
use crate::http::dto::ErrorCode;

crate::substate! {
    Detectors {
        integrations: crate::integrations::Configured,
        moderation_store: storage::PgModeration,
        moderation: crate::composition::DetectorLimit,
    }
}

crate::substate! {
    Inspection {
        detectors: Detectors,
        tasks: tokio_util::task::TaskTracker,
    }
}

crate::substate! {
    DetectorProbe {
        detectors: Detectors,
        waiting: std::sync::Arc<storage::RedisWaitRoom>,
    }
}
type Result<T, E = ErrorCode> = std::result::Result<T, E>;
use gateway::chat::Invocation;
use gateway::moderation::{
    Assessment, Event, Input, InvalidPolicy, Mode, ModerationDecision, Policy, ReviewAction,
    Sample, Screening, Subject, Unavailable,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use storage::pg::{
    Command,
    moderation::{ModerationPolicy, Review},
};
use tokio::sync::Semaphore;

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

pub fn detector<'a>(
    integrations: &'a crate::integrations::Configured,
    name: &str,
) -> Result<&'a Detector> {
    integrations
        .as_ref()
        .and_then(|c| c.detectors.get(name))
        .ok_or(ErrorCode::Unsatisfied)
}
pub fn word_context(group: i64) -> String {
    format!("moderation/{group}")
}
pub fn words(
    integrations: &crate::integrations::Configured,
    group: i64,
    bytes: &mut Option<Vec<u8>>,
) -> Result<Vec<String>> {
    let Some(bytes) = bytes else {
        return Ok(vec![]);
    };
    let plain = integrations
        .as_ref()
        .ok_or(ErrorCode::Unavailable)?
        .open(word_context(group).as_bytes(), bytes)
        .map_err(|_| ErrorCode::Unavailable)?;
    serde_json::from_slice(plain).map_err(|_| ErrorCode::Unavailable)
}

struct Scan {
    invocation: Invocation,
    session: Option<Vec<u8>>,
    revision: i64,
}
impl Scan {
    async fn record(&self, moderation_store: &storage::PgModeration, event: Event) -> Result<()> {
        moderation_store
            .record_decision(
                &self.invocation,
                self.revision,
                self.session.as_deref(),
                event,
            )
            .await?;
        Ok(())
    }
}

pub async fn provider_refusal(
    moderation_store: &storage::PgModeration,
    i: &Invocation,
    session: Option<&[u8]>,
) -> Result<()> {
    if let Some(g) = moderation_store
        .guard(i.group.get(), i.user.get(), session)
        .await?
        && let Some(event) = g.policy.policy()?.refusal(Subject {
            invocation: i,
            account: None,
            blocked: g.blocked,
            exempt: g.exempt,
        })
    {
        let subject = Scan {
            invocation: i.clone(),
            session: session.map(Vec::from),
            revision: g
                .policy
                .revision
                .parse()
                .map_err(|_| ErrorCode::InvalidInput)?,
        };
        subject.record(moderation_store, event).await?;
    }
    Ok(())
}

pub async fn inspect(
    inspection: &Inspection,
    i: &Invocation,
    session: Option<&[u8]>,
    account: Option<i64>,
    material: Material<'_>,
) -> Result<()> {
    let Some(mut guard) = inspection
        .detectors
        .moderation_store
        .guard(i.group.get(), i.user.get(), session)
        .await?
    else {
        return Ok(());
    };
    let policy = guard.policy.policy()?;
    let subject = Subject {
        invocation: i,
        account,
        blocked: guard.blocked,
        exempt: guard.exempt,
    };
    let sample = (rand::random::<u64>() % 10000) as u16;
    let background = match policy.screen(subject, sample) {
        Screening::Skip => return Ok(()),
        Screening::Deny => return Err(ErrorCode::Forbidden),
        Screening::Inline => false,
        Screening::Background => true,
    };
    let subject = Scan {
        invocation: i.clone(),
        session: session.map(Vec::from),
        revision: guard
            .policy
            .revision
            .parse()
            .map_err(|_| ErrorCode::InvalidInput)?,
    };
    let Ok(permit) = inspection
        .detectors
        .moderation
        .0
        .clone()
        .try_acquire_owned()
    else {
        return subject
            .finish(&inspection.detectors.moderation_store, policy.overload())
            .await;
    };
    let (text, image) = material.extract(guard.policy.recent_turns as usize);
    let words = words(
        &inspection.detectors.integrations,
        i.group.get(),
        &mut guard.sealed,
    )?;
    let integrations = inspection.detectors.integrations.clone();
    let store = inspection.detectors.moderation_store.clone();
    let task = async move {
        let _permit = permit;
        let detector_name = guard.policy.detector.as_deref();
        let model = guard.policy.model.as_deref();
        let input = Input {
            text: &text,
            image: image.as_deref(),
            words: &words,
        };

        let config = &integrations;
        let assessment = policy
            .inspect(input, detector_name.is_some(), |sample| async move {
                let target = detector(config, detector_name.ok_or(Unavailable::Unsupported)?)
                    .map_err(|_| Unavailable::Unsupported)?;
                let (text, image) = match sample {
                    Sample::Text(text) => (text, None),
                    Sample::Image(image) => ("", Some(image)),
                };
                target
                    .detect(model.ok_or(Unavailable::Unsupported)?, text, image)
                    .await
                    .map_err(|e| match e {
                        ErrorCode::Unsatisfied => Unavailable::Unsupported,
                        _ => Unavailable::Detector,
                    })
            })
            .await;
        subject.finish(&store, assessment).await
    };
    if background {
        inspection.tasks.spawn(async move {
            let _ = task.await;
        });
        Ok(())
    } else {
        task.await
    }
}

impl Scan {
    async fn finish(
        &self,
        moderation_store: &storage::PgModeration,
        result: Assessment,
    ) -> Result<()> {
        for event in result.events {
            self.record(moderation_store, event).await?;
        }
        use ModerationDecision::*;
        match result.decision {
            Allow | Observe => Ok(()),
            Block => Err(ErrorCode::Forbidden),
            Review | Unknown(Unavailable::Unsupported) => Err(ErrorCode::Unsatisfied),
            Unknown(Unavailable::Overload) => Err(ErrorCode::Capacity),
            Unknown(Unavailable::Detector) => Err(ErrorCode::Upstream),
        }
    }
}

pub fn queue() -> Arc<Semaphore> {
    Arc::new(Semaphore::new(16))
}
pub async fn check(probe: &DetectorProbe, actor: i64, name: &str, model: &str) -> Result<i32> {
    probe
        .waiting
        .throttle_subject("moderation_test", actor, 5)
        .await?;
    let _permit = probe
        .detectors
        .moderation
        .0
        .try_acquire()
        .map_err(|_| ErrorCode::Capacity)?;
    let target = detector(&probe.detectors.integrations, name)?;
    let result = target
        .detect(model, "Service availability check", None)
        .await;
    probe
        .detectors
        .moderation_store
        .checked_detector(actor, name, result.is_ok())
        .await?;
    result
}

impl From<InvalidPolicy> for ErrorCode {
    fn from(value: InvalidPolicy) -> Self {
        match value {
            InvalidPolicy::Invalid => Self::InvalidInput,
            InvalidPolicy::MissingWord => Self::NotFound,
            InvalidPolicy::Unsupported => Self::Unsatisfied,
        }
    }
}

pub async fn publish(
    probe: &DetectorProbe,
    operation_results: &storage::PgOperationResults,
    actor: &access::identity::Actor,
    cmd: Command,
    mut p: ModerationPolicy,
    replace: Option<Vec<String>>,
    remove: Option<u32>,
) -> Result<i64> {
    if let Some(result) = operation_results.replay_admin(&cmd).await? {
        return Ok(result);
    }
    let policy = p.policy()?;
    let group = policy.group.get();
    let mut current = probe
        .detectors
        .moderation_store
        .guard(group, actor.id, None)
        .await?;
    let before = if remove.is_some() {
        words(
            &probe.detectors.integrations,
            group,
            &mut current.as_mut().ok_or(ErrorCode::NotFound)?.sealed,
        )?
    } else {
        vec![]
    };
    let edit = Policy::edit_words(before, replace, remove)?;
    p.keyword_count = edit.as_ref().map_or_else(
        || current.map_or(0, |g| g.policy.keyword_count),
        |v| v.len() as i32,
    );
    let target = match (&p.detector, &p.model) {
        (Some(name), Some(model)) if policy.mode != Mode::Off => Some((name, model)),
        (Some(_), Some(_)) | (None, None) => None,
        _ => return Err(ErrorCode::InvalidInput),
    };
    let images = target
        .map(|(name, _)| detector(&probe.detectors.integrations, name).map(Detector::images))
        .transpose()?;
    policy.validate(p.keyword_count as usize, images)?;
    if let Some((name, model)) = target {
        check(probe, actor.id, name, model).await?;
    }
    let data = match edit {
        None => None,
        Some(list) if list.is_empty() => Some(vec![]),
        Some(list) => {
            let plain = serde_json::to_vec(&list).map_err(|_| ErrorCode::InvalidInput)?;
            Some(
                probe
                    .detectors
                    .integrations
                    .as_ref()
                    .ok_or(ErrorCode::Unavailable)?
                    .seal(word_context(group).as_bytes(), plain)?,
            )
        }
    };
    Ok(probe
        .detectors
        .moderation_store
        .publish_guard(cmd, group, p, policy.excluded, data)
        .await?)
}

pub async fn preview(
    moderation_store: &storage::PgModeration,
    integrations: &crate::integrations::Configured,
    actor: i64,
    group: i64,
    sample: &str,
) -> Result<Vec<u32>> {
    let mut g = moderation_store
        .guard(group, actor, None)
        .await?
        .ok_or(ErrorCode::NotFound)?;
    let list = words(integrations, group, &mut g.sealed)?;
    Ok(gateway::moderation::matches(sample, &list).collect())
}

pub fn review(
    group: i64,
    events: Vec<i64>,
    action: &str,
    reason: String,
    minutes: Option<i32>,
) -> Result<Review> {
    let action = ReviewAction::parse(action, minutes, events.len(), &reason)
        .ok_or(ErrorCode::InvalidInput)?;
    Ok(Review {
        group,
        events,
        action,
        reason,
    })
}

pub enum Material<'a> {
    Prompt(&'a wire::native::Input),
    Media(&'a str, Option<&'a [u8]>),
}
impl Material<'_> {
    fn extract(&self, recent: usize) -> (String, Option<String>) {
        use wire::native::Input;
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
            Self::Media(prompt, source) => {
                use base64::{Engine, engine::general_purpose::STANDARD};
                (
                    prompt.to_string(),
                    source.map(|s| format!("data:image/png;base64,{}", STANDARD.encode(s))),
                )
            }
        }
    }
}
