use super::*;
use access::Actor;
use application::write::Failure;
use super::command::PgOperationResults;
use application::operations::{BackupStatus, LogLevel, ProbeEffect, ProbeTemplate, ReportDelivery};
pub use application::operations::Preference;

#[derive(sqlx::FromRow)]
struct ProbeTemplateRow {
    id: i64,
    name: String,
    seconds: i32,
    revision: i64,
    references: Vec<i64>,
}

impl From<ProbeTemplateRow> for ProbeTemplate {
    fn from(row: ProbeTemplateRow) -> Self {
        Self {

            id: row.id,
            name: row.name,
            seconds: row.seconds,
            revision: row.revision,
            references: row.references,

        }
    }
}

#[derive(sqlx::FromRow)]
struct ProbeEffectRow {
    id: i64,
    revision: i64,
    seconds: Option<i32>,
    eligible: bool,
}

impl From<ProbeEffectRow> for ProbeEffect {
    fn from(row: ProbeEffectRow) -> Self {
        Self {

            id: row.id,
            revision: row.revision,
            seconds: row.seconds,
            eligible: row.eligible,

        }
    }
}

#[derive(sqlx::FromRow)]
struct PreferenceRow {
    enabled: bool,
    hour_utc: i32,
}

impl From<PreferenceRow> for Preference {
    fn from(row: PreferenceRow) -> Self {
        Self {

            enabled: row.enabled,
            hour_utc: row.hour_utc,

        }
    }
}

#[derive(sqlx::FromRow)]
struct ReportDeliveryRow {
    id: i64,
    kind: String,
    state: String,
    attempts: i32,
    created_at: String,
}

impl From<ReportDeliveryRow> for ReportDelivery {
    fn from(row: ReportDeliveryRow) -> Self {
        Self {

            id: row.id,
            kind: row.kind,
            state: row.state,
            attempts: row.attempts,
            created_at: row.created_at,

        }
    }
}

#[derive(sqlx::FromRow)]
struct LogLevelRow {
    level: String,
    seconds: i32,
}

impl From<LogLevelRow> for LogLevel {
    fn from(row: LogLevelRow) -> Self {
        Self {

            level: row.level,
            seconds: row.seconds,

        }
    }
}

#[derive(sqlx::FromRow)]
struct BackupStatusRow {
    online: bool,
    checked_at: Option<String>,
    request_id: Option<i64>,
    requested_at: Option<String>,
    phase: String,
    finished_at: Option<String>,
}

impl From<BackupStatusRow> for BackupStatus {
    fn from(row: BackupStatusRow) -> Self {
        Self {

            online: row.online,
            checked_at: row.checked_at,
            request_id: row.request_id,
            requested_at: row.requested_at,
            phase: row.phase,
            finished_at: row.finished_at,

        }
    }
}

#[derive(sqlx::FromRow)]
pub struct Notice {
    pub id: i64,
    pub recipient: String,
    pub kind: String,
    pub detail: String,
    pub attempts: i32,
}

#[derive(Clone)]
pub struct PgOperations {
    pub(super) ordinary: PgPool,
}

impl PgOperations {
    pub async fn backup_status(&self) -> Result<BackupStatus> {
        Ok(sqlx::query_as::<_, BackupStatusRow>(
            "SELECT coalesce(online,false) online,checked_at::text,request_id,
            requested_at::text,coalesce(phase,'idle') phase,finished_at::text
            FROM installation LEFT JOIN backup_status USING(singleton)",
        )
        .fetch_one(&self.ordinary)
        .await?.into())
    }

    pub async fn log_level(&self) -> Result<LogLevel> {
        Ok(sqlx::query_as::<_, LogLevelRow>("SELECT CASE WHEN log_until>clock_timestamp() THEN log_level ELSE 'warn' END level,
          greatest(0,ceil(extract(epoch FROM log_until-clock_timestamp())))::int seconds FROM ops_policy")
          .fetch_one(&self.ordinary).await?.into())
    }

    pub async fn templates(&self) -> Result<Vec<ProbeTemplate>> {
        Ok(sqlx::query_as::<_, ProbeTemplateRow>("SELECT id,name,seconds,revision,ARRAY(SELECT a.id FROM accounts a
         WHERE a.probe_template=t.id ORDER BY a.id) AS \"references\" FROM probe_templates t ORDER BY t.id")
         .fetch_all(&self.ordinary).await?.into_iter().map(Into::into).collect())
    }

    pub async fn probe_impact(&self, accounts: &[i64]) -> Result<Vec<ProbeEffect>> {
        Ok(sqlx::query_as::<_, ProbeEffectRow>("SELECT s.id,coalesce(a.revision,0) revision,a.probe_seconds seconds,
          au.account_id IS NOT NULL AND au.leased_until IS NULL eligible FROM unnest($1::bigint[]) s(id)
          LEFT JOIN accounts a USING(id) LEFT JOIN account_authorizations au ON au.account_id=s.id ORDER BY s.id")
          .bind(accounts).fetch_all(&self.ordinary).await?.into_iter().map(Into::into).collect())
    }

    pub async fn report_settings(&self, user: i64) -> Result<(Preference, Vec<ReportDelivery>)> {
        let p = sqlx::query_as::<_, PreferenceRow>("SELECT enabled,hour_utc FROM report_preferences WHERE owner_id=$1")
            .bind(user)
            .fetch_optional(&self.ordinary)
            .await?
            .map(Preference::from)
            .unwrap_or(Preference {
                enabled: false,
                hour_utc: 8,
            });
        let log=sqlx::query_as::<_, ReportDeliveryRow>("SELECT id,kind,state,attempts,created_at::text FROM ops_mail m WHERE owner_id=$1 ORDER BY m.id DESC LIMIT 50")
           .bind(user).fetch_all(&self.ordinary).await?;
        Ok((p, log.into_iter().map(Into::into).collect()))
    }
}

impl PgOperations {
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
    pub async fn next_notice(&self) -> Result<Option<Notice>> {
        Ok(sqlx::query_as("WITH selected AS (SELECT m.id,u.verified_email recipient FROM ops_mail m
           JOIN report_preferences r USING(owner_id) JOIN users u ON u.id=r.owner_id
           WHERE m.state='waiting' AND m.next_attempt<=now() AND r.enabled AND u.enabled AND u.verified_email IS NOT NULL
           AND (u.admin OR (CASE WHEN m.kind='moderation' THEN 'moderation' ELSE 'operations' END)=ANY(u.scopes))
           ORDER BY m.next_attempt LIMIT 1 FOR UPDATE OF m SKIP LOCKED)
          UPDATE ops_mail m SET attempts=attempts+1,next_attempt=now()+make_interval(secs=>$1::integer)
          FROM selected s WHERE s.id=m.id RETURNING m.id,s.recipient,m.kind,m.detail,m.attempts")
          .bind(application::notifications::OPS_MAIL_LEASE_SECONDS).fetch_optional(&self.ordinary).await?)
    }
    pub async fn sent_notice(&self, notice: &Notice, ok: bool) -> Result<()> {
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

impl PgOperationCommands {
    pub async fn request_backup(&self, write: AuthenticatedWrite) -> Result<i64> {
        let cmd = Command::authenticated(write, "backup", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE backup_status SET request_id=$1,requested_at=now(),phase='queued',finished_at=NULL
                WHERE online AND phase NOT IN ('queued','running') RETURNING request_id")
                .bind(w.id).fetch_optional(&mut *w.tx).await?.ok_or(Error::Conflict)?;
        }
        w.commit().await
    }

    pub async fn set_log(
        &self,
        write: AuthenticatedWrite,
        level: Option<&str>,
        seconds: i32,
    ) -> Result<bool> {
        let cmd = Command::authenticated(write, command::OPERATIONS, None);
        if level.is_some() && !(30..=3600).contains(&seconds) {
            return Err(Error::Invalid);
        }
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            sqlx::query("UPDATE ops_policy SET log_level=$1,log_until=CASE WHEN $1::text IS NOT NULL THEN clock_timestamp()+make_interval(secs=>$2::int) END")
                .bind(level).bind(seconds).execute(&mut *w.tx).await?;
        }
        let changed = w.fresh;
        w.commit().await?;
        Ok(changed)
    }

    pub async fn save_template(
        &self,
        write: AuthenticatedWrite,
        existing: Option<(i64, i64)>,
        name: Option<String>,
        seconds: i32,
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "probe_template", existing.map(|(id, _)| id));
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            match (name, existing) {
                (Some(name), None) => {
                    sqlx::query("INSERT INTO probe_templates(id,name,seconds) VALUES($1,$2,$3)")
                        .bind(w.id)
                        .bind(name)
                        .bind(seconds)
                        .execute(&mut *w.tx)
                        .await?;
                }
                (Some(name), Some((_, v))) => {
                    sqlx::query("UPDATE probe_templates SET name=$2,seconds=$3,revision=revision+1 WHERE id=$1 AND revision=$4 RETURNING id")
                    .bind(w.id).bind(name).bind(seconds).bind(v).fetch_optional(&mut *w.tx).await?.ok_or(Error::Stale)?;
                }
                (None, Some((_, v))) => {
                    sqlx::query(
                        "DELETE FROM probe_templates WHERE id=$1 AND revision=$2 AND NOT EXISTS
                    (SELECT FROM accounts WHERE probe_template=$1) RETURNING id",
                    )
                    .bind(w.id)
                    .bind(v)
                    .fetch_optional(&mut *w.tx)
                    .await?
                    .ok_or(Error::Conflict)?;
                }
                _ => return Err(Error::Invalid),
            }
        }
        w.commit().await
    }

    pub async fn apply_template(
        &self,
        write: AuthenticatedWrite,
        template: i64,
        expected: i64,
        accounts: &[i64],
        revisions: &[i64],
    ) -> Result<i64> {
        let cmd = Command::authenticated(write, "apply_probe_template", None);
        let mut w = command::begin_admin(&self.ordinary, cmd).await?;
        if w.fresh {
            let seconds: i32 = sqlx::query_scalar(
                "SELECT seconds FROM probe_templates WHERE id=$1 AND revision=$2 FOR SHARE",
            )
            .bind(template)
            .bind(expected)
            .fetch_optional(&mut *w.tx)
            .await?
            .ok_or(Error::Stale)?;
            let updated=sqlx::query("WITH eligible AS MATERIALIZED (
              SELECT a.id FROM accounts a JOIN unnest($1::bigint[],$2::bigint[]) s(id,revision) USING(id,revision)
              JOIN account_authorizations au ON au.account_id=a.id WHERE au.leased_until IS NULL ORDER BY a.id FOR UPDATE OF a,au)
              UPDATE accounts SET revision=revision+1,probe_seconds=$3,probe_template=$4,probe_revision=$5 WHERE id IN (SELECT id FROM eligible)")
              .bind(accounts).bind(revisions).bind(seconds).bind(template).bind(expected).execute(&mut *w.tx).await?;
            if updated.rows_affected() != accounts.len() as u64 {
                return Err(Error::Stale);
            }
            sqlx::query("INSERT INTO audit(actor,action,subject) SELECT $1,'apply_probe',unnest($2::bigint[])")
             .bind(w.command.actor).bind(accounts).execute(&mut *w.tx).await?;
        }
        w.commit().await
    }

    pub async fn change_report(
        &self,
        actor: &access::Actor,
        meta: WriteMeta,
        preference: Option<Preference>,
    ) -> Result<i64> {
        let cmd = Command::by(
            meta,
            actor,
            if preference.is_some() && actor.require("operations").is_err() {
                "moderation"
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
                 .bind(w.command.actor).bind(p.enabled).bind(p.hour_utc).fetch_optional(&mut *w.tx).await?.ok_or(Error::Denied)?;
                if !p.enabled {
                    sqlx::query("UPDATE ops_mail SET state='cancelled' WHERE owner_id=$1 AND state='waiting'").bind(w.command.actor).execute(&mut *w.tx).await?;
                }
            } else {
                sqlx::query("INSERT INTO ops_mail(owner_id,kind,source,detail)
                 SELECT owner_id,'test',$2,'Notification test' FROM report_preferences WHERE owner_id=$1 AND enabled RETURNING id")
                 .bind(w.command.actor).bind(w.id).fetch_optional(&mut *w.tx).await?.ok_or(Error::Denied)?;
            }
        }
        w.commit().await
    }
}

impl application::operations::SettingsCommands for PgOperationCommands {
    async fn set_log(&self, write: AuthenticatedWrite, level: Option<&str>, seconds: i32) -> std::result::Result<bool, Failure> {
        Ok(PgOperationCommands::set_log(self, write, level, seconds).await?)
    }

    async fn request_backup(&self, write: AuthenticatedWrite) -> std::result::Result<i64, Failure> {
        Ok(PgOperationCommands::request_backup(self, write).await?)
    }
}

impl application::operations::Reports for PgOperations {
    async fn report_settings(&self, user: i64) -> std::result::Result<(Preference, Vec<ReportDelivery>), Failure> {
        Ok(PgOperations::report_settings(self, user).await?)
    }
}

impl application::operations::ReportCommands for PgOperationCommands {
    async fn change_report(&self, actor: &Actor, meta: WriteMeta, preference: Option<Preference>) -> std::result::Result<i64, Failure> {
        Ok(PgOperationCommands::change_report(self, actor, meta, preference).await?)
    }
}

impl application::operations::ReportResults for super::command::PgOperationResults {
    async fn replay_test_report(&self, actor: &Actor, meta: WriteMeta) -> std::result::Result<Option<i64>, Failure> {
        Ok(PgOperationResults::replay_test_report(self, actor, meta).await?)
    }
}

impl application::operations::ProbeTemplates for PgOperations {
    async fn templates(&self) -> std::result::Result<Vec<ProbeTemplate>, Failure> {
        Ok(PgOperations::templates(self).await?)
    }

    async fn probe_impact(&self, accounts: &[i64]) -> std::result::Result<Vec<ProbeEffect>, Failure> {
        Ok(PgOperations::probe_impact(self, accounts).await?)
    }
}

impl application::operations::ProbeCommands for PgOperationCommands {
    async fn save_template(&self, write: AuthenticatedWrite, existing: Option<(i64, i64)>, name: Option<String>, seconds: i32) -> std::result::Result<i64, Failure> {
        Ok(PgOperationCommands::save_template(self, write, existing, name, seconds).await?)
    }

    async fn apply_template(&self, write: AuthenticatedWrite, template: i64, expected: i64, accounts: &[i64], revisions: &[i64]) -> std::result::Result<i64, Failure> {
        Ok(PgOperationCommands::apply_template(self, write, template, expected, accounts, revisions).await?)
    }
}
