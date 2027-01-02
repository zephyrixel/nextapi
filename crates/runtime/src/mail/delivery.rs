//! HTTP transport for transactional mail. SMTP probes never enter these queues.
use crate::sealing::Sealer;
use application::{
    notifications::{ChallengeMail, inbox::InboxMail},
    write::Failure,
};
use futures_util::future::join_all;
use std::{sync::Arc, time::Duration};
use storage::{PgAccounts, PgOperations, PgPresence, StorageError};
use tokio::time::{MissedTickBehavior, interval};
use tokio_util::sync::CancellationToken;

pub struct Transactional {
    client: reqwest::Client,
    endpoint: String,
    api_key: String,
    sender: String,
}

/// Use the same wire format for stored challenges and just-in-time messages.
pub(super) fn envelope(
    from: &str,
    to: &str,
    subject: &str,
    text: &str,
) -> Result<Vec<u8>, Failure> {
    serde_json::to_vec(&serde_json::json!({
        "from": from, "to": [to], "subject": subject, "text": text,
    }))
    .map_err(|_| Failure::Unavailable)
}

impl Transactional {
    pub fn new(
        client: reqwest::Client,
        endpoint: String,
        api_key: String,
        sender: String,
        local: bool,
    ) -> Result<Self, &'static str> {
        if outbound::endpoint(&endpoint, local).is_none_or(|u| u.query().is_some())
            || sender.trim().is_empty()
            || sender.chars().any(char::is_control)
            || api_key.trim().is_empty()
        {
            return Err("invalid mail configuration");
        }
        Ok(Self {
            client,
            endpoint,
            api_key,
            sender,
        })
    }

    /// Enqueueing needs the sender identity, never the HTTP client.
    pub fn challenges(
        &self,
        accounts: PgAccounts,
        mail_templates: storage::PgMailTemplates,
        sealing: Arc<Sealer>,
        origin: String,
    ) -> super::Challenges {
        super::Challenges {
            accounts,
            mail_templates,
            sealing,
            sender: self.sender.clone(),
            origin,
        }
    }

    async fn send(&self, key: String, payload: Vec<u8>) -> bool {
        self.client
            .post(&self.endpoint)
            .bearer_auth(&self.api_key)
            .header("Idempotency-Key", key)
            .header("Content-Type", "application/json")
            .body(payload)
            .send()
            .await
            .is_ok_and(|reply| reply.status().is_success())
    }

    async fn challenge(&self, accounts: &PgAccounts, sealing: &Sealer, mut job: ChallengeMail) {
        let Ok(body) = sealing.open(&job.digest, &mut job.sealed) else {
            return;
        };
        if self
            .send(format!("verification/{}", job.id), body.to_vec())
            .await
        {
            let _ = accounts.delivered_mail(job.id, job.attempts).await;
        }
    }

    async fn notify(&self, presence: &PgPresence, sealing: &Sealer, origin: &str, job: InboxMail) {
        let Ok(url) = super::mailboxes::unsubscribe_url(sealing, origin, &job) else {
            return;
        };
        let Some((title, text)) = job.message(&url) else {
            return;
        };
        let Ok(body) = envelope(&self.sender, &job.address, title, &text) else {
            return;
        };
        let key = format!("notice/{}/{}", job.inbox_id, job.destination);
        if self.send(key, body).await {
            let _ = presence.complete_notification(&job).await;
        }
    }

    pub async fn deliver(
        self: Arc<Self>,
        accounts: PgAccounts,
        presence: PgPresence,
        sealing: Arc<Sealer>,
        origin: String,
        shutdown: CancellationToken,
    ) {
        let mut poll = interval(Duration::from_secs(2));
        loop {
            tokio::select! {
                biased;
                _ = shutdown.cancelled() => break,
                _ = poll.tick() => {}
            }
            // Both bounded batches drain before the next tick. A failed claim on
            // one pool must not suppress the other queue.
            let challenges = async {
                if let Ok(jobs) = accounts.due_mail().await {
                    join_all(
                        jobs.into_iter()
                            .map(|job| self.challenge(&accounts, &sealing, job)),
                    )
                    .await;
                }
            };
            let notices = async {
                if let Ok(jobs) = presence.due_notifications().await {
                    join_all(
                        jobs.into_iter()
                            .map(|job| self.notify(&presence, &sealing, &origin, job)),
                    )
                    .await;
                }
            };
            tokio::join!(challenges, notices);
        }
    }

    pub async fn reports(self: Arc<Self>, operations: PgOperations, shutdown: CancellationToken) {
        let mut tick = interval(Duration::from_secs(10));
        tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                _ = shutdown.cancelled() => break,
                _ = tick.tick() => {}
            }
            if self.deliver_reports(&operations, &shutdown).await.is_err() {
                eprintln!("report processing failed");
            }
        }
    }

    async fn deliver_reports(
        &self,
        operations: &PgOperations,
        shutdown: &CancellationToken,
    ) -> Result<(), StorageError> {
        operations.schedule_reports().await?;
        for _ in 0..10 {
            if shutdown.is_cancelled() {
                break;
            }
            let Some(job) = operations.next_notice().await? else {
                break;
            };
            let sent = match envelope(&self.sender, &job.recipient, &job.subject(), &job.detail) {
                Ok(body) => self.send(format!("notice/{}", job.id), body).await,
                Err(_) => false,
            };
            operations.sent_notice(&job, sent).await?;
        }
        Ok(())
    }
}
