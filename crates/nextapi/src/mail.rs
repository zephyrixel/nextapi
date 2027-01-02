//! Resend's transactional email API. Store only the sealed envelope until
//! acknowledged. Reuse the challenge id for provider-side deduplication.
pub mod config;

use application::notifications::{ChallengeMail, InboxMail};
use std::{sync::Arc, time::Duration};

pub struct Mailer {
    origin: String,
    sealing: Arc<runtime::sealing::Sealer>,
    pub sender: String,
    endpoint: String,
    api_key: String,
    client: reqwest::Client,
}
impl Mailer {
    async fn send(&self, accounts: &storage::PgAccounts, mut mail: ChallengeMail) {
        let Ok(body) = self.sealing.open(&mail.digest, &mut mail.sealed) else {
            return;
        };
        let sent = self
            .client
            .post(&self.endpoint)
            .bearer_auth(&self.api_key)
            .header("Idempotency-Key", format!("verification/{}", mail.id))
            .header("Content-Type", "application/json")
            .body(body.to_vec())
            .send()
            .await;
        if sent.is_ok_and(|r| r.status().is_success()) {
            let _ = accounts.delivered_mail(mail.id, mail.attempts).await;
        }
    }

    async fn notify(&self, presence: &storage::PgPresence, n: InboxMail) {
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        let title = match n.kind.as_str() {
            "low_balance" => "余额不足",
            "subscription_ending" => "订阅即将到期",
            "quota_low" => "剩余额度较低",
            _ => return,
        };
        let Ok(proof) = serde_json::to_vec(&(n.destination, n.verified)) else {
            return;
        };
        let Ok(bytes) = self.sealing.seal(b"unsubscribe", proof) else {
            return;
        };
        let url = format!(
            "{}/api/v2/notifications/unsubscribe?proof={}",
            self.origin,
            URL_SAFE_NO_PAD.encode(bytes)
        );
        let sent = self
            .client
            .post(&self.endpoint)
            .bearer_auth(&self.api_key)
            .header(
                "Idempotency-Key",
                format!("notice/{}/{}", n.inbox_id, n.destination),
            )
            .json(
                &serde_json::json!({"from":self.sender,"to":[n.address],"subject":title,
         "text":format!("{title}。请登录查看详情。\n退订此邮箱的通知：{url}")}),
            )
            .send()
            .await;
        if sent.is_ok_and(|r| r.status().is_success()) {
            let _ = presence.complete_notification(&n).await;
        }
    }
}

pub async fn deliver(
    mailer: Arc<Mailer>,
    accounts: storage::PgAccounts,
    presence: storage::PgPresence,
    shutdown: tokio_util::sync::CancellationToken,
) {
    use futures_util::future::join_all;
    let mut poll = tokio::time::interval(Duration::from_secs(2));
    loop {
        tokio::select! { _ = shutdown.cancelled() => break, _ = poll.tick() => {} }
        if let Ok(jobs) = accounts.due_mail().await {
            let deliveries = jobs.into_iter().map(|job| mailer.send(&accounts, job));
            let notices = async {
                if let Ok(notices) = presence.due_notifications().await {
                    join_all(notices.into_iter().map(|n| mailer.notify(&presence, n))).await;
                }
            };
            tokio::join!(join_all(deliveries), notices);
        }
    }
}

impl Mailer {
    pub async fn deliver_notices(
        &self,
        operations: &storage::PgOperations,
    ) -> Result<(), storage::StorageError> {
        for _ in 0..10 {
            let Some(job) = operations.next_notice().await? else {
                break;
            };
            let ok = self
                .client
                .post(&self.endpoint)
                .bearer_auth(&self.api_key)
                .header("Idempotency-Key", format!("notice/{}", job.id))
                .json(&serde_json::json!({"from":self.sender,"to":[job.recipient],
                    "subject":format!("NextAPI · {}",job.kind),"text":job.detail}))
                .send()
                .await
                .is_ok_and(|reply| reply.status().is_success());
            operations.sent_notice(&job, ok).await?;
        }
        Ok(())
    }
}
