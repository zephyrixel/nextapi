//! Raw inputs live only in this bounded check. No prompt, detector response
//! or keyword is included in a persisted event or client-facing error.
use crate::{Error, sealing::Sealer};
use application::write::AuthenticatedWrite;

pub struct Settings {
    pub detectors: BTreeMap<String, Detector>,
    pub sealing: Arc<Sealer>,
}

pub type Configured = Option<Arc<Settings>>;

#[derive(Clone)]
pub struct Detectors {
    pub integrations: Configured,
    pub moderation_store: storage::PgModeration,
    pub moderation: Arc<Semaphore>,
}

#[derive(Clone)]
pub struct Inspection {
    pub detectors: Detectors,
    pub tasks: tokio_util::task::TaskTracker,
}

#[derive(Clone)]
pub struct DetectorProbe {
    pub detectors: Detectors,
    pub waiting: Arc<storage::RedisWaitRoom>,
}

type Result<T, E = Error> = std::result::Result<T, E>;
use gateway::chat::Invocation;
use gateway::moderation::{
    Assessment, Configuration, Event, Input, InvalidPolicy, ModerationDecision, Policy,
    Sample, Screening, Subject, Unavailable,
};
use std::{collections::BTreeMap, sync::Arc};
use tokio::sync::Semaphore;

use providers::moderation::DetectionError;
pub use providers::moderation::{Detector, DetectorConfig};

impl From<DetectionError> for Error {
    fn from(error: DetectionError) -> Self {
        match error {
            DetectionError::Unsupported => Self::Unsatisfied,
            DetectionError::Upstream => Self::Upstream,
        }
    }
}

pub fn detector<'a>(integrations: &'a Configured, name: &str) -> Result<&'a Detector> {
    integrations
        .as_ref()
        .and_then(|c| c.detectors.get(name))
        .ok_or(Error::Unsatisfied)
}
pub fn word_context(group: i64) -> String {
    format!("moderation/{group}")
}
pub fn words(
    integrations: &Configured,
    group: i64,
    bytes: &mut Option<Vec<u8>>,
) -> Result<Vec<String>> {
    let Some(bytes) = bytes else {
        return Ok(vec![]);
    };
    let plain = integrations
        .as_ref()
        .ok_or(Error::Unavailable)?
        .sealing
        .open(word_context(group).as_bytes(), bytes)
        .map_err(|_| Error::Unavailable)?;
    serde_json::from_slice(plain).map_err(|_| Error::Unavailable)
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
        && let Some(event) = g.config.policy.refusal(Subject {
            invocation: i,
            account: None,
            blocked: g.blocked,
            exempt: g.exempt,
        })
    {
        let subject = Scan {
            invocation: i.clone(),
            session: session.map(Vec::from),
            revision: g.revision,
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
    let policy = guard.config.policy;
    let subject = Subject {
        invocation: i,
        account,
        blocked: guard.blocked,
        exempt: guard.exempt,
    };
    let sample = (rand::random::<u64>() % 10000) as u16;
    let background = match policy.screen(subject, sample) {
        Screening::Skip => return Ok(()),
        Screening::Deny => return Err(Error::Forbidden),
        Screening::Inline => false,
        Screening::Background => true,
    };
    let subject = Scan {
        invocation: i.clone(),
        session: session.map(Vec::from),
        revision: guard.revision,
    };
    let Ok(permit) = inspection.detectors.moderation.clone().try_acquire_owned() else {
        return subject
            .finish(&inspection.detectors.moderation_store, policy.overload())
            .await;
    };
    let (text, image) = material.extract(guard.config.recent_turns as usize);
    let words = words(
        &inspection.detectors.integrations,
        i.group.get(),
        &mut guard.sealed,
    )?;
    let integrations = inspection.detectors.integrations.clone();
    let store = inspection.detectors.moderation_store.clone();
    let task = async move {
        let _permit = permit;
        let detector_name = guard.config.detector.as_deref();
        let model = guard.config.model.as_deref();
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
                        DetectionError::Unsupported => Unavailable::Unsupported,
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
            Block => Err(Error::Forbidden),
            Review | Unknown(Unavailable::Unsupported) => Err(Error::Unsatisfied),
            Unknown(Unavailable::Overload) => Err(Error::Capacity),
            Unknown(Unavailable::Detector) => Err(Error::Upstream),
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
        .try_acquire()
        .map_err(|_| Error::Capacity)?;
    let target = detector(&probe.detectors.integrations, name)?;
    let result = target
        .detect(model, "Service availability check", None)
        .await;
    probe
        .detectors
        .moderation_store
        .checked_detector(actor, name, result.is_ok())
        .await?;
    Ok(result?)
}

impl From<InvalidPolicy> for Error {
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
    actor: i64,
    cmd: AuthenticatedWrite,
    expected: Option<i64>,
    mut p: Configuration,
    replace: Option<Vec<String>>,
    remove: Option<u32>,
) -> Result<i64> {
    let group = p.policy.group.get();
    let mut current = probe
        .detectors
        .moderation_store
        .guard(group, actor, None)
        .await?;
    let before = if remove.is_some() {
        words(
            &probe.detectors.integrations,
            group,
            &mut current.as_mut().ok_or(Error::NotFound)?.sealed,
        )?
    } else {
        vec![]
    };
    let edit = Policy::edit_words(before, replace, remove)?;
    p.keyword_count = edit.as_ref().map_or_else(
        || current.map_or(0, |g| g.config.keyword_count),
        |v| v.len() as i32,
    );
    let target = p.probe_target()?;
    let images = target
        .map(|(name, _)| detector(&probe.detectors.integrations, name).map(Detector::images))
        .transpose()?;
    p.policy.validate(p.keyword_count as usize, images)?;
    if let Some((name, model)) = target {
        check(probe, actor, name, model).await?;
    }
    let data = match edit {
        None => None,
        Some(list) if list.is_empty() => Some(vec![]),
        Some(list) => {
            let plain = serde_json::to_vec(&list).map_err(|_| Error::InvalidInput)?;
            Some(
                probe
                    .detectors
                    .integrations
                    .as_ref()
                    .ok_or(Error::Unavailable)?
                    .sealing
                    .seal(word_context(group).as_bytes(), plain)?,
            )
        }
    };
    Ok(probe
        .detectors
        .moderation_store
        .publish_guard(cmd, expected, p, data)
        .await?)
}

pub async fn preview(
    moderation_store: &storage::PgModeration,
    integrations: &Configured,
    actor: i64,
    group: i64,
    sample: &str,
) -> Result<Vec<u32>> {
    let mut g = moderation_store
        .guard(group, actor, None)
        .await?
        .ok_or(Error::NotFound)?;
    let list = words(integrations, group, &mut g.sealed)?;
    Ok(gateway::moderation::matches(sample, &list).collect())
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

impl application::moderation::Inspection for Detectors {
    async fn status(&self, actor: i64, group: i64) -> Result<application::moderation::Status, gateway::invoke::delivery::FailureCode> {
        let policy = self.moderation_store.guard(group, actor, None).await
            .map_err(Error::from)?
            .map(|guard| (guard.revision, guard.config));
        let scanners = self.integrations
            .iter()
            .flat_map(|config| config.detectors.iter())
            .map(|(name, detector)| application::moderation::Scanner {
                name: name.clone(),
                engine: detector.engine().into(),
                models: detector.models().to_vec(),
                images: detector.images(),
            })
            .collect();
        Ok(application::moderation::Status {
            policy,
            scanners,
            available: self.moderation.available_permits(),
        })
    }

    async fn preview(&self, actor: i64, group: i64, sample: &str) -> Result<Vec<u32>, gateway::invoke::delivery::FailureCode> {
        Ok(preview(&self.moderation_store, &self.integrations, actor, group, sample).await?)
    }
}

impl application::moderation::Detector for DetectorProbe {
    async fn check(&self, actor: i64, name: &str, model: &str) -> Result<i32, gateway::invoke::delivery::FailureCode> {
        Ok(check(self, actor, name, model).await?)
    }

    async fn publish(
        &self,
        actor: i64,
        write: AuthenticatedWrite,
        expected: Option<i64>,
        config: Configuration,
        replace: Option<Vec<String>>,
        remove: Option<u32>,
    ) -> Result<i64, gateway::invoke::delivery::FailureCode> {
        Ok(publish(self, actor, write, expected, config, replace, remove).await?)
    }
}
