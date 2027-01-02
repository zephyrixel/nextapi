use super::*;

use application::factors::Factor;

#[derive(Clone)]
pub struct PgFactors {
    pub(super) ordinary: PgPool,
}

impl PgFactors {
    pub async fn enroll(&self, user: i64, password_generation: i64, sealed: Vec<u8>) -> Result<()> {
        sqlx::query("INSERT INTO authenticators(user_id,sealed)
          SELECT id,$3 FROM users WHERE id=$1 AND enabled AND password_generation=$2
          ON CONFLICT(user_id) DO UPDATE SET sealed=excluded.sealed,pending_until=excluded.pending_until,generation=excluded.generation
          WHERE authenticators.pending_until IS NOT NULL RETURNING user_id")
          .bind(user).bind(password_generation).bind(sealed).fetch_optional(&self.ordinary).await?.ok_or(Error::Conflict)?;
        Ok(())
    }

    pub async fn start_factor(&self, user: i64, generation: i64, digest: Vec<u8>) -> Result<bool> {
        Ok(sqlx::query(
            "INSERT INTO login_factors(digest,user_id,generation)
            SELECT $1,user_id,$3 FROM authenticators WHERE user_id=$2 AND pending_until IS NULL",
        )
        .bind(digest)
        .bind(user)
        .bind(generation)
        .execute(&self.ordinary)
        .await?
        .rows_affected()
            == 1)
    }

    pub async fn factor(
        &self,
        user: Option<i64>,
        flow: Option<&[u8]>,
        pending: bool,
    ) -> Result<Option<Factor>> {
        let row = sqlx::query_as("SELECT user_id,generation,sealed,floor(extract(epoch FROM now())/$4::bigint)::bigint step
            FROM authenticators WHERE user_id=coalesce($1,(SELECT user_id FROM login_factors WHERE digest=$2 AND expires_at>now()))
              AND CASE WHEN $3 THEN pending_until>now() ELSE pending_until IS NULL END")
            .bind(user).bind(flow).bind(pending).bind(access::session::FACTOR_SECONDS).fetch_optional(&self.ordinary).await?;
        Ok(row.map(|(user_id, generation, sealed, step)| Factor {
            user_id,
            generation,
            sealed,
            step,
        }))
    }

    pub async fn enabled(&self, user: i64) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM authenticators WHERE user_id=$1 AND pending_until IS NULL)",
        )
        .bind(user)
        .fetch_one(&self.ordinary)
        .await?)
    }

    pub async fn consume_factor(
        &self,
        factor: Factor,
        flow: Option<Vec<u8>>,
        disable: bool,
    ) -> Result<(i64, i64, i64)> {
        let mut tx = self.ordinary.begin().await?;
        let user = factor.user_id;
        let (revision, generation): (i64, i64) = sqlx::query_as(
            "SELECT revision,password_generation FROM users WHERE id=$1 AND enabled FOR UPDATE",
        )
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
        if let Some(key) = flow {
            sqlx::query("DELETE FROM login_factors WHERE digest=$1 AND user_id=$2 AND generation=$3 AND expires_at>clock_timestamp() RETURNING user_id")
                .bind(key).bind(user).bind(generation).fetch_optional(&mut *tx).await?.ok_or(Error::Authentication)?;
        }
        let pending: bool = sqlx::query_scalar(
            "SELECT pending_until IS NOT NULL FROM authenticators
            WHERE user_id=$1 AND generation=$2 AND (last_step IS NULL OR last_step<$3)
              AND (pending_until IS NULL OR pending_until>clock_timestamp())
              AND $3=floor(extract(epoch FROM clock_timestamp())/$4::bigint)::bigint FOR UPDATE",
        )
        .bind(user)
        .bind(factor.generation)
        .bind(factor.step)
        .bind(access::session::FACTOR_SECONDS)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::Authentication)?;
        if disable {
            sqlx::query("DELETE FROM authenticators WHERE user_id=$1")
                .bind(user)
                .execute(&mut *tx)
                .await?;
        } else {
            sqlx::query(
                "UPDATE authenticators SET last_step=$2,pending_until=NULL WHERE user_id=$1",
            )
            .bind(user)
            .bind(factor.step)
            .execute(&mut *tx)
            .await?;
        }
        if disable || pending {
            sqlx::query("UPDATE users SET password_generation=password_generation+1 WHERE id=$1")
                .bind(user)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM sessions WHERE user_id=$1")
                .bind(user)
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO audit(actor,action,subject) VALUES($1,$2,$1)")
                .bind(user)
                .bind(if pending {
                    "authenticator_enabled"
                } else {
                    "authenticator_disabled"
                })
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok((user, revision, generation))
    }
}
