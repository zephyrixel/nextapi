use super::*;
use serde_json::Value;

#[derive(sqlx::FromRow)]
pub struct Ceremony {
    pub user_id: i64,
    pub generation: i64,
    pub revision: i64,
    pub state: Value,
}
#[derive(sqlx::FromRow)]
pub struct Device {
    pub id: i64,
    pub name: String,
    pub rp: String,
    pub public_data: Value,
    pub revision: i64,
    pub used_at: Option<Time>,
}

#[derive(Clone)]
pub struct PgPresence {
    pub(super) ordinary: PgPool,
}

impl PgPresence {
    pub async fn devices(&self, user: i64) -> Result<Vec<Device>> {
        Ok(sqlx::query_as("SELECT id,name,rp,public_data,revision,used_at FROM passkeys WHERE user_id=$1 ORDER BY id")
      .bind(user).fetch_all(&self.ordinary).await?)
    }
    pub async fn passkey_handle(&self, user: i64, random: &[u8]) -> Result<Vec<u8>> {
        Ok(sqlx::query_scalar("INSERT INTO passkey_users VALUES($1,$2) ON CONFLICT(user_id) DO UPDATE SET user_id=$1 RETURNING handle")
      .bind(user).bind(random).fetch_one(&self.ordinary).await?)
    }
    pub async fn start_ceremony(
        &self,
        digest: &[u8],
        origin: &str,
        session: Option<&[u8]>,
        c: Ceremony,
    ) -> Result<()> {
        sqlx::query("WITH expired AS (DELETE FROM passkey_ceremonies WHERE expires_at<=now())
      INSERT INTO passkey_ceremonies(digest,user_id,generation,revision,origin,registration_session,state) VALUES($1,$2,$3,$4,$5,$6,$7)")
      .bind(digest).bind(c.user_id).bind(c.generation).bind(c.revision).bind(origin).bind(session).bind(c.state)
      .execute(&self.ordinary).await?;
        Ok(())
    }
    pub async fn take_ceremony(
        &self,
        digest: &[u8],
        origin: &str,
        session: Option<&[u8]>,
    ) -> Result<Ceremony> {
        sqlx::query_as("DELETE FROM passkey_ceremonies c USING users u WHERE c.digest=$1 AND origin=$2 AND registration_session IS NOT DISTINCT FROM $3
        AND expires_at>clock_timestamp() AND u.id=c.user_id AND u.enabled AND u.password_generation=c.generation AND u.revision=c.revision
        RETURNING c.user_id,c.generation,c.revision,c.state")
        .bind(digest).bind(origin).bind(session).fetch_optional(&self.ordinary).await?.ok_or(Error::Authentication)
    }
    pub async fn register_device(
        &self,
        user: i64,
        session: &[u8],
        rp: &str,
        name: &str,
        id: &[u8],
        data: Value,
    ) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        sqlx::query("SELECT k.user_id FROM passkey_users k JOIN sessions s ON s.user_id=k.user_id JOIN users u ON u.id=k.user_id
            WHERE k.user_id=$1 AND s.digest=$2 AND s.expires_at>clock_timestamp()
            AND u.enabled AND u.revision=s.revision FOR UPDATE OF k FOR SHARE OF u,s")
            .bind(user).bind(session)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query("WITH inserted AS (INSERT INTO passkeys(user_id,rp,name,credential_id,public_data)
       SELECT $1,$2,$3,$4,$5 WHERE (SELECT count(*) FROM passkeys WHERE user_id=$1)<20 RETURNING id)
       INSERT INTO audit(actor,action,subject) SELECT $1,'register_passkey',id FROM inserted RETURNING id")
       .bind(user).bind(rp).bind(name).bind(id).bind(data).fetch_optional(&mut *tx).await?.ok_or(Error::Denied)?;
        tx.commit().await?;
        Ok(())
    }
    pub async fn used_device(
        &self,
        user: i64,
        device: &Device,
        handle: Option<&[u8]>,
        counter: u32,
        data: Value,
    ) -> Result<()> {
        // Concurrent ceremonies can have different snapshots. Test the counter
        // against the latest stored value as well as the WebAuthn challenge.
        sqlx::query(
            "UPDATE passkeys p SET public_data=$4,used_at=now(),revision=revision+1,sign_count=$6
            FROM passkey_users k WHERE p.id=$1 AND p.user_id=$2 AND p.revision=$3
            AND k.user_id=p.user_id AND ($5::bytea IS NULL OR k.handle=$5)
            AND ((sign_count=0 AND $6=0) OR sign_count<$6) RETURNING id",
        )
        .bind(device.id)
        .bind(user)
        .bind(device.revision)
        .bind(data)
        .bind(handle)
        .bind(i64::from(counter))
        .fetch_optional(&self.ordinary)
        .await?
        .ok_or(Error::Authentication)?;
        Ok(())
    }
    pub async fn edit_device(&self, user: i64, id: i64, name: Option<String>) -> Result<()> {
        let sql = if name.is_some() {
            "WITH changed AS (UPDATE passkeys SET name=$3,revision=revision+1 WHERE user_id=$1 AND id=$2 RETURNING id)
         INSERT INTO audit(actor,action,subject) SELECT $1,'rename_passkey',id FROM changed RETURNING id"
        } else {
            "WITH changed AS (DELETE FROM passkeys WHERE user_id=$1 AND id=$2 AND $3::text IS NULL RETURNING id)
         INSERT INTO audit(actor,action,subject) SELECT $1,'delete_passkey',id FROM changed RETURNING id"
        };
        sqlx::query(sql)
            .bind(user)
            .bind(id)
            .bind(name)
            .fetch_one(&self.ordinary)
            .await?;
        Ok(())
    }
}

#[derive(sqlx::FromRow)]
pub struct Notice {
    pub inbox_id: i64,
    pub destination: i64,
    pub address: String,
    pub kind: String,
    pub verified: Time,
}
impl PgPresence {
    pub async fn mailboxes(&self, user: i64) -> Result<Vec<Value>> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('id',id::text,'address',address,'enabled',enabled,
       'verified_at',verified_at,'unsubscribed',unsubscribed_at IS NOT NULL) FROM notification_addresses WHERE user_id=$1 ORDER BY id")
        .bind(user).fetch_all(&self.ordinary).await?)
    }
    pub async fn verify_mailbox(&self, user: i64, address: &str, hash: &[u8]) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        sqlx::query("SELECT id FROM users WHERE id=$1 AND enabled FOR UPDATE")
            .bind(user)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query("WITH proof AS (DELETE FROM email_challenges e USING users u WHERE u.id=$1 AND e.subject=u.id
        AND purpose='notify' AND address=$2 AND digest=$3 AND u.password_generation=e.generation AND issued_at>now()-interval '10 minutes' RETURNING e.subject)
        INSERT INTO notification_addresses(user_id,address) SELECT subject,$2 FROM proof
        WHERE (SELECT count(*) FROM notification_addresses WHERE user_id=$1 AND address<>$2)<10
        ON CONFLICT(user_id,address) DO UPDATE SET verified_at=now(),enabled=true,unsubscribed_at=NULL RETURNING id")
      .bind(user).bind(address).bind(hash).fetch_optional(&mut *tx).await?.ok_or(Error::Denied)?;
        tx.commit().await?;
        Ok(())
    }
    pub async fn change_mailbox(&self, user: i64, id: i64, enabled: Option<bool>) -> Result<()> {
        if let Some(enabled) = enabled {
            sqlx::query("UPDATE notification_addresses SET enabled=$3 WHERE user_id=$1 AND id=$2 AND (NOT $3 OR unsubscribed_at IS NULL) RETURNING id")
        .bind(user).bind(id).bind(enabled).fetch_optional(&self.ordinary).await?.ok_or(Error::Denied)?;
        } else {
            sqlx::query(
                "DELETE FROM notification_addresses WHERE user_id=$1 AND id=$2 RETURNING id",
            )
            .bind(user)
            .bind(id)
            .fetch_one(&self.ordinary)
            .await?;
        }
        Ok(())
    }
    pub async fn unsubscribe(&self, id: i64, verified: Time) -> Result<()> {
        sqlx::query("UPDATE notification_addresses SET enabled=false,unsubscribed_at=now() WHERE id=$1 AND verified_at=$2")
        .bind(id).bind(verified).execute(&self.ordinary).await?;
        Ok(())
    }
    pub async fn due_notifications(&self) -> Result<Vec<Notice>> {
        sqlx::query("DELETE FROM notification_deliveries d WHERE (attempts>=5 AND due_at<=now())
        OR NOT EXISTS (SELECT FROM notification_addresses n JOIN users u ON u.id=n.user_id JOIN inbox i ON i.owner_id=u.id
            WHERE n.id=d.destination AND n.enabled AND u.enabled AND i.id=d.inbox_id AND i.created_at>=n.verified_at AND i.created_at>now()-interval '24 hours')")
         .execute(&self.ordinary).await?;
        Ok(sqlx::query_as("WITH due AS (
        SELECT d.inbox_id,d.destination FROM notification_deliveries d WHERE due_at<=now() AND attempts<5
        ORDER BY due_at LIMIT 8 FOR UPDATE SKIP LOCKED)
        UPDATE notification_deliveries d SET attempts=attempts+1,due_at=now()+interval '2 minutes'*(attempts+1)
        FROM due,notification_addresses n,inbox i,users u WHERE (d.inbox_id,d.destination)=(due.inbox_id,due.destination)
         AND i.id=d.inbox_id AND n.id=d.destination AND n.user_id=i.owner_id AND n.enabled AND u.id=n.user_id AND u.enabled
         AND i.created_at>=n.verified_at AND i.created_at>now()-interval '24 hours'
        RETURNING d.inbox_id,d.destination,n.address,i.kind,n.verified_at verified").fetch_all(&self.ordinary).await?)
    }
    pub async fn complete_notification(&self, n: &Notice) -> Result<()> {
        sqlx::query("DELETE FROM notification_deliveries WHERE inbox_id=$1 AND destination=$2")
            .bind(n.inbox_id)
            .bind(n.destination)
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
    pub async fn organizations(&self, user: i64) -> Result<Vec<Value>> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('organization',o.organization,'attributes',o.attributes,
        'synced_at',o.synced_at) FROM organization_identities o JOIN external_identities e USING(issuer,subject)
        WHERE e.user_id=$1 ORDER BY o.organization").bind(user).fetch_all(&self.ordinary).await?)
    }
}
