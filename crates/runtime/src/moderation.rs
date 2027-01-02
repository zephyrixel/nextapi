//! Raw inputs live only in this bounded check. No prompt, detector response
//! or keyword is included in a persisted event or client-facing error.
use crate::{Error, sealing::Sealer};
use application::write::AuthenticatedWrite;

pub struct Settings {
    pub detectors: BTreeMap<String, Detector>,
    pub sealing: Arc<Sealer>,
}

#[derive(Clone)]
pub struct Detectors {
    settings: Option<Arc<Settings>>,
    moderation_store: storage::PgModeration,
    moderation: Arc<Semaphore>,
}

#[derive(Clone)]
pub struct Inspection {
    pub detectors: Detectors,
    pub tasks: tokio_util::task::TaskTracker,
}

#[derive(Clone)]
pub struct DetectorProbe {
    pub results: storage::PgOperationResults,
    pub detectors: Detectors,
    pub waiting: Arc<storage::RedisWaitRoom>,
}

type Result<T, E = Error> = std::result::Result<T, E>;
use gateway::chat::Invocation;
use gateway::moderation::{Assessment, Event, Input, Sample, Screening, Subject, Unavailable};
use std::{collections::BTreeMap, sync::Arc};
use tokio::sync::Semaphore;

use providers::moderation::DetectionError;
use providers::moderation::Detector;

fn detection(error: DetectionError) -> Error {
    match error {
        DetectionError::Unsupported => Error::Denied,
        DetectionError::Upstream => Error::Upstream,
    }
}
fn detector<'a>(settings: Option<&'a Settings>, name: &str) -> Result<&'a Detector> {
    settings
        .and_then(|c| c.detectors.get(name))
        .ok_or(Error::Denied)
}
fn word_context(group: i64) -> String {
    format!("moderation/{group}")
}
fn words(
    settings: Option<&Settings>,
    group: i64,
    bytes: &mut Option<Vec<u8>>,
) -> Result<Vec<String>> {
    let Some(bytes) = bytes else {
        return Ok(vec![]);
    };
    let plain = settings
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

pub(crate) async fn provider_refusal(
    detectors: &Detectors,
    i: &Invocation,
    session: Option<&[u8]>,
) -> Result<()> {
    let moderation_store = &detectors.moderation_store;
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

pub(crate) async fn inspect(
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
        inspection.detectors.settings.as_deref(),
        i.group.get(),
        &mut guard.sealed,
    )?;
    let settings = inspection.detectors.settings.clone();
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

        let config = settings.as_deref();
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
        result.decision.admit().map_err(Into::into)
    }
}

impl Detectors {
    pub fn new(settings: Option<Arc<Settings>>, moderation_store: storage::PgModeration) -> Self {
        Self {
            settings,
            moderation_store,
            moderation: Arc::new(Semaphore::new(16)),
        }
    }
}
pub(crate) enum Material<'a> {
    Prompt(&'a wire::native::Input),
    Media(&'a str, Option<&'a [u8]>),
}
impl Material<'_> {
    fn extract(&self, recent: usize) -> (String, Option<String>) {
        match self {
            Self::Prompt(input) => (input.moderation_text(recent), None),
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
    async fn status(&self, actor: i64, group: i64) -> Result<application::moderation::Status> {
        let policy = self
            .moderation_store
            .guard(group, actor, None)
            .await
            .map_err(Error::from)?
            .map(|guard| (guard.revision, guard.config));
        let scanners = self
            .settings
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

    async fn preview(&self, actor: i64, group: i64, sample: &str) -> Result<Vec<u32>> {
        let mut g = self
            .moderation_store
            .guard(group, actor, None)
            .await?
            .ok_or(Error::Missing)?;
        let list = words(self.settings.as_deref(), group, &mut g.sealed)?;
        Ok(gateway::moderation::matches(sample, &list).collect())
    }
}

impl application::moderation::Detector for DetectorProbe {
    async fn check(&self, actor: i64, name: &str, model: &str) -> Result<i32> {
        self.waiting
            .throttle_subject("moderation_test", actor, gateway::moderation::PROBE_LIMIT)
            .await?;
        let _permit = self
            .detectors
            .moderation
            .try_acquire()
            .map_err(|_| Error::Capacity)?;
        let target = detector(self.detectors.settings.as_deref(), name)?;
        let result = target
            .detect(model, "Service availability check", None)
            .await;
        self.detectors
            .moderation_store
            .checked_detector(actor, name, result.is_ok())
            .await?;
        result.map_err(detection)
    }

    async fn publish(
        &self,
        cmd: AuthenticatedWrite,
        input: Result<application::moderation::Publication>,
    ) -> Result<i64> {
        if let Some(id) = self.results.replay_moderation(&cmd).await? {
            return Ok(id);
        }
        let application::moderation::Publication {
            expected,
            config: mut p,
            replace,
            remove,
        } = input?;
        let actor = cmd.actor;
        let group = p.policy.group.get();
        let mut current = self
            .detectors
            .moderation_store
            .guard(group, actor, None)
            .await?;
        let before = if remove.is_some() {
            words(
                self.detectors.settings.as_deref(),
                group,
                &mut current.as_mut().ok_or(Error::Missing)?.sealed,
            )?
        } else {
            vec![]
        };
        let edit = p.update_words(
            current.map_or(0, |g| g.config.keyword_count),
            before,
            replace,
            remove,
        )?;
        let target = p.probe_target()?;
        let images = target
            .map(|(name, _)| {
                detector(self.detectors.settings.as_deref(), name).map(Detector::images)
            })
            .transpose()?;
        p.validate_detector(images)?;
        if let Some((name, model)) = target {
            self.check(actor, name, model).await?;
        }
        let data = match edit {
            None => None,
            Some(list) if list.is_empty() => Some(vec![]),
            Some(list) => {
                let plain = serde_json::to_vec(&list).map_err(|_| Error::Invalid)?;
                Some(
                    self.detectors
                        .settings
                        .as_ref()
                        .ok_or(Error::Unavailable)?
                        .sealing
                        .seal(word_context(group).as_bytes(), plain)?,
                )
            }
        };
        Ok(self
            .detectors
            .moderation_store
            .publish_guard(cmd, expected, p, data)
            .await?)
    }
}
