//! A frozen protocol decision and a disposable, account-bound attempt.
//! Neither phase has access to an HTTP client, credentials or a destination.
mod identity;
mod policy;
mod signing;

pub use inference::intent::Intent;
pub use policy::{Clients, Limits, Settings};
pub(crate) use policy::{EffectivePolicy, Restriction, compile};

use crate::connector::Protocol;
use bytes::Bytes;
use core_types::CallId;
pub(crate) use inference::intent::MESSAGES_VERSION;
use inference::intent::Version;
use reqwest::header::HeaderMap;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use wire::{adaptation::ToolNames, chat::Format, native::Input};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdaptationError {
    Invalid,
    Capability,
    ToolCollision,
    Binding,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Generate,
    Count,
}

pub(crate) struct RequestFacts<'a> {
    pub input: &'a Input,
    pub intent: &'a Intent,
    pub purpose: Purpose,
}

pub struct AttemptFacts {
    pub call: CallId,
    /// Keyed digest of the checked grant, group, route and account generation.
    pub scope: [u8; 32],
}

enum CacheKey {
    Session,
    Independent([u8; 32]),
}

pub(crate) struct AdaptationPlan {
    policy: Arc<EffectivePolicy>,
    pub purpose: Purpose,
    pub stream: bool,
    names: ToolNames,
    session: Option<[u8; 32]>,
    cache: Option<CacheKey>,
    pub active: bool,
}

pub(crate) struct AttemptProfile {
    pub headers: HeaderMap,
    pub body: Bytes,
    pub names: ToolNames,
}

pub(crate) trait ClientAdaptation {
    fn plan(
        self,
        request: RequestFacts<'_>,
        policy: &Arc<EffectivePolicy>,
    ) -> Result<AdaptationPlan, AdaptationError>;
    fn bind(
        self,
        plan: &AdaptationPlan,
        facts: &AttemptFacts,
        body: &Bytes,
    ) -> Result<AttemptProfile, AdaptationError>;
}

impl ClientAdaptation for Protocol {
    fn plan(
        self,
        request: RequestFacts<'_>,
        policy: &Arc<EffectivePolicy>,
    ) -> Result<AdaptationPlan, AdaptationError> {
        use AdaptationError::Capability;
        let RequestFacts {
            input,
            intent,
            purpose,
        } = request;
        let active = matches!(
            self,
            Self::Chat | Self::Responses | Self::Messages | Self::GeminiChat | Self::Generate
        ) && policy.version.is_some();
        if intent.version.is_some_and(|v| {
            Some(v) != policy.version
                && !(v == Version::Messages
                    && matches!(self, Self::Messages)
                    && !intent.requires_beta())
        }) || intent.requires_beta() && (!active || !intent.betas.is_subset(&policy.betas))
            || purpose == Purpose::Count
                && (intent.socket
                    || input.stream()
                    || !matches!(self, Self::Messages | Self::Responses | Self::Generate))
        {
            return Err(Capability);
        }
        let mut session = intent.session;
        let mut cache = None;
        if let Input::Conversation(chat, format) = input {
            let native = &chat.native;
            if native.previous.is_some() == native.prefix.is_empty()
                || (native.thinking.is_some()
                    || native.cache.is_some()
                    || !native.tool_cache.is_empty())
                    && !matches!(self, Self::Messages)
                || (native.reasoning.is_some() || native.compact)
                    && !matches!(self, Self::Responses)
                || *format == Format::Responses
                    && matches!(self, Self::GeminiChat)
                    && (native.previous.is_some() || native.retain)
            {
                return Err(Capability);
            }
            if native.session.is_some() || native.cache_key.is_some() {
                if !matches!(self, Self::Responses | Self::Messages) || policy.device.is_none() {
                    return Err(Capability);
                }
                if let Some(id) = &native.session {
                    let digest = Sha256::digest(id.as_bytes()).into();
                    if session.replace(digest).is_some_and(|old| old != digest) {
                        return Err(AdaptationError::Invalid);
                    }
                }
                cache = native.cache_key.as_ref().map(|key| {
                    if native.session.as_ref() == Some(key) {
                        CacheKey::Session
                    } else {
                        CacheKey::Independent(Sha256::digest(key.as_bytes()).into())
                    }
                });
            }
        }
        let names = if policy.reversible {
            ToolNames::restricted(input.tools()).map_err(|_| AdaptationError::ToolCollision)?
        } else {
            ToolNames::default()
        };
        tracing::debug!(
            stage = "plan",
            operation = input.operation(),
            revision = policy.revision,
            socket = intent.socket,
            active
        );
        Ok(AdaptationPlan {
            policy: policy.clone(),
            purpose,
            stream: input.stream(),
            names,
            session,
            cache,
            active,
        })
    }

    fn bind(
        self,
        plan: &AdaptationPlan,
        facts: &AttemptFacts,
        body: &Bytes,
    ) -> Result<AttemptProfile, AdaptationError> {
        let mut profile = AttemptProfile {
            headers: HeaderMap::new(),
            body: body.clone(),
            names: plan.names.clone(),
        };
        if plan.active {
            let policy = &plan.policy;
            if !policy.betas.is_empty() {
                let name = if matches!(self, Self::Messages) {
                    "anthropic-beta"
                } else {
                    "openai-beta"
                };
                let list = policy.betas.iter().cloned().collect::<Vec<_>>().join(",");
                profile.set(name, &list)?;
            }
            if let Some(device) = &policy.device {
                profile.identify(self, device, plan, facts)?;
            }
            tracing::debug!(
                stage = "bind",
                revision = policy.revision,
                identity = policy.device.is_some()
            );
        }
        Ok(profile)
    }
}

impl AdaptationPlan {
    pub fn encode(&self, protocol: Protocol, body: Vec<u8>) -> Result<Bytes, AdaptationError> {
        if !self.active || !self.policy.normalize_dates && !self.policy.reversible {
            return Ok(body.into());
        }
        let mut value = serde_json::from_slice(&body).map_err(|_| AdaptationError::Invalid)?;
        if self.policy.normalize_dates {
            wire::adaptation::normalize_dates(&mut value);
        }
        let format = match protocol {
            Protocol::Messages => Format::Messages,
            Protocol::Responses => Format::Responses,
            _ => Format::Chat,
        };
        self.names
            .apply(format, &mut value)
            .map_err(|_| AdaptationError::ToolCollision)?;
        serde_json::to_vec(&value)
            .map(Into::into)
            .map_err(|_| AdaptationError::Invalid)
    }
}

#[cfg(test)]
mod tests;
