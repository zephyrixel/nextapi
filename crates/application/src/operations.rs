use crate::write::{AuthenticatedWrite, Failure, WriteMeta};
use access::Actor;
use chrono::{DateTime, Utc};
use core_types::{GrantId, GroupId, UserId};
use std::future::Future;

type Time = DateTime<Utc>;

pub struct OpsPolicy {
    pub revision: i64,
    pub passive: bool,
    pub active: bool,
    pub retention_days: i32,
    pub slow_ms: i32,
    pub hidden_models: Vec<String>,
}

pub struct TrafficBucket {
    pub bucket: String,
    pub dimension: String,
    pub requests: i64,
    pub errors: i64,
    pub units: String,
    pub billed: String,
    pub max_ms: i64,
}

pub struct TrafficFilter {
    pub start: Time,
    pub end: Time,
    pub source: String,
    pub dimension: String,
    pub interval: String,
    pub group: Option<GroupId>,
    pub users: Vec<UserId>,
    pub grants: Vec<GrantId>,
    pub raw: bool,
}

pub struct Cleanup {
    pub id: i64,
    pub cutoff: String,
    pub status: String,
    pub removed: i64,
    pub created_at: String,
}

pub struct CleanupPreview {
    pub buckets: i64,
    pub probes: i64,
    pub errors: i64,
}

pub struct ProbeTemplate {
    pub id: i64,
    pub name: String,
    pub seconds: i32,
    pub revision: i64,
    pub references: Vec<i64>,
}

pub enum TemplateChange {
    Create {
        name: String,
        seconds: i32,
    },
    Update {
        id: i64,
        revision: i64,
        name: String,
        seconds: i32,
    },
    Remove {
        id: i64,
        revision: i64,
    },
}

impl TemplateChange {
    pub fn new(
        existing: Option<(i64, i64)>,
        remove: bool,
        name: Option<String>,
        seconds: i32,
    ) -> Result<Self, Failure> {
        match (existing, remove, name) {
            (None, false, Some(name)) => Ok(Self::Create { name, seconds }),
            (Some((id, revision)), false, Some(name)) => Ok(Self::Update {
                id,
                revision,
                name,
                seconds,
            }),
            (Some((id, revision)), true, None) => Ok(Self::Remove { id, revision }),
            _ => Err(Failure::Invalid),
        }
    }

    pub fn target(&self) -> Option<i64> {
        match self {
            Self::Create { .. } => None,
            Self::Update { id, .. } | Self::Remove { id, .. } => Some(*id),
        }
    }
}

pub struct ProbeEffect {
    pub id: i64,
    pub revision: i64,
    pub seconds: Option<i32>,
    pub eligible: bool,
}

pub struct Preference {
    pub enabled: bool,
    pub hour_utc: i32,
}

impl Default for Preference {
    fn default() -> Self {
        Self {
            enabled: false,
            hour_utc: 8,
        }
    }
}

pub struct ReportDelivery {
    pub id: i64,
    pub kind: String,
    pub state: String,
    pub attempts: i32,
    pub created_at: String,
}

pub struct LogLevel {
    pub level: String,
    pub seconds: i32,
}

impl LogLevel {
    /// A write acknowledges the requested duration. A read reports the live countdown.
    pub fn requested(level: Option<&str>, seconds: i32) -> Result<Self, Failure> {
        match level {
            None => Ok(Self {
                level: "warn".into(),
                seconds: 0,
            }),
            Some(level) if (30..=3600).contains(&seconds) => Ok(Self {
                level: level.into(),
                seconds,
            }),
            Some(_) => Err(Failure::Invalid),
        }
    }
}

pub struct BackupStatus {
    pub online: bool,
    pub checked_at: Option<String>,
    pub request_id: Option<i64>,
    pub requested_at: Option<String>,
    pub phase: String,
    pub finished_at: Option<String>,
}

pub enum CleanupChange {
    Schedule(Time),
    Cancel(i64),
}

impl OpsPolicy {
    pub fn valid(&self) -> bool {
        self.hidden_models.len() <= 100
            && self
                .hidden_models
                .iter()
                .all(|model| !model.is_empty() && model.len() <= 128)
    }
}

impl TrafficFilter {
    pub fn access(&self, actor: &Actor) -> Result<(bool, bool), Failure> {
        let global = actor.require("analytics").is_ok();
        let scoped = !global && actor.require("batch").is_ok();
        if !matches!(self.source.as_str(), "active" | "passive")
            || !matches!(self.interval.as_str(), "minute" | "hour" | "day" | "total")
            || !matches!(
                self.dimension.as_str(),
                "model"
                    | "user"
                    | "grant"
                    | "account"
                    | "group"
                    | "latency"
                    | "error"
                    | "matrix"
                    | "summary"
            )
            || self.users.len() > 100
            || self.grants.len() > 100
            || self.start >= self.end
            || self.end - self.start > chrono::Duration::days(31)
        {
            return Err(Failure::Invalid);
        }
        if !global
            && (self.source == "active"
                || self.raw
                || self.dimension == "account"
                || (!scoped && (self.dimension == "user" || !self.users.is_empty())))
        {
            return Err(Failure::Forbidden);
        }
        Ok((global, scoped))
    }
}

pub fn validate_rebuild(from: Time, to: Time) -> Result<(), Failure> {
    if from >= to || to - from > chrono::Duration::days(1) {
        return Err(Failure::Invalid);
    }
    Ok(())
}

pub trait Settings: Clone + Send + Sync + 'static {
    fn log_level(&self) -> impl Future<Output = Result<LogLevel, Failure>> + Send;
    fn backup_status(&self) -> impl Future<Output = Result<BackupStatus, Failure>> + Send;
    fn ops_policy(&self) -> impl Future<Output = Result<OpsPolicy, Failure>> + Send;
    fn cleanup_preview(
        &self,
        cutoff: Time,
    ) -> impl Future<Output = Result<CleanupPreview, Failure>> + Send;
    fn cleanup_tasks(&self) -> impl Future<Output = Result<Vec<Cleanup>, Failure>> + Send;
}

pub trait SettingsCommands: Clone + Send + Sync + 'static {
    fn set_log(
        &self,
        write: AuthenticatedWrite,
        level: Option<&str>,
        seconds: i32,
    ) -> impl Future<Output = Result<(LogLevel, bool), Failure>> + Send;
    fn request_backup(
        &self,
        write: AuthenticatedWrite,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub trait Telemetry: Clone + Send + Sync + 'static {
    fn save_ops(
        &self,
        write: AuthenticatedWrite,
        expected: Option<i64>,
        policy: OpsPolicy,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
    fn rebuild_minutes(
        &self,
        write: AuthenticatedWrite,
        from: Time,
        to: Time,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
    fn clean_usage(
        &self,
        write: AuthenticatedWrite,
        change: CleanupChange,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}

pub fn report_scope(actor: &Actor) -> Result<&'static str, Failure> {
    if actor.require("operations").is_ok() {
        return Ok("operations");
    }
    actor
        .require("moderation")
        .map_err(|_| Failure::Forbidden)?;
    Ok("moderation")
}

pub trait ReportCommands: Clone + Send + Sync + 'static {
    fn change_report(
        &self,
        actor: &Actor,
        meta: WriteMeta,
        preference: Option<Preference>,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;

    fn replay_test_report(
        &self,
        actor: &Actor,
        meta: WriteMeta,
    ) -> impl Future<Output = Result<Option<i64>, Failure>> + Send;
}

/// Turning off mail must not hide a previously committed result.
pub async fn test_report(
    commands: &impl ReportCommands,
    actor: &Actor,
    meta: WriteMeta,
    configured: bool,
) -> Result<i64, Failure> {
    if configured {
        commands.change_report(actor, meta, None).await
    } else {
        actor
            .require("operations")
            .map_err(|_| Failure::Forbidden)?;
        commands
            .replay_test_report(actor, meta)
            .await?
            .ok_or(Failure::Denied)
    }
}

pub trait ProbeTemplates: Clone + Send + Sync + 'static {
    fn templates(&self) -> impl Future<Output = Result<Vec<ProbeTemplate>, Failure>> + Send;
    fn probe_impact(
        &self,
        accounts: &[i64],
    ) -> impl Future<Output = Result<Vec<ProbeEffect>, Failure>> + Send;
}

pub trait ProbeCommands: Clone + Send + Sync + 'static {
    fn save_template(
        &self,
        write: AuthenticatedWrite,
        change: TemplateChange,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
    fn apply_template(
        &self,
        write: AuthenticatedWrite,
        template: i64,
        expected: i64,
        targets: Vec<(i64, i64)>,
    ) -> impl Future<Output = Result<i64, Failure>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_edits_require_the_right_target_and_payload() {
        let name = || Some("synthetic probe".into());
        let existing = Some((7, 4));
        assert_eq!(
            TemplateChange::new(None, false, name(), 60)
                .unwrap()
                .target(),
            None
        );
        assert!(matches!(
            TemplateChange::new(existing, false, name(), 60),
            Ok(TemplateChange::Update {
                id: 7,
                revision: 4,
                ..
            })
        ));
        assert!(matches!(
            TemplateChange::new(existing, true, None, 0),
            Ok(TemplateChange::Remove { id: 7, revision: 4 })
        ));
        assert!(TemplateChange::new(None, true, None, 0).is_err());
        assert!(TemplateChange::new(existing, true, name(), 60).is_err());
        assert!(TemplateChange::new(existing, false, None, 60).is_err());
    }

    #[test]
    fn rebuild_has_a_positive_window_of_at_most_one_day() {
        let start = DateTime::UNIX_EPOCH;
        let day = chrono::Duration::days(1);
        assert_eq!(validate_rebuild(start, start + day), Ok(()));
        for end in [
            start - day,
            start,
            start + day + chrono::Duration::seconds(1),
        ] {
            assert_eq!(validate_rebuild(start, end), Err(Failure::Invalid));
        }
    }
}
