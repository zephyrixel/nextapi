use access::registration::domain_ok;
use application::{registration::email::Challenge, write::Failure};
use rand::{Rng, rngs::OsRng};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Duration};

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
    async fn probe(&self, deliver: bool) -> Result<(), Failure> {
        use lettre::{
            AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
            transport::smtp::authentication::Credentials,
        };
        if !domain_ok(&self.host) || self.username.is_empty() || self.password.is_empty() {
            return Err(Failure::Invalid);
        }
        let message = Message::builder()
            .from(self.from.parse().map_err(|_| Failure::Invalid)?)
            .to(self.recipient.parse().map_err(|_| Failure::Invalid)?)
            .subject("NextAPI mail delivery check")
            .body("Mail submission succeeded.".to_owned())
            .map_err(|_| Failure::Invalid)?;
        use lettre::transport::smtp::client::{Certificate, Tls, TlsParameters};
        let mut tls = TlsParameters::builder(self.host.clone());
        if let Some(pem) = &self.ca_certificate {
            let ca = Certificate::from_pem(pem.as_bytes()).map_err(|_| Failure::Invalid)?;
            tls = tls.add_root_certificate(ca);
        }
        let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&self.host)
            .port(self.port.map_or(465, u16::from))
            .tls(Tls::Wrapper(tls.build().map_err(|_| Failure::Invalid)?))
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
                .map_err(|_| Failure::Upstream)?;
        } else if !transport
            .test_connection()
            .await
            .map_err(|_| Failure::Upstream)?
        {
            return Err(Failure::Upstream);
        }
        Ok(())
    }
}

pub async fn probe(
    (submission, waiting): (Option<Arc<Submission>>, Arc<storage::RedisWaitRoom>),
    (actor, deliver): (i64, bool),
) -> Result<(), Failure> {
    waiting
        .throttle_subject(
            "smtp_probe",
            actor,
            application::notifications::SMTP_PROBE_LIMIT,
        )
        .await?;
    submission.ok_or(Failure::Denied)?.probe(deliver).await
}

#[derive(Clone)]
pub struct Challenges {
    pub accounts: storage::PgAccounts,
    pub mail_templates: storage::PgMailTemplates,
    pub sealing: std::sync::Arc<crate::sealing::Sealer>,
    pub sender: String,
    pub origin: String,
}

/// Match the persisted flow/code encoding, including the leading slash for
/// registration and recovery without a flow.
pub(crate) fn challenge_digest(flow: &str, code: &str) -> [u8; 32] {
    Sha256::new()
        .chain_update(flow)
        .chain_update(b"/")
        .chain_update(code)
        .finalize()
        .into()
}

impl Challenges {
    pub async fn queue(
        &self,
        kind: access::registration::Challenge,
        address: &str,
        flow: &str,
        locale: &str,
    ) -> std::result::Result<(), Failure> {
        let code = hex::encode(OsRng.r#gen::<[u8; 32]>());
        let template = application::notifications::template(
            &self.mail_templates,
            application::notifications::challenge_template(kind),
            locale,
        )
        .await?;
        let message = template.render(&self.origin, &code)?;
        let digest = challenge_digest(flow, &code);
        let body = serde_json::json!({
            "from":self.sender,"to":[address],"subject":template.title,
            "text":message
        });
        let sealed = self.sealing.seal(
            &digest,
            serde_json::to_vec(&body).map_err(|_| Failure::Unavailable)?,
        )?;
        self.accounts
            .challenge(Challenge {
                kind,
                address,
                digest: &digest,
                sealed: &sealed,
            })
            .await?;
        Ok(())
    }
}

pub mod challenge;
pub mod mailboxes;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_context_preserves_the_persisted_separator() {
        for (flow, message) in [("", "/synthetic"), ("fixture", "fixture/synthetic")] {
            let expected: [u8; 32] = Sha256::digest(message).into();
            assert_eq!(challenge_digest(flow, "synthetic"), expected);
        }
    }
}
