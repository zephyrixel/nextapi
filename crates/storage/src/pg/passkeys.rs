use super::*;
use application::passkeys::{Ceremony, Credential, Device};
use serde_json::Value;

#[derive(Clone)]
pub struct PgPasskeys {
    pub(super) ordinary: PgPool,
}

impl PgPasskeys {
    pub async fn devices(&self, user: i64) -> Result<Vec<Credential>> {
        let rows = sqlx::query_as("SELECT id,name,rp,used_at,public_data,revision FROM passkeys WHERE user_id=$1 ORDER BY id")
            .bind(user)
            .fetch_all(&self.ordinary)
            .await?;
        Ok(rows
            .into_iter()
            .map(|(id, name, rp, used_at, data, revision)| Credential {
                device: Device {
                    id,
                    name,
                    rp,
                    used_at,
                },
                data,
                revision,
            })
            .collect())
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
        let (user_id, generation, revision, state) = sqlx::query_as("DELETE FROM passkey_ceremonies c USING users u WHERE c.digest=$1 AND origin=$2 AND registration_session IS NOT DISTINCT FROM $3
        AND expires_at>clock_timestamp() AND u.id=c.user_id AND u.enabled AND u.password_generation=c.generation AND u.revision=c.revision
        RETURNING c.user_id,c.generation,c.revision,c.state")
        .bind(digest).bind(origin).bind(session).fetch_optional(&self.ordinary).await?.ok_or(Error::Authentication)?;
        Ok(Ceremony {
            user_id,
            generation,
            revision,
            state,
        })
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
        device: &Credential,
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
        .bind(device.device.id)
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
