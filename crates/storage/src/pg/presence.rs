use super::*;
use access::registration::Challenge;
use application::notifications::{
    Mailbox, Organization, Presence,
    inbox::{self, InboxMail},
};
use application::write::Failure;
use serde_json::Value;
use sqlx::Row as _;

#[derive(Clone)]
pub struct PgPresence {
    pub(super) ordinary: PgPool,
}

impl PgPresence {
    pub async fn verify_mailbox(&self, user: i64, address: &str, hash: &[u8]) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        sqlx::query("SELECT id FROM users WHERE id=$1 AND enabled FOR UPDATE")
            .bind(user)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query(
            "WITH proof AS (
                DELETE FROM email_challenges e USING users u
                WHERE u.id=$1 AND e.subject=u.id AND purpose='notify' AND address=$2 AND digest=$3
                  AND u.password_generation=e.generation AND issued_at>now()-make_interval(mins=>$4)
                RETURNING e.subject
             )
             INSERT INTO notification_addresses(user_id,address) SELECT subject,$2 FROM proof
             WHERE (SELECT count(*) FROM notification_addresses WHERE user_id=$1 AND address<>$2)<$5
             ON CONFLICT(user_id,address) DO UPDATE
             SET verified_at=now(),enabled=true,unsubscribed_at=NULL RETURNING id",
        )
        .bind(user)
        .bind(address)
        .bind(hash)
        .bind(Challenge::LIFETIME_MINUTES)
        .bind(inbox::ADDRESS_LIMIT)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::Denied)?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn unsubscribe(&self, id: i64, verified: Time) -> Result<()> {
        sqlx::query("UPDATE notification_addresses SET enabled=false,unsubscribed_at=now() WHERE id=$1 AND verified_at=$2")
        .bind(id).bind(verified).execute(&self.ordinary).await?;
        Ok(())
    }

    pub async fn due_notifications(&self) -> Result<Vec<InboxMail>> {
        Ok(sqlx::query(include_str!("presence/claim.sql"))
            .bind(inbox::DELIVERY_HOURS)
            .bind(InboxMail::retry_seconds().as_slice())
            .try_map(|row: sqlx::postgres::PgRow| {
                Ok(InboxMail {
                    inbox_id: row.try_get("inbox_id")?,
                    destination: row.try_get("destination")?,
                    address: row.try_get("address")?,
                    kind: row.try_get("kind")?,
                    verified: row.try_get("verified_at")?,
                    attempts: row.try_get("attempts")?,
                })
            })
            .fetch_all(&self.ordinary)
            .await?)
    }

    pub async fn complete_notification(&self, n: &InboxMail) -> Result<()> {
        sqlx::query(
            "DELETE FROM notification_deliveries d USING notification_addresses n
            WHERE d.inbox_id=$1 AND d.destination=$2 AND d.attempts=$3
              AND n.id=d.destination AND n.verified_at=$4",
        )
        .bind(n.inbox_id)
        .bind(n.destination)
        .bind(n.attempts)
        .bind(n.verified)
        .execute(&self.ordinary)
        .await?;
        Ok(())
    }

    pub async fn can_complete_email(&self, session: &[u8], user: i64) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT FROM sessions s JOIN users u ON u.id=s.user_id
        JOIN external_identities e ON e.user_id=u.id JOIN organization_identities o USING(issuer,subject)
        WHERE s.digest=$1 AND u.id=$2 AND u.enabled AND u.revision=s.revision AND s.expires_at>now()
        AND s.authenticated_at>now()-interval '5 minutes' AND u.verifier='' AND u.verified_email IS NULL)")
      .bind(session).bind(user).fetch_one(&self.ordinary).await?)
    }
}

impl Presence for PgPresence {
    async fn mailboxes(&self, user: i64) -> std::result::Result<Vec<Mailbox>, Failure> {
        let rows:Vec<(i64,String,bool,Option<Time>,bool)>=sqlx::query_as(
            "SELECT id,address,enabled,verified_at,unsubscribed_at IS NOT NULL FROM notification_addresses WHERE user_id=$1 ORDER BY id")
            .bind(user).fetch_all(&self.ordinary).await.map_err(Error::from)?;
        Ok(rows
            .into_iter()
            .map(
                |(id, address, enabled, verified_at, unsubscribed)| Mailbox {
                    id,
                    address,
                    enabled,
                    verified_at,
                    unsubscribed,
                },
            )
            .collect())
    }
    async fn organizations(
        &self,
        user: i64,
        session: Vec<u8>,
    ) -> std::result::Result<(Vec<Organization>, bool), Failure> {
        let rows:Vec<(String,Value,Time)>=sqlx::query_as("SELECT o.organization,o.attributes,o.synced_at FROM organization_identities o JOIN external_identities e USING(issuer,subject)
        WHERE e.user_id=$1 ORDER BY o.organization").bind(user).fetch_all(&self.ordinary).await.map_err(Error::from)?;
        let complete = !rows.is_empty() && self.can_complete_email(&session, user).await?;
        Ok((
            rows.into_iter()
                .map(|(organization, attributes, synced_at)| Organization {
                    organization,
                    attributes,
                    synced_at,
                })
                .collect(),
            complete,
        ))
    }
    async fn change_mailbox(
        &self,
        user: i64,
        id: i64,
        enabled: Option<bool>,
    ) -> std::result::Result<(), Failure> {
        if let Some(enabled) = enabled {
            sqlx::query("UPDATE notification_addresses SET enabled=$3 WHERE user_id=$1 AND id=$2 AND (NOT $3 OR unsubscribed_at IS NULL) RETURNING id")
        .bind(user).bind(id).bind(enabled).fetch_optional(&self.ordinary).await.map_err(Error::from)?.ok_or(Error::Denied)?;
        } else {
            sqlx::query(
                "DELETE FROM notification_addresses WHERE user_id=$1 AND id=$2 RETURNING id",
            )
            .bind(user)
            .bind(id)
            .fetch_one(&self.ordinary)
            .await
            .map_err(Error::from)?;
        }
        Ok(())
    }
}
