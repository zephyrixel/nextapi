use super::*;

use pool::resources::checks::Pause;

use application::registration::PendingFlow;
use application::resources::checks::{Credential, Observation};
use pool::resources::checks::{ModelPause, Status};
use pool::resources::proxies::Egress;
use sqlx::{Row, postgres::PgRow};

pub(super) fn credential(row: &PgRow) -> sqlx::Result<Credential> {
    Ok(Credential {
        account_id: row.try_get("account_id")?,
        provider: row.try_get("provider")?,
        sealed: row.try_get("sealed")?,
        generation: row.try_get("generation")?,
        expires_at: row.try_get("expires_at")?,
    })
}

#[derive(Clone)]
pub struct PgInferenceAccess {
    pub(super) ordinary: PgPool,
}

#[derive(Clone)]
pub struct PgOAuth {
    pub(super) ordinary: PgPool,
}

impl PgInferenceAccess {
    pub async fn inference_material(
        &self,
        account: core_types::AccountId,
        plan: &gateway::chat::Plan,
        generation: i64,
        provider: &str,
    ) -> Result<(i64, Vec<u8>, Egress, serde_json::Value)> {
        let invocation = plan.invocation();
        let (root, sealed, proxy, groups, headers, cost, factor, margin): (_, _, _, _, _, String, Option<String>, i32)=sqlx::query_as(
            "SELECT auth.account_id,auth.sealed,owner.proxy_name,ARRAY(SELECT group_id FROM account_groups WHERE account_id=a.id),owner.header_overrides,owner.cost_multiplier::text,coalesce((SELECT price_factor FROM quotes WHERE id=$9),m.price_factor,1)::text,g.min_margin_bps+g.buffer_bps
            FROM inference_routes a JOIN accounts owner ON owner.id=a.id
            JOIN account_authorizations auth ON auth.account_id=coalesce(owner.parent_id,owner.id)
            JOIN grants k ON k.group_id=a.group_id
            JOIN users u ON u.id=k.user_id AND u.enabled
            JOIN memberships m ON m.user_id=u.id AND m.group_id=k.group_id
            JOIN groups g ON g.id=m.group_id
            JOIN operator_settings cfg ON cfg.section='gateway' AND cfg.enabled
            WHERE a.id=$1 AND a.group_id=$2 AND a.generation=$3 AND a.provider=$4 AND a.model=$8

              AND k.id=$5 AND k.revision=$6 AND k.active AND k.user_id=$7
              AND (k.expires_at IS NULL OR k.expires_at>now())",
        )
        .bind(account.get())
        .bind(invocation.group.get())
        .bind(generation)
        .bind(provider)
        .bind(invocation.grant.get())
        .bind(invocation.revision)
        .bind(invocation.user.get())
        .bind(&plan.route().model).bind(invocation.id.get())
        .fetch_optional(&self.ordinary)
        .await?
        .ok_or(Error::Stale)?;
        if !catalog::supports_margin(&cost, factor.as_deref(), margin)? {
            return Err(Error::Stale);
        }
        Ok((root, sealed, Egress { proxy, groups }, headers))
    }
}

impl PgOAuth {
    pub async fn start_flow(&self, state: &[u8], browser: &[u8], flow: PendingFlow) -> Result<()> {
        sqlx::query("INSERT INTO authorization_flows(state_digest,browser_digest,provider,verifier,session_digest,account_id,register,return_path)
            VALUES($1,$2,$3,$4,$5,$6,$7,$8)")
            .bind(state).bind(browser).bind(flow.provider).bind(flow.verifier).bind(flow.session_digest)
            .bind(flow.account_id).bind(flow.register).bind(flow.return_path).execute(&self.ordinary).await?;
        Ok(())
    }

    // Commit the consume before any network call. A failed exchange needs a fresh flow.
    pub async fn take_flow(
        &self,
        state: &[u8],
        browser: &[u8],
        provider: &str,
    ) -> Result<PendingFlow> {
        let (provider,verifier,session_digest,account_id,register,return_path)=sqlx::query_as("DELETE FROM authorization_flows
            WHERE state_digest=$1 AND browser_digest=$2 AND provider=$3 AND expires_at>clock_timestamp()
            RETURNING provider,verifier,session_digest,account_id,register,return_path")
            .bind(state).bind(browser).bind(provider)
            .fetch_optional(&self.ordinary).await?.ok_or(Error::Authentication)?;
        Ok(PendingFlow {
            provider,
            verifier,
            session_digest,
            account_id,
            register,
            return_path,
        })
    }

    async fn sync_organization(
        tx: &mut Tx<'_>,
        issuer: &str,
        subject: &str,
        organization: Option<(String, serde_json::Value)>,
    ) -> Result<()> {
        if let Some((corp, attributes)) = organization {
            sqlx::query("INSERT INTO organization_identities(issuer,subject,organization,attributes) VALUES($1,$2,$3,$4)
                ON CONFLICT(issuer,subject) DO UPDATE SET attributes=$4,synced_at=now()
                WHERE organization_identities.organization=$3 RETURNING issuer")
                .bind(issuer).bind(subject).bind(corp).bind(attributes).fetch_optional(&mut **tx).await?.ok_or(Error::Forbidden)?;
        }
        Ok(())
    }

    pub async fn external_login(
        &self,
        issuer: &str,
        subject: &str,
        action: application::registration::ExternalLogin,
        display: Option<String>,
        organization: Option<(String, serde_json::Value)>,
    ) -> Result<(i64, i64, i64)> {
        let mut tx = self.ordinary.begin().await?;
        let row = sqlx::query_as(
            "SELECT u.id,u.revision,u.password_generation FROM external_identities e JOIN users u ON u.id=e.user_id
            WHERE issuer=$1 AND subject=$2 AND u.enabled FOR SHARE OF e,u",
        )
        .bind(issuer)
        .bind(subject)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(existing) = row {
            Self::sync_organization(&mut tx, issuer, subject, organization).await?;
            tx.commit().await?;
            return Ok(existing);
        }
        let group = action.provision()?;
        // No matching on name or email. An empty verifier cannot pass Argon2 verification.
        let (user,generation):(i64,i64) = sqlx::query_as(
            "WITH n AS (SELECT nextval('entity_id') id)
            INSERT INTO users(id,name,verifier,display_name) SELECT id,'external-'||id,'',$1 FROM n RETURNING id,password_generation",
        ).bind(display)
        .fetch_one(&mut *tx)
        .await?;
        identity::provision_user(&mut tx, user).await?;
        if let Some(group) = group {
            sqlx::query("INSERT INTO memberships(user_id,group_id) VALUES($1,$2)")
                .bind(user)
                .bind(group)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("INSERT INTO external_identities VALUES($1,$2,$3)")
            .bind(issuer)
            .bind(subject)
            .bind(user)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO audit(actor,action,subject) VALUES($1,'external_register',$1)")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        Self::sync_organization(&mut tx, issuer, subject, organization).await?;
        tx.commit().await?;
        Ok((user, 1, generation))
    }

    pub async fn bind_identity(
        &self,
        session: &[u8],
        issuer: &str,
        subject: &str,
        group: Option<i64>,
        organization: Option<(String, serde_json::Value)>,
    ) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        let user:i64=sqlx::query_scalar("INSERT INTO external_identities
            SELECT $2,$3,u.id FROM sessions s JOIN users u ON u.id=s.user_id
            WHERE s.digest=$1 AND s.expires_at>clock_timestamp() AND u.enabled AND u.revision=s.revision
            FOR SHARE OF s,u RETURNING user_id")
            .bind(session).bind(issuer).bind(subject).fetch_optional(&mut *tx).await?.ok_or(Error::Authentication)?;
        if let Some(group) = group {
            sqlx::query("WITH benefit AS (
                INSERT INTO first_identity_grants VALUES($1,$2) ON CONFLICT DO NOTHING RETURNING *
            ) INSERT INTO memberships(user_id,group_id) SELECT * FROM benefit ON CONFLICT DO NOTHING")
                .bind(user).bind(group).execute(&mut *tx).await?;
        }
        sqlx::query("INSERT INTO audit(actor,action,subject) VALUES($1,'external_bind',$1)")
            .bind(user)
            .execute(&mut *tx)
            .await?;
        Self::sync_organization(&mut tx, issuer, subject, organization).await?;
        tx.commit().await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgAccountBindings {
    pub(super) ordinary: PgPool,
}

/// Both rotating material in place and establishing a new binding invalidate
/// observations of the previous generation, including pauses on shadow accounts.
pub(super) async fn record_binding_change(tx: &mut Tx<'_>, actor: i64, account: i64) -> Result<()> {
    sqlx::query("DELETE FROM probe_samples WHERE account_id=$1")
        .bind(account)
        .execute(&mut **tx)
        .await?;
    sqlx::query("DELETE FROM model_pauses WHERE account_id=$1 OR account_id IN(SELECT id FROM accounts WHERE parent_id=$1)")
            .bind(account)
            .execute(&mut **tx)
            .await?;
    sqlx::query("INSERT INTO audit(actor,action,subject) VALUES($1,'account_authorize',$2)")
        .bind(actor)
        .bind(account)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

impl PgAccountBindings {
    pub async fn authorize_account(
        &self,
        session: &[u8],
        platform: &str,
        account: core_types::AccountId,
        provider: &str,
        sealed: &[u8],
        expires: Time,
    ) -> Result<()> {
        let mut tx = self.ordinary.begin().await?;
        let actor:i64=sqlx::query_scalar("SELECT u.id FROM sessions s JOIN users u ON u.id=s.user_id
            JOIN accounts a ON a.id=$2 WHERE s.digest=$1 AND u.enabled AND u.admin AND u.revision=s.revision
            AND s.expires_at>clock_timestamp() AND a.platform=$3 AND a.parent_id IS NULL AND a.enabled FOR SHARE")
            .bind(session).bind(account.get()).bind(platform).fetch_optional(&mut *tx).await?.ok_or(Error::Forbidden)?;
        sqlx::query("INSERT INTO account_authorizations(account_id,provider,sealed,expires_at) VALUES($1,$2,$3,$4)
            ON CONFLICT(account_id) DO UPDATE SET provider=$2,sealed=$3,expires_at=$4,
            binding_id=excluded.binding_id,generation=nextval('entity_id'),leased_until=NULL,checked_at=NULL,health='unknown',next_check=now(),proposed_models=NULL,sampled_models_at=NULL")
            .bind(account.get()).bind(provider).bind(sealed).bind(expires).execute(&mut *tx).await?;
        if platform == "grok" {
            sqlx::query("INSERT INTO grok_access(account_id,authorization_generation) SELECT account_id,generation FROM account_authorizations WHERE account_id=$1
                ON CONFLICT(account_id) DO UPDATE SET authorization_generation=excluded.authorization_generation,media=false,team=NULL,free_calls=NULL,reset_at=clock_timestamp()")
                .bind(account.get()).execute(&mut *tx).await?;
        }
        record_binding_change(&mut tx, actor, account.get()).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn revoke_authorization(
        &self,
        actor: core_types::UserId,
        revision: i64,
        account: core_types::AccountId,
    ) -> Result<()> {
        sqlx::query("WITH removed AS (DELETE FROM account_authorizations WHERE account_id=$3 AND EXISTS(
            SELECT FROM users WHERE id=$1 AND revision=$2 AND enabled AND admin) RETURNING account_id)
            INSERT INTO audit(actor,action,subject) SELECT $1,'account_disconnect',account_id FROM removed RETURNING id")
            .bind(actor.get()).bind(revision).bind(account.get()).fetch_one(&self.ordinary).await?;
        Ok(())
    }
}

impl PgAccountReports {
    pub async fn authorization_status(
        &self,
        account: core_types::AccountId,
    ) -> Result<(Status, Vec<ModelPause>)> {
        let (health,expires_at,checked_at) = sqlx::query_as(
            "SELECT CASE WHEN health='healthy' AND (expires_at<=now() OR next_check<=now()) THEN 'unknown' ELSE health END health,expires_at,checked_at FROM account_authorizations WHERE account_id=capacity_owner($1)",
        )
        .bind(account.get())
        .fetch_one(&self.ordinary)
        .await?;
        let pauses = sqlx::query_as(
            "SELECT model,reason,retry_at FROM model_pauses WHERE account_id=$1
            AND (retry_at IS NULL OR retry_at>now()) ORDER BY model",
        )
        .bind(account.get())
        .fetch_all(&self.ordinary)
        .await?;
        Ok((
            Status {
                health,
                expires_at,
                checked_at,
            },
            pauses
                .into_iter()
                .map(|(model, reason, retry_at)| ModelPause {
                    model,
                    reason,
                    retry_at,
                })
                .collect(),
        ))
    }
}

impl PgAccountChecks {
    pub async fn pause_models(
        &self,
        account: i64,
        generation: i64,
        models: &[String],
        pause: Pause,
    ) -> Result<()> {
        let (reason, seconds) = match pause {
            Pause::Permission => ("permission", None),
            Pause::Limited(seconds) => ("limited", Some(seconds)),
            Pause::Unavailable(seconds) => ("unavailable", Some(seconds)),
        };
        // Lock the grant before recording the failure. A late result cannot
        // disable a successor or shorten a longer concurrent exclusion.
        sqlx::query("INSERT INTO model_pauses(account_id,model,reason,retry_at)
            SELECT CASE WHEN h.account_id=capacity_owner($1) THEN $1 ELSE h.account_id END,alias,$4,now()+make_interval(secs=>$5)
            FROM account_authorizations h CROSS JOIN unnest($3::text[]) AS names(alias) WHERE EXISTS (
                SELECT FROM account_authorizations src WHERE src.account_id=capacity_owner($1) AND src.generation=$2)
            AND (h.account_id=capacity_owner($1) OR ($4='limited' AND EXISTS (
                SELECT FROM grok_access a JOIN grok_access b ON b.team=a.team
                WHERE a.account_id=capacity_owner($1) AND a.authorization_generation=$2 AND b.account_id=h.account_id AND b.authorization_generation=h.generation)))
            ORDER BY h.account_id,alias FOR UPDATE OF h
            ON CONFLICT(account_id,model) DO UPDATE SET reason=excluded.reason,retry_at=excluded.retry_at
            WHERE model_pauses.retry_at IS NOT NULL
              AND (excluded.retry_at IS NULL OR excluded.retry_at>model_pauses.retry_at)")
            .bind(account).bind(generation).bind(models).bind(reason).bind(seconds.map(f64::from))
            .execute(&self.renewal).await?;
        Ok(())
    }

    pub async fn recheck_authorization(&self, account: i64, generation: i64) -> Result<()> {
        sqlx::query(
            "UPDATE account_authorizations SET health='unknown',next_check=now()
            WHERE account_id=capacity_owner($1) AND generation=$2 AND leased_until IS NULL",
        )
        .bind(account)
        .bind(generation)
        .execute(&self.renewal)
        .await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgAccountChecks {
    pub(super) renewal: PgPool,
}

impl PgAccountChecks {
    pub async fn due_authorizations(&self) -> Result<Vec<core_types::AccountId>> {
        sqlx::query("DELETE FROM authorization_flows WHERE expires_at<=now()")
            .execute(&self.renewal)
            .await?;
        sqlx::query_scalar::<_, i64>(
            "SELECT account_id FROM account_authorizations JOIN accounts ON id=account_id
            WHERE enabled AND next_check<=now() AND (leased_until IS NULL OR leased_until<=now())
            ORDER BY next_check LIMIT 32",
        )
        .fetch_all(&self.renewal)
        .await?
        .into_iter()
        .map(|id| Ok(id.try_into()?))
        .collect()
    }

    // A new lease consumes a unique generation, even across disconnect and reconnect.
    pub async fn claim_authorization(
        &self,
        account: core_types::AccountId,
        scheduled: bool,
    ) -> Result<Credential> {
        sqlx::query(
            "UPDATE account_authorizations SET generation=nextval('entity_id'),
            leased_until=clock_timestamp()+interval '45 seconds'
            WHERE account_id=$1 AND (NOT $2 OR next_check<=clock_timestamp()) AND EXISTS(SELECT FROM accounts WHERE id=$1 AND enabled) AND (leased_until IS NULL OR leased_until<=clock_timestamp())
            RETURNING account_id,provider,sealed,generation,expires_at",
        )
        .bind(account.get())
        .bind(scheduled)
        .try_map(|row| credential(&row))
        .fetch_optional(&self.renewal)
        .await?
        .ok_or(Error::Conflict)
    }

    // A rotating refresh value can be invalidated by the exchange itself.
    // Commit it before the independent resource probe, retaining the same lease.
    pub async fn save_rotation(&self, auth: &Credential) -> Result<()> {
        sqlx::query("UPDATE account_authorizations SET sealed=$3,expires_at=$4,health='unknown',
            next_check=now() WHERE account_id=$1 AND generation=$2 AND leased_until>clock_timestamp()
            AND EXISTS(SELECT FROM accounts WHERE id=$1 AND enabled)
            RETURNING account_id")
            .bind(auth.account_id).bind(auth.generation).bind(&auth.sealed).bind(auth.expires_at)
            .fetch_optional(&self.renewal).await?.ok_or(Error::Stale)?;
        Ok(())
    }

    pub async fn complete_check(
        &self,
        auth: &Credential,
        health: pool::resources::checks::Health,
        sample: Observation<'_>,
    ) -> Result<Time> {
        use pool::resources::checks::{self as policy, Schedule};
        let schedule = health.schedule();
        let mut tx = self.renewal.begin().await?;
        let at:Time=sqlx::query_scalar("UPDATE account_authorizations SET health=$3,
            proposed_models=coalesce($4,proposed_models),sampled_models_at=CASE WHEN $4::text[] IS NULL THEN sampled_models_at ELSE clock_timestamp() END,
            checked_at=clock_timestamp(),leased_until=NULL,next_check=CASE
            WHEN $5 THEN 'infinity'::timestamptz
            WHEN $6 THEN greatest(now()+make_interval(secs=>$7),least(expires_at-make_interval(secs=>$8),now()+make_interval(secs=>coalesce((SELECT probe_seconds FROM accounts WHERE id=$1),$9))))
            ELSE now()+make_interval(secs=>$10) END
            WHERE account_id=$1 AND generation=$2 AND leased_until>clock_timestamp()
            AND EXISTS(SELECT FROM accounts WHERE id=$1 AND enabled) RETURNING checked_at")
            .bind(auth.account_id).bind(auth.generation).bind(health.name()).bind(sample.models)
            .bind(matches!(schedule, Schedule::Stop)).bind(matches!(schedule, Schedule::BeforeExpiry))
            .bind(f64::from(policy::MIN_CHECK_SECONDS)).bind(policy::ROTATION_LEAD_SECONDS as f64)
            .bind(policy::DEFAULT_CHECK_SECONDS).bind(f64::from(policy::FAILURE_RECHECK_SECONDS))
            .fetch_optional(&mut *tx).await?.ok_or(Error::Stale)?;
        sqlx::query("INSERT INTO probe_samples(account_id,sampled_at,origin,status,duration_ms,proxy_name,directory_status,quota_source,remaining,resets_at,quota_unit,quota_value)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)")
            .bind(auth.account_id).bind(at).bind(sample.origin).bind(sample.status).bind(sample.duration_ms).bind(sample.proxy)
            .bind(sample.directory).bind(sample.quota_source).bind(sample.quota.map(|q|q.0)).bind(sample.quota.and_then(|q|q.1)).bind(sample.native.map(|q|q.0)).bind(sample.native.map(|q|q.1))
            .execute(&mut *tx).await?;
        tx.commit().await?;
        Ok(at)
    }
}

impl application::members::Identities for PgOAuth {
    async fn identity_issuers(
        &self,
        user: i64,
    ) -> std::result::Result<Vec<String>, application::write::Failure> {
        Ok(
            sqlx::query_scalar("SELECT issuer FROM external_identities WHERE user_id=$1")
                .bind(user)
                .fetch_all(&self.ordinary)
                .await
                .map_err(Error::from)?,
        )
    }
}
