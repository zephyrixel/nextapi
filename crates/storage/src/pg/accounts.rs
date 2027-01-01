use super::*;

#[derive(sqlx::FromRow)]
pub struct Login {
    pub id: i64,
    pub revision: i64,
    pub verifier: String,
    pub password_generation: i64,
    pub verified_email: Option<String>,
}

#[derive(sqlx::FromRow)]
pub struct Mail {
    pub id: i64,
    pub digest: Vec<u8>,
    pub sealed: Vec<u8>,
    pub attempts: i32,
}

pub struct Registration<'a> {
    pub digest: &'a [u8],
    pub address: &'a str,
    pub verifier: &'a str,
    pub limit: Option<u32>,
    pub group: Option<i64>,
    pub promotion: Option<&'a [u8]>,
    pub referral: Option<&'a str>,
    pub invitation: Option<&'a [u8]>,
    pub terms: Option<&'a str>,
}

pub struct Challenge<'a> {
    pub purpose: &'static str,
    pub user: Option<i64>,
    pub address: &'a str,
    pub generation: Option<i64>,
    pub digest: &'a [u8],
    pub sealed: &'a [u8],
}

#[derive(Clone)]
pub struct PgAccounts {
    pub(super) ordinary: PgPool,
    pub(super) recovery: PgPool,
}

impl PgAccounts {
    /// No account existence result is exposed to the requester. A resend
    /// after the cooldown replaces the verifier and fences the old worker.
    pub async fn challenge(&self, c: Challenge<'_>) -> Result<()> {
        let result = sqlx::query("INSERT INTO email_challenges(purpose,address,subject,generation,digest,sealed)
            SELECT $1,$2,u.id,u.password_generation,$4,$5
            FROM (VALUES(1)) seed(n) LEFT JOIN users u ON CASE WHEN $1 IN ('bind','notify') THEN u.id=$6 ELSE u.verified_email=$2 END
            WHERE ($1='register' AND u.id IS NULL AND NOT EXISTS (SELECT FROM users WHERE lower(name)=$2))
               OR ($1='notify' AND u.enabled AND u.password_generation=$3)
               OR ($1='bind' AND u.enabled AND u.password_generation=$3 AND NOT EXISTS(SELECT FROM users WHERE verified_email=$2 OR lower(name)=$2))
               OR ($1 IN ('login','reset') AND u.enabled AND ($3::bigint IS NULL OR u.password_generation=$3))
            ON CONFLICT(address,purpose) DO UPDATE SET id=excluded.id,subject=excluded.subject,
                generation=excluded.generation,digest=excluded.digest,sealed=excluded.sealed,
                attempts=0,due_at=now(),issued_at=now()
            WHERE email_challenges.issued_at < now()-interval '60 seconds'")
            .bind(c.purpose).bind(c.address).bind(c.generation).bind(c.digest).bind(c.sealed).bind(c.user)
            .execute(&self.ordinary).await?;
        if matches!(c.purpose, "login" | "notify") && result.rows_affected() == 0 {
            return Err(Error::Rate);
        }
        Ok(())
    }

    pub async fn due_mail(&self) -> Result<Vec<Mail>> {
        Ok(sqlx::query_as(
            "WITH expired AS (
            DELETE FROM email_challenges WHERE issued_at<=now()-interval '10 minutes'
        ), due AS (
            SELECT id FROM email_challenges WHERE sealed IS NOT NULL AND due_at<=now()
              AND issued_at>now()-interval '10 minutes' AND attempts<5
            ORDER BY due_at LIMIT 8 FOR UPDATE SKIP LOCKED
        ) UPDATE email_challenges c SET attempts=attempts+1,
            due_at=now()+interval '15 seconds'*(1<<attempts)
            FROM due WHERE due.id=c.id RETURNING c.id,c.digest,c.sealed,c.attempts",
        )
        .fetch_all(&self.recovery)
        .await?)
    }

    pub async fn delivered_mail(&self, id: i64, attempts: i32) -> Result<()> {
        sqlx::query("UPDATE email_challenges SET sealed=NULL WHERE id=$1 AND attempts=$2")
            .bind(id)
            .bind(attempts)
            .execute(&self.recovery)
            .await?;
        Ok(())
    }

    pub async fn register_email(&self, registration: Registration<'_>) -> Result<()> {
        let Registration {
            digest,
            address,
            verifier,
            limit,
            group,
            promotion,
            referral,
            invitation,
            terms,
        } = registration;
        let mut tx = self.ordinary.begin().await?;
        let (_, domain) = address.split_once('@').ok_or(Error::Invalid)?;
        if let Some(limit) = limit {
            sqlx::query("SELECT pg_advisory_xact_lock(4701,hashtext($1))")
                .bind(domain)
                .execute(&mut *tx)
                .await?;
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM users
                WHERE verified_email IS NOT NULL AND split_part(verified_email,'@',2)=$1",
            )
            .bind(domain)
            .fetch_one(&mut *tx)
            .await?;
            if count >= i64::from(limit) {
                return Err(Error::Denied);
            }
        }
        let user: i64 = sqlx::query_scalar(
            "WITH verified AS (
            DELETE FROM email_challenges WHERE digest=$1 AND purpose='register' AND address=$2
              AND issued_at>clock_timestamp()-interval '10 minutes' RETURNING address
        ) INSERT INTO users(name,verified_email,verifier)
          SELECT address,address,$3 FROM verified RETURNING id",
        )
        .bind(digest)
        .bind(address)
        .bind(verifier)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::Authentication)?;
        identity::provision_user(&mut tx, user).await?;
        if let Some(code) = referral {
            sqlx::query("INSERT INTO referrals(member_id,owner_id) SELECT $1,a.owner_id FROM affiliates a JOIN users u ON u.id=a.owner_id WHERE code=$2 AND u.enabled FOR SHARE OF a,u RETURNING member_id")
            .bind(user).bind(code.trim().to_ascii_uppercase()).fetch_optional(&mut *tx).await?.ok_or(Error::Denied)?;
        }
        if let Some(code) = invitation {
            community::redeem_credit(&mut tx, user, code, true).await?;
        }
        if let Some(code) = promotion {
            promotions::PgPromotions::award_promotion(&mut tx, user, domain, code).await?;
        }
        if let Some(revision) = terms {
            sqlx::query("INSERT INTO registration_consents(user_id,revision) VALUES($1,$2)")
                .bind(user)
                .bind(revision)
                .execute(&mut *tx)
                .await?;
        }
        if let Some(group) = group {
            sqlx::query("INSERT INTO memberships(user_id,group_id) VALUES ($1,$2)")
                .bind(user)
                .bind(group)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("INSERT INTO audit(actor,action,subject) VALUES($1,'email_register',$1)")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn verify_login(&self, digest: &[u8]) -> Result<(i64, i64, i64)> {
        sqlx::query_as("DELETE FROM email_challenges c USING users u
            WHERE c.digest=$1 AND c.purpose='login' AND c.issued_at>clock_timestamp()-interval '10 minutes'
            AND u.id=c.subject AND u.enabled AND u.verified_email=c.address AND u.password_generation=c.generation
            RETURNING u.id,u.revision,u.password_generation")
            .bind(digest).fetch_optional(&self.ordinary).await?.ok_or(Error::Authentication)
    }

    pub async fn reset_password(&self, digest: &[u8], address: &str, verifier: &str) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        let (user,generation): (i64,i64) = sqlx::query_as("DELETE FROM email_challenges
            WHERE purpose='reset' AND address=$1 AND digest=$2 AND issued_at>clock_timestamp()-interval '10 minutes'
            RETURNING subject,generation").bind(address).bind(digest)
            .fetch_optional(&mut *tx).await?.ok_or(Error::Authentication)?;
        Self::replace_password(tx, user, generation, Some(verifier)).await
    }

    pub async fn change_password(
        &self,
        user: i64,
        generation: i64,
        verifier: Option<&str>,
    ) -> Result<()> {
        Self::replace_password(self.ordinary.begin().await?, user, generation, verifier).await
    }

    async fn replace_password(
        mut tx: Tx<'_>,
        user: i64,
        generation: i64,
        verifier: Option<&str>,
    ) -> Result<()> {
        sqlx::query("UPDATE users SET verifier=coalesce($3,verifier),password_generation=password_generation+1
            WHERE id=$1 AND password_generation=$2 AND enabled RETURNING id")
            .bind(user).bind(generation).bind(verifier).fetch_optional(&mut *tx).await?.ok_or(Error::Authentication)?;
        sqlx::query("DELETE FROM sessions WHERE user_id=$1")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        let action = if verifier.is_some() {
            "change_password"
        } else {
            "revoke_sessions"
        };
        sqlx::query("INSERT INTO audit(actor,action,subject) VALUES($1,$2,$1)")
            .bind(user)
            .bind(action)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn unlink_identity(
        &self,
        write: AuthenticatedWrite,
        issuer: &str,
        available: &[String],
    ) -> Result<()> {
        let user = write.actor;
        let cmd = Command::authenticated(write, "unlink", Some(user));
        let mut w = command::begin(&self.ordinary, cmd).await?;
        if w.fresh {
            let local: bool = sqlx::query_scalar(
                "SELECT verifier<>'' FROM users WHERE id=$1 AND enabled FOR UPDATE",
            )
            .bind(w.command.actor)
            .fetch_one(&mut *w.tx)
            .await?;
            let deleted = sqlx::query("DELETE FROM external_identities WHERE user_id=$1 AND issuer=$2
                AND ($3 OR EXISTS(SELECT FROM external_identities WHERE user_id=$1 AND issuer<>$2 AND issuer=ANY($4)))")
                .bind(w.command.actor).bind(issuer).bind(local).bind(available).execute(&mut *w.tx).await?;
            if deleted.rows_affected() != 1 {
                return Err(Error::Denied);
            }
        }
        w.commit().await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgPersonalProfile {
    pub(super) ordinary: PgPool,
}

impl PgPersonalProfile {
    pub async fn rename(
        &self,
        write: AuthenticatedWrite,
        display_name: String,
        avatar: Option<String>,
    ) -> Result<()> {
        let user = write.actor;
        let cmd = Command::authenticated(write, "rename", Some(user));
        let mut w = command::begin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE users SET display_name=$2,avatar=nullif(coalesce($3,avatar),'') WHERE id=$1 AND enabled RETURNING id")
                .bind(w.command.actor)
                .bind(display_name).bind(avatar)
                .fetch_one(&mut *w.tx)
                .await?;
        }
        w.commit().await?;
        Ok(())
    }
}

#[derive(sqlx::FromRow)]
struct TemplateRow {
    pub event: String,
    pub locale: String,
    pub title: String,
    pub body: String,
    pub revision: i64,
}

#[derive(Clone)]
pub struct PgMailTemplates {
    pub(super) ordinary: PgPool,
}

impl application::notifications::Templates for PgMailTemplates {
    async fn template(
        &self,
        event: &str,
        locale: &str,
    ) -> std::result::Result<
        Option<application::notifications::Template>,
        application::write::Failure,
    > {
        let row: Option<TemplateRow> = sqlx::query_as(
            "SELECT event,locale,title,body,revision FROM mail_templates WHERE event=$1 AND locale=$2",
        )
        .bind(event).bind(locale).fetch_optional(&self.ordinary).await.map_err(Error::from)?;
        Ok(row.map(|row| application::notifications::Template {
            event: row.event,
            locale: row.locale,
            title: row.title,
            body: row.body,
            revision: row.revision,
        }))
    }

    async fn set_template(
        &self,
        write: AuthenticatedWrite,
        t: application::notifications::Template,
    ) -> std::result::Result<(), application::write::Failure> {
        let cmd = Command::authenticated(write, "save_template", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let saved = if t.revision == 0 {
                sqlx::query_scalar("INSERT INTO mail_templates(id,event,locale,title,body) VALUES($1,$2,$3,$4,$5) RETURNING id")
                    .bind(w.id).bind(t.event).bind(t.locale).bind(t.title).bind(t.body).fetch_one(&mut *w.tx).await.map_err(Error::from)?
            } else {
                sqlx::query_scalar("UPDATE mail_templates SET title=$3,body=$4,revision=revision+1 WHERE event=$1 AND locale=$2 AND revision=$5 RETURNING id")
                    .bind(t.event).bind(t.locale).bind(t.title).bind(t.body).bind(t.revision).fetch_optional(&mut *w.tx).await.map_err(Error::from)?.ok_or(Error::Stale)?
            };
            w.set_result(saved).await?;
        }
        w.commit().await?;
        Ok(())
    }

    async fn restore_template(
        &self,
        write: AuthenticatedWrite,
        event: &str,
        locale: &str,
        expected: i64,
    ) -> std::result::Result<(), application::write::Failure> {
        let cmd = Command::authenticated(write, "restore_template", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let deleted = sqlx::query(
                "DELETE FROM mail_templates
                 WHERE event=$1 AND locale=$2 AND revision=$3 RETURNING id",
            )
            .bind(event)
            .bind(locale)
            .bind(expected)
            .fetch_optional(&mut *w.tx)
            .await
            .map_err(Error::from)?;
            if deleted.is_none() {
                let current: Option<i64> = sqlx::query_scalar(
                    "SELECT revision FROM mail_templates WHERE event=$1 AND locale=$2",
                )
                .bind(event)
                .bind(locale)
                .fetch_optional(&mut *w.tx)
                .await
                .map_err(Error::from)?;
                if current.is_some() || expected != 0 {
                    return Err(Error::Stale.into());
                }
            }
        }
        w.commit().await?;
        Ok(())
    }
}

impl PgAccounts {
    pub async fn confirm_binding(
        &self,
        user: i64,
        address: &str,
        digest: &[u8],
        limit: Option<u32>,
    ) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        let domain = address.split_once('@').ok_or(Error::Invalid)?.1;
        if let Some(limit) = limit {
            sqlx::query("SELECT pg_advisory_xact_lock(4701,hashtext($1))")
                .bind(domain)
                .execute(&mut *tx)
                .await?;
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM users WHERE id<>$1 AND split_part(verified_email,'@',2)=$2",
            )
            .bind(user)
            .bind(domain)
            .fetch_one(&mut *tx)
            .await?;
            if count >= i64::from(limit) {
                return Err(Error::Denied);
            }
        }
        let generation:i64=sqlx::query_scalar("DELETE FROM email_challenges WHERE purpose='bind' AND address=$1
            AND digest=$2 AND subject=$3 AND issued_at>clock_timestamp()-interval '10 minutes' RETURNING generation")
           .bind(address).bind(digest).bind(user).fetch_optional(&mut *tx).await?.ok_or(Error::Authentication)?;
        sqlx::query("UPDATE users SET verified_email=$2,name=CASE WHEN name=verified_email THEN $2 ELSE name END,
            password_generation=password_generation+1,revision=revision+1 WHERE id=$1 AND enabled AND password_generation=$3
            AND NOT EXISTS(SELECT FROM users WHERE id<>$1 AND lower(name)=$2) RETURNING id")
           .bind(user).bind(address).bind(generation).fetch_optional(&mut *tx).await?.ok_or(Error::Stale)?;
        sqlx::query("DELETE FROM sessions WHERE user_id=$1")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO audit(actor,action,subject) VALUES($1,'bind_email',$1)")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
}
