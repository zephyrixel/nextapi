use super::{
    AdaptationError, AdaptationPlan, AttemptFacts, AttemptProfile, Protocol, Purpose,
    policy::{Device, Fingerprint, Identity},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

impl AttemptFacts {
    pub(super) fn id(&self, purpose: &[u8], source: &[u8]) -> String {
        let mut bytes = Sha256::new()
            .chain_update(self.scope)
            .chain_update(purpose)
            .chain_update(source)
            .finalize();
        // RFC 9562 application-defined UUID, with distinct domains per use.
        bytes[6] = (bytes[6] & 15) | 128;
        bytes[8] = (bytes[8] & 63) | 128;
        let id = hex::encode(&bytes[..16]);
        format!(
            "{}-{}-{}-{}-{}",
            &id[..8],
            &id[8..12],
            &id[12..16],
            &id[16..20],
            &id[20..]
        )
    }
}

impl AttemptProfile {
    pub(super) fn set(&mut self, name: &'static str, value: &str) -> Result<(), AdaptationError> {
        self.headers
            .insert(name, value.parse().map_err(|_| AdaptationError::Binding)?);
        Ok(())
    }

    pub(super) fn identify(
        &mut self,
        protocol: Protocol,
        device: &Device,
        plan: &AdaptationPlan,
        facts: &AttemptFacts,
    ) -> Result<(), AdaptationError> {
        let version = &device.version;
        let call = facts.call.get().to_be_bytes();
        let hint = plan.session.as_ref().map_or(&call[..], |v| v.as_slice());
        let install = facts.id(b"installation", &[]);
        let session = facts.id(b"session", hint);
        match device.identity {
            Identity::Codex => {
                self.set("user-agent", &format!("codex_cli_rs/{version}"))?;
                self.set("originator", "codex_cli_rs")?;
                self.set("version", version)?;
                let session = if matches!(device.mode, Fingerprint::Session | Fingerprint::Full) {
                    facts.id(b"session", &[])
                } else {
                    session
                };
                let thread = if device.mode == Fingerprint::Full {
                    session.clone()
                } else {
                    facts.id(b"thread", hint)
                };
                self.set("session_id", &session)?;
                self.set("thread_id", &thread)?;
                let mut metadata = json!({"session_id":session,"thread_id":thread});
                if device.mode != Fingerprint::Off {
                    self.set("x-codex-installation-id", &install)?;
                    metadata["installation_id"] = json!(install);
                }
                if matches!(device.mode, Fingerprint::Session | Fingerprint::Full) {
                    let turn = facts.id(b"turn", &call);
                    let fields = json!({"session_id":session,"thread_id":thread,"turn_id":turn,"window_id":thread});
                    self.set("x-codex-turn-metadata", &fields.to_string())?;
                    metadata["turn_id"] = json!(turn);
                    metadata["window_id"] = json!(thread);
                }
                if matches!(protocol, Protocol::Responses) && plan.purpose == Purpose::Generate {
                    self.edit(|body| {
                        body["client_metadata"] = metadata;
                        if let Some(key) = &plan.cache {
                            body["prompt_cache_key"] = match key {
                                super::CacheKey::Session => session,
                                super::CacheKey::Independent(digest) => facts.id(b"cache", digest),
                            }
                            .into();
                        }
                    })?;
                }
            }
            Identity::ClaudeCode => {
                self.set("user-agent", &format!("claude-cli/{version}"))?;
                self.set("x-app", "cli")?;
                self.set("x-stainless-lang", "js")?;
                self.set("x-stainless-os", std::env::consts::OS)?;
                self.set("x-stainless-arch", std::env::consts::ARCH)?;
                self.set("x-claude-code-session-id", &session)?;
                if plan.purpose == Purpose::Generate {
                    let user = json!({"device_id":install,"session_id":session});
                    self.edit(|body| body["metadata"] = json!({"user_id":user.to_string()}))?;
                }
            }
            Identity::GeminiCli => {
                self.set("user-agent", &format!("GeminiCLI/{version}"))?;
                self.set("x-goog-api-client", &format!("gemini-cli/{version}"))?;
                self.set("x-goog-request-id", &facts.id(b"request", &call))?;
            }
        }
        Ok(())
    }

    fn edit(&mut self, apply: impl FnOnce(&mut Value)) -> Result<(), AdaptationError> {
        let mut body: Value =
            serde_json::from_slice(&self.body).map_err(|_| AdaptationError::Binding)?;
        apply(&mut body);
        self.body = serde_json::to_vec(&body)
            .map_err(|_| AdaptationError::Binding)?
            .into();
        Ok(())
    }
}
