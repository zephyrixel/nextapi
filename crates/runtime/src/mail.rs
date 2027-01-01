use access::registration::domain_ok;
use application::notifications::ProbeFailure;
use serde::Deserialize;
use std::time::Duration;

/// An administrator may probe only the operator-configured submission host
/// and mailbox. No user-supplied destination, relay address or message body.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Submission {
    host: String,
    port: Option<std::num::NonZeroU16>,
    ca_certificate: Option<String>,
    username: String,
    password: String,
    from: String,
    recipient: String,
}

impl Submission {
    pub async fn probe(&self, deliver: bool) -> Result<(), ProbeFailure> {
        use lettre::{
            AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
            transport::smtp::authentication::Credentials,
        };
        if !domain_ok(&self.host) || self.username.is_empty() || self.password.is_empty() {
            return Err(ProbeFailure::InvalidConfiguration);
        }
        let message = Message::builder()
            .from(
                self.from
                    .parse()
                    .map_err(|_| ProbeFailure::InvalidConfiguration)?,
            )
            .to(self
                .recipient
                .parse()
                .map_err(|_| ProbeFailure::InvalidConfiguration)?)
            .subject("NextAPI mail delivery check")
            .body("Mail submission succeeded.".to_owned())
            .map_err(|_| ProbeFailure::InvalidConfiguration)?;
        use lettre::transport::smtp::client::{Certificate, Tls, TlsParameters};
        let mut tls = TlsParameters::builder(self.host.clone());
        if let Some(pem) = &self.ca_certificate {
            let ca = Certificate::from_pem(pem.as_bytes())
                .map_err(|_| ProbeFailure::InvalidConfiguration)?;
            tls = tls.add_root_certificate(ca);
        }
        let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&self.host)
            .port(self.port.map_or(465, u16::from))
            .tls(Tls::Wrapper(
                tls.build()
                    .map_err(|_| ProbeFailure::InvalidConfiguration)?,
            ))
            .timeout(Some(Duration::from_secs(8)))
            .credentials(Credentials::new(
                self.username.clone(),
                self.password.clone(),
            ))
            .build();
        if deliver {
            transport
                .send(message)
                .await
                .map_err(|_| ProbeFailure::Upstream)?;
        } else if !transport
            .test_connection()
            .await
            .map_err(|_| ProbeFailure::Upstream)?
        {
            return Err(ProbeFailure::Upstream);
        }
        Ok(())
    }
}

pub async fn probe(
    submission: Option<&Submission>,
    waiting: &storage::RedisWaitRoom,
    actor: i64,
    deliver: bool,
) -> Result<(), ProbeFailure> {
    waiting
        .throttle_subject("smtp_probe", actor, 3)
        .await
        .map_err(|error| ProbeFailure::Operation(error.into()))?;
    submission
        .ok_or(ProbeFailure::MissingSubmission)?
        .probe(deliver)
        .await
}

#[derive(Clone)]
pub struct Challenges {
    pub accounts: storage::PgAccounts,
    pub mail_templates: storage::PgMailTemplates,
    pub sealing: std::sync::Arc<crate::sealing::Sealer>,
    pub sender: String,
    pub origin: String,
}

use application::write::Failure;
use rand::{Rng, rngs::OsRng};
use sha2::{Digest, Sha256};
use storage::pg::accounts::Challenge;

impl Challenges {
    pub async fn queue(
        &self,
        purpose: &'static str,
        address: &str,
        generation: Option<i64>,
        flow: &str,
        locale: &str,
    ) -> std::result::Result<(), Failure> {
        let code = hex::encode(OsRng.r#gen::<[u8; 32]>());
        let template = application::notifications::template(
            &self.mail_templates,
            if matches!(purpose, "bind" | "notify") {
                "register"
            } else {
                purpose
            },
            locale,
        )
        .await?;
        let message = template.render(&self.origin, &code)?;
        let digest = Sha256::digest(format!("{flow}/{code}"));
        let body = serde_json::json!({
            "from":self.sender,"to":[address],"subject":template.title,
            "text":message
        });
        let sealed = self
            .sealing
            .seal(
                &digest,
                serde_json::to_vec(&body).map_err(|_| Failure::Unavailable)?,
            )
            .map_err(|error| match error {
                crate::sealing::Error::Invalid => Failure::Invalid,
                crate::sealing::Error::Unavailable => Failure::Unavailable,
            })?;
        self.accounts
            .challenge(Challenge {
                user: if matches!(purpose, "bind" | "notify") {
                    Some(
                        flow.parse()
                            .ok()
                            .filter(|id| *id > 0)
                            .ok_or(Failure::Invalid)?,
                    )
                } else {
                    None
                },
                purpose,
                address,
                generation,
                digest: &digest,
                sealed: &sealed,
            })
            .await?;
        Ok(())
    }
}

pub mod challenge;
