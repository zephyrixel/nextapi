use super::*;
use access::Actor;
use application::notifications::ReportMail;
use application::operations::{
    LogLevel, Preference, ProbeEffect, ProbeTemplate, ReportDelivery, TemplateChange,
};
use application::write::Failure;
use sqlx::{Row as _, postgres::PgRow};

fn read_probe_template(row: PgRow) -> sqlx::Result<ProbeTemplate> {
    Ok(ProbeTemplate {
        id: row.try_get("id")?,
        name: row.try_get("name")?,
        seconds: row.try_get("seconds")?,
        revision: row.try_get("revision")?,
        references: row.try_get("references")?,
    })
}

fn read_probe_effect(row: PgRow) -> sqlx::Result<ProbeEffect> {
    Ok(ProbeEffect {
        id: row.try_get("id")?,
        revision: row.try_get("revision")?,
        seconds: row.try_get("seconds")?,
        eligible: row.try_get("eligible")?,
    })
}

fn read_report_delivery(row: PgRow) -> sqlx::Result<ReportDelivery> {
    Ok(ReportDelivery {
        id: row.try_get("id")?,
        kind: row.try_get("kind")?,
        state: row.try_get("state")?,
        attempts: row.try_get("attempts")?,
        created_at: row.try_get("created_at")?,
    })
}

#[derive(Clone)]
pub struct PgOperations {
    pub(super) ordinary: PgPool,
}

impl application::operations::ProbeTemplates for PgOperations {
    async fn templates(&self) -> std::result::Result<Vec<ProbeTemplate>, Failure> {
        Ok(sqlx::query("SELECT id,name,seconds,revision,ARRAY(SELECT a.id FROM accounts a
         WHERE a.probe_template=t.id ORDER BY a.id) AS \"references\" FROM probe_templates t ORDER BY t.id")
            .try_map(read_probe_template)
            .fetch_all(&self.ordinary).await.map_err(Error::from)?)
    }
    async fn probe_impact(
        &self,
        accounts: &[i64],
    ) -> std::result::Result<Vec<ProbeEffect>, Failure> {
        Ok(sqlx::query("SELECT s.id,coalesce(a.revision,0) revision,a.probe_seconds seconds,
          au.account_id IS NOT NULL AND au.leased_until IS NULL eligible FROM unnest($1::bigint[]) s(id)
          LEFT JOIN accounts a USING(id) LEFT JOIN account_authorizations au ON au.account_id=s.id ORDER BY s.id")
          .bind(accounts)
            .try_map(read_probe_effect)
            .fetch_all(&self.ordinary).await.map_err(Error::from)?)
    }
}

impl PgOperations {
    pub async fn report_settings(self, actor: Actor) -> Result<(Preference, Vec<ReportDelivery>)> {
        application::operations::report_scope(&actor)?;
        let user = actor.id;
        let p = sqlx::query_as("SELECT enabled,hour_utc FROM report_preferences WHERE owner_id=$1")
            .bind(user)
            .fetch_optional(&self.ordinary)
            .await?
            .map(|(enabled, hour_utc)| Preference { enabled, hour_utc })
            .unwrap_or_default();
        let log=sqlx::query("SELECT id,kind,state,attempts,created_at::text FROM ops_mail m WHERE owner_id=$1 ORDER BY m.id DESC LIMIT 50")
           .bind(user)
            .try_map(read_report_delivery)
            .fetch_all(&self.ordinary).await?;
        Ok((p, log))
    }
    pub async fn schedule_reports(&self) -> Result<()> {
        sqlx::query("WITH due AS (SELECT r.owner_id,date_trunc('day',now(),'UTC') d FROM report_preferences r
            JOIN users u ON u.id=r.owner_id AND u.enabled AND (u.admin OR 'operations'=ANY(u.scopes))
            WHERE r.enabled AND r.hour_utc<=extract(hour FROM now() AT TIME ZONE 'UTC') AND NOT EXISTS (
             SELECT FROM ops_mail m WHERE m.owner_id=r.owner_id AND kind='daily' AND source=extract(epoch FROM date_trunc('day',now(),'UTC'))::bigint))
          INSERT INTO ops_mail(owner_id,kind,source,detail)
          SELECT owner_id,'daily',extract(epoch FROM d)::bigint,(SELECT format($1::text,
            coalesce(sum(requests),0),coalesce(sum(requests) FILTER(WHERE outcome<>'ok'),0)) FROM traffic_minutes
            WHERE bucket>=d-interval '1 day' AND bucket<d AND source='passive') FROM due ON CONFLICT DO NOTHING")
          .bind(application::notifications::PREVIOUS_DAY_REPORT).execute(&self.ordinary).await?;
        sqlx::query("SELECT notify_operators('slow',extract(epoch FROM bucket)::bigint,format($1::text,max(max_ms)))
          FROM traffic_minutes CROSS JOIN ops_policy WHERE bucket>=now()-interval '5 minutes' AND max_ms>=slow_ms GROUP BY bucket")
          .bind(application::notifications::PEAK_LATENCY_REPORT).execute(&self.ordinary).await?;
        Ok(())
    }
    pub async fn next_notice(&self) -> Result<Option<ReportMail>> {
        Ok(sqlx::query("WITH selected AS (SELECT m.id,u.verified_email recipient FROM ops_mail m
           JOIN report_preferences r USING(owner_id) JOIN users u ON u.id=r.owner_id
           WHERE m.state='waiting' AND m.next_attempt<=now() AND r.enabled AND u.enabled AND u.verified_email IS NOT NULL
           AND (u.admin OR (CASE WHEN m.kind='moderation' THEN 'moderation' ELSE 'operations' END)=ANY(u.scopes))
           ORDER BY m.next_attempt LIMIT 1 FOR UPDATE OF m SKIP LOCKED)
          UPDATE ops_mail m SET attempts=attempts+1,next_attempt=now()+make_interval(secs=>$1::integer)
          FROM selected s WHERE s.id=m.id RETURNING m.id,s.recipient,m.kind,m.detail,m.attempts")
          .bind(application::notifications::OPS_MAIL_LEASE_SECONDS).try_map(|row| Ok(ReportMail { id: row.try_get("id")?, recipient: row.try_get("recipient")?, kind: row.try_get("kind")?, detail: row.try_get("detail")?, attempts: row.try_get("attempts")? })).fetch_optional(&self.ordinary).await?)
    }
    pub async fn sent_notice(&self, notice: &ReportMail, ok: bool) -> Result<()> {
        sqlx::query(
            "UPDATE ops_mail SET state=$3
           WHERE id=$1 AND attempts=$2 AND state='waiting'",
        )
        .bind(notice.id)
        .bind(notice.attempts)
        .bind(application::notifications::delivery_state(
            ok,
            notice.attempts,
        ))
        .execute(&self.ordinary)
        .await?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct PgOperationCommands {
    pub(super) ordinary: PgPool,
}

impl application::operations::SettingsCommands for PgOperationCommands {
    async fn request_backup(&self, write: AuthenticatedWrite) -> std::result::Result<i64, Failure> {
        let cmd = Command::authenticated(write, "backup", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE backup_status SET request_id=$1,requested_at=now(),phase='queued',finished_at=NULL
                WHERE online AND phase NOT IN ('queued','running') RETURNING request_id")
                .bind(w.id).fetch_optional(&mut *w.tx).await.map_err(Error::from)?.ok_or(Error::Conflict)?;
        }
        w.commit().await.map_err(Into::into)
    }
    async fn set_log(
        &self,
        write: AuthenticatedWrite,
        level: Option<&str>,
        seconds: i32,
    ) -> std::result::Result<(LogLevel, bool), Failure> {
        let requested = LogLevel::requested(level, seconds)?;
        let cmd = Command::authenticated(write, command::OPERATIONS, None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE ops_policy SET log_level=$1,log_until=CASE WHEN $1::text IS NOT NULL THEN clock_timestamp()+make_interval(secs=>$2::int) END")
                .bind(level).bind(requested.seconds).execute(&mut *w.tx).await.map_err(Error::from)?;
        }
        let changed = w.fresh;
        w.commit().await?;
        Ok((requested, changed))
    }
}

impl application::operations::ProbeCommands for PgOperationCommands {
    async fn save_template(
        &self,
        write: AuthenticatedWrite,
        change: TemplateChange,
    ) -> std::result::Result<i64, Failure> {
        let cmd = Command::authenticated(write, "probe_template", change.target());
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            match change {
                TemplateChange::Create { name, seconds } => {
                    sqlx::query("INSERT INTO probe_templates(id,name,seconds) VALUES($1,$2,$3)")
                        .bind(w.id)
                        .bind(name)
                        .bind(seconds)
                        .execute(&mut *w.tx)
                        .await
                        .map_err(Error::from)?;
                }
                TemplateChange::Update {
                    revision,
                    name,
                    seconds,
                    ..
                } => {
                    sqlx::query("UPDATE probe_templates SET name=$2,seconds=$3,revision=revision+1 WHERE id=$1 AND revision=$4 RETURNING id")
                    .bind(w.id).bind(name).bind(seconds).bind(revision).fetch_optional(&mut *w.tx).await.map_err(Error::from)?.ok_or(Error::Stale)?;
                }
                TemplateChange::Remove { revision, .. } => {
                    sqlx::query(
                        "DELETE FROM probe_templates WHERE id=$1 AND revision=$2 AND NOT EXISTS
                    (SELECT FROM accounts WHERE probe_template=$1) RETURNING id",
                    )
                    .bind(w.id)
                    .bind(revision)
                    .fetch_optional(&mut *w.tx)
                    .await
                    .map_err(Error::from)?
                    .ok_or(Error::Conflict)?;
                }
            }
        }
        w.commit().await.map_err(Into::into)
    }
    async fn apply_template(
        &self,
        write: AuthenticatedWrite,
        template: i64,
        expected: i64,
        targets: Vec<(i64, i64)>,
    ) -> std::result::Result<i64, Failure> {
        let cmd = Command::authenticated(write, "apply_probe_template", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let seconds: i32 = sqlx::query_scalar(
                "SELECT seconds FROM probe_templates WHERE id=$1 AND revision=$2 FOR SHARE",
            )
            .bind(template)
            .bind(expected)
            .fetch_optional(&mut *w.tx)
            .await
            .map_err(Error::from)?
            .ok_or(Error::Stale)?;
            let (accounts, revisions): (Vec<_>, Vec<_>) = targets.into_iter().unzip();
            let updated=sqlx::query("WITH eligible AS MATERIALIZED (
              SELECT a.id FROM accounts a JOIN unnest($1::bigint[],$2::bigint[]) s(id,revision) USING(id,revision)
              JOIN account_authorizations au ON au.account_id=a.id WHERE au.leased_until IS NULL ORDER BY a.id FOR UPDATE OF a,au)
              UPDATE accounts SET revision=revision+1,probe_seconds=$3,probe_template=$4,probe_revision=$5 WHERE id IN (SELECT id FROM eligible)")
              .bind(&accounts).bind(revisions).bind(seconds).bind(template).bind(expected).execute(&mut *w.tx).await.map_err(Error::from)?;
            if updated.rows_affected() != accounts.len() as u64 {
                return Err(Failure::Stale);
            }
            sqlx::query("INSERT INTO audit(actor,action,subject) SELECT $1,'apply_probe',unnest($2::bigint[])")
             .bind(w.command.actor).bind(accounts).execute(&mut *w.tx).await.map_err(Error::from)?;
        }
        w.commit().await.map_err(Into::into)
    }
}

impl application::operations::ReportCommands for PgOperationCommands {
    async fn change_report(
        &self,
        actor: &Actor,
        meta: WriteMeta,
        preference: Option<Preference>,
    ) -> std::result::Result<i64, Failure> {
        let cmd = Command::by(
            meta,
            actor,
            if preference.is_some() {
                application::operations::report_scope(actor)?
            } else {
                command::OPERATIONS
            },
            None,
        );
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            if let Some(p) = preference {
                sqlx::query("INSERT INTO report_preferences(owner_id,enabled,hour_utc) SELECT id,$2,$3 FROM users
                 WHERE id=$1 AND (NOT $2 OR verified_email IS NOT NULL)
                 ON CONFLICT(owner_id) DO UPDATE SET enabled=$2,hour_utc=$3,changed_at=now() RETURNING owner_id")
                 .bind(w.command.actor).bind(p.enabled).bind(p.hour_utc).fetch_optional(&mut *w.tx).await.map_err(Error::from)?.ok_or(Error::Denied)?;
                if !p.enabled {
                    sqlx::query("UPDATE ops_mail SET state='cancelled' WHERE owner_id=$1 AND state='waiting'").bind(w.command.actor).execute(&mut *w.tx).await.map_err(Error::from)?;
                }
            } else {
                sqlx::query("INSERT INTO ops_mail(owner_id,kind,source,detail)
                 SELECT owner_id,'test',$2,'Notification test' FROM report_preferences WHERE owner_id=$1 AND enabled RETURNING id")
                 .bind(w.command.actor).bind(w.id).fetch_optional(&mut *w.tx).await.map_err(Error::from)?.ok_or(Error::Denied)?;
            }
        }
        w.commit().await.map_err(Into::into)
    }

    async fn replay_test_report(
        &self,
        actor: &Actor,
        meta: WriteMeta,
    ) -> std::result::Result<Option<i64>, Failure> {
        let command = Command::by(meta, actor, command::OPERATIONS, None);
        Ok(command::replay_admin(&self.ordinary, command).await?)
    }
}
