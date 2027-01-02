use crate::{identity::registration::Email, sealing::Sealer};
use application::{
    notifications::{Verification, inbox::InboxMail},
    write::Failure,
};
use std::sync::Arc;

#[derive(Clone)]
pub struct Mailboxes {
    pub email: Option<Email>,
    pub presence: storage::PgPresence,
    pub waiting: Arc<storage::RedisWaitRoom>,
}

impl Mailboxes {
    pub async fn verify(
        self,
        (actor, raw, code, locale): (access::Actor, String, Option<String>, &'static str),
    ) -> Result<(), Failure> {
        let email = self.email.as_ref().ok_or(Failure::Denied)?;
        let (address, verification) = Verification::prepare(&email.policy, &raw, code)?;
        let flow = actor.id.to_string();
        match verification {
            Verification::Confirm(code) => {
                let hash = super::challenge_digest(&flow, &code);
                self.presence
                    .verify_mailbox(actor.id, &address, &hash)
                    .await?;
            }
            Verification::Request => {
                self.waiting
                    .throttle_subject(
                        "mailbox",
                        actor.id,
                        application::notifications::MAILBOX_REQUEST_LIMIT,
                    )
                    .await?;
                email
                    .challenges
                    .queue(
                        access::registration::Challenge::Notify {
                            user: actor.id,
                            generation: actor.password_generation,
                        },
                        &address,
                        &flow,
                        locale,
                    )
                    .await?;
            }
        }
        Ok(())
    }
}

const UNSUBSCRIBE: &[u8] = b"unsubscribe";

pub(super) fn unsubscribe_url(
    sealer: &Sealer,
    origin: &str,
    job: &InboxMail,
) -> Result<String, Failure> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let proof =
        serde_json::to_vec(&(job.destination, job.verified)).map_err(|_| Failure::Unavailable)?;
    let sealed = sealer.seal(UNSUBSCRIBE, proof)?;
    Ok(format!(
        "{origin}/api/v2/notifications/unsubscribe?proof={}",
        URL_SAFE_NO_PAD.encode(sealed)
    ))
}

pub async fn unsubscribe(
    (sealing, presence): (Option<Arc<Sealer>>, storage::PgPresence),
    mut proof: Vec<u8>,
) -> Result<(), Failure> {
    let sealer = sealing.ok_or(Failure::Unavailable)?;
    let data = sealer.open(UNSUBSCRIBE, &mut proof)?;
    let (id, at) = serde_json::from_slice(data).map_err(|_| Failure::Invalid)?;
    Ok(presence.unsubscribe(id, at).await?)
}
