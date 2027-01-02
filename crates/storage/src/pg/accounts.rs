use super::*;
use access::registration::Challenge;
use application::notifications::{ChallengeMail, Template, Templates};
use sqlx::Row as _;

use application::registration::email::{NewChallenge, Registration};

#[derive(Clone)]
pub struct PgAccounts {
    pub(super) ordinary: PgPool,
    pub(super) recovery: PgPool,
}

impl PgAccounts {
    /// No account existence result is exposed to the requester. A resend
    /// after the cooldown replaces the verifier and fences the old worker.
    pub async fn challenge(&self, c: NewChallenge<'_>) -> Result<()> {
        let result = sqlx::query(
            "INSERT INTO email_challenges(purpose,address,subject,generation,digest,sealed)
             SELECT $1,$2,u.id,u.password_generation,$4,$5
             FROM (VALUES(1)) seed(n) LEFT JOIN users u
               ON CASE WHEN $6::bigint IS NULL THEN u.verified_email=$2 ELSE u.id=$6 END
             WHERE CASE WHEN $7 THEN u.enabled AND ($3::bigint IS NULL OR u.password_generation=$3)
                        ELSE u.id IS NULL END
               AND (NOT $8 OR NOT EXISTS(SELECT FROM users WHERE verified_email=$2 OR lower(name)=$2))
             ON CONFLICT(address,purpose) DO UPDATE SET id=excluded.id,subject=excluded.subject,
                generation=excluded.generation,digest=excluded.digest,sealed=excluded.sealed,
                attempts=0,due_at=now(),issued_at=now()
             WHERE email_challenges.issued_at < now()-make_interval(secs=>$9::int)",
        )
        .bind(c.kind.name())
        .bind(c.address)
        .bind(c.kind.generation())
        .bind(c.digest)
        .bind(c.sealed)
        .bind(c.kind.owner())
        .bind(c.kind.requires_account())
        .bind(c.kind.requires_unused_address())
        .bind(Challenge::RESEND_SECONDS)
        .execute(&self.ordinary)
        .await?;
        if c.kind.must_issue() && result.rows_affected() == 0 {
            return Err(Error::Rate);
        }
        Ok(())
    }

    pub async fn due_mail(&self) -> Result<Vec<ChallengeMail>> {
        Ok(sqlx::query(
            "WITH expired AS (
            DELETE FROM email_challenges WHERE issued_at<=now()-make_interval(mins=>$1)
        ), due AS (
            SELECT id FROM email_challenges WHERE sealed IS NOT NULL AND due_at<=now()
              AND issued_at>now()-make_interval(mins=>$1) AND attempts<cardinality($2::int[])
            ORDER BY due_at,id LIMIT 8 FOR UPDATE SKIP LOCKED
        ) UPDATE email_challenges c SET attempts=attempts+1,
            due_at=now()+make_interval(secs=>($2::int[])[c.attempts+1])
            FROM due WHERE due.id=c.id RETURNING c.id,c.digest,c.sealed,c.attempts",
        )
        .bind(Challenge::LIFETIME_MINUTES)
        .bind(ChallengeMail::retry_seconds().as_slice())
        .try_map(|row: sqlx::postgres::PgRow| {
            Ok(ChallengeMail {
                id: row.try_get("id")?,
                digest: row.try_get("digest")?,
                sealed: row.try_get("sealed")?,
                attempts: row.try_get("attempts")?,
            })
        })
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

    pub async fn domain_users(&self, domain: &str) -> Result<i64> {
        domain_users(&self.ordinary, domain, None).await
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
        let domain = lock_domain(&mut tx, address, limit, None).await?;
        let user: i64 = sqlx::query_scalar(
            "WITH verified AS (
            DELETE FROM email_challenges WHERE digest=$1 AND purpose='register' AND address=$2
              AND issued_at>clock_timestamp()-make_interval(mins=>$4) RETURNING address
        ) INSERT INTO users(name,verified_email,verifier)
          SELECT address,address,$3 FROM verified RETURNING id",
        )
        .bind(digest)
        .bind(address)
        .bind(verifier)
        .bind(Challenge::LIFETIME_MINUTES)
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
            WHERE c.digest=$1 AND c.purpose='login' AND c.issued_at>clock_timestamp()-make_interval(mins=>$2)
            AND u.id=c.subject AND u.enabled AND u.verified_email=c.address AND u.password_generation=c.generation
            RETURNING u.id,u.revision,u.password_generation")
            .bind(digest).bind(Challenge::LIFETIME_MINUTES).fetch_optional(&self.ordinary).await?.ok_or(Error::Authentication)
    }

    pub async fn reset_password(&self, digest: &[u8], address: &str, verifier: &str) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        let (user,generation): (i64,i64) = sqlx::query_as("DELETE FROM email_challenges
            WHERE purpose='reset' AND address=$1 AND digest=$2 AND issued_at>clock_timestamp()-make_interval(mins=>$3)
            RETURNING subject,generation").bind(address).bind(digest).bind(Challenge::LIFETIME_MINUTES)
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
        self,
        (write, display_name, avatar): (AuthenticatedWrite, String, Option<String>),
    ) -> Result<()> {
        let user = write.actor;
        let cmd = Command::authenticated(write, "rename", Some(user));
        let mut w = command::begin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE users SET display_name=$2,avatar=nullif(coalesce($3,avatar),'') WHERE id=$1 AND enabled RETURNING id")
                .bind(w.command.actor)
                .bind(display_name).bind(avatar)
                .fetch_one(&mut *w.tx)
                .await.map_err(Error::from)?;
        }
        w.commit().await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgMailTemplates {
    pub(super) ordinary: PgPool,
}

impl Templates for PgMailTemplates {
    async fn template(
        &self,
        event: &str,
        locale: &str,
    ) -> std::result::Result<Option<Template>, application::write::Failure> {
        Ok(sqlx::query(
            "SELECT event,locale,title,body,revision FROM mail_templates WHERE event=$1 AND locale=$2",
        )
        .bind(event).bind(locale)
        .try_map(|row| Ok(Template {
            event: row.try_get("event")?,
            locale: row.try_get("locale")?,
            title: row.try_get("title")?,
            body: row.try_get("body")?,
            revision: row.try_get("revision")?,
        })).fetch_optional(&self.ordinary).await.map_err(Error::from)?)
    }

    async fn set_template(
        &self,
        write: AuthenticatedWrite,
        t: Template,
    ) -> std::result::Result<(), application::write::Failure> {
        t.validate()?;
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
        Template::defaults(event, locale)?;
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
        lock_domain(&mut tx, address, limit, Some(user)).await?;
        let generation:i64=sqlx::query_scalar("DELETE FROM email_challenges WHERE purpose='bind' AND address=$1
            AND digest=$2 AND subject=$3 AND issued_at>clock_timestamp()-make_interval(mins=>$4) RETURNING generation")
           .bind(address).bind(digest).bind(user).bind(Challenge::LIFETIME_MINUTES).fetch_optional(&mut *tx).await?.ok_or(Error::Authentication)?;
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

async fn domain_users<'a>(
    db: impl sqlx::PgExecutor<'a>,
    domain: &str,
    replacing: Option<i64>,
) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM users WHERE verified_email IS NOT NULL
         AND split_part(verified_email,'@',2)=$1 AND id IS DISTINCT FROM $2",
    )
    .bind(domain)
    .bind(replacing)
    .fetch_one(db)
    .await?)
}

/// Registration and rebinding serialize on the same domain. Count after
/// taking the lock, excluding the user whose address will be replaced.
async fn lock_domain<'a>(
    tx: &mut Tx<'_>,
    address: &'a str,
    limit: Option<u32>,
    replacing: Option<i64>,
) -> Result<&'a str> {
    let domain = address.split_once('@').ok_or(Error::Invalid)?.1;
    if let Some(limit) = limit {
        sqlx::query("SELECT pg_advisory_xact_lock(4701,hashtext($1))")
            .bind(domain)
            .execute(&mut **tx)
            .await?;
        let users = domain_users(&mut **tx, domain, replacing).await?;
        if !access::registration::Domains::admits_user(users, limit) {
            return Err(Error::Denied);
        }
    }
    Ok(domain)
}
