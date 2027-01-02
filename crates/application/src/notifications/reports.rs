use crate::write::Failure;
use access::Actor;
use chrono::{DateTime, TimeDelta, Timelike, Utc};

pub const LEASE_SECONDS: i32 = 120;
pub const SLOW_WINDOW_MINUTES: i32 = 5;

const OPERATIONS: &str = "operations";
const MODERATION: &str = "moderation";

pub fn preference_scope(actor: &Actor) -> Result<&'static str, Failure> {
    [OPERATIONS, MODERATION]
        .into_iter()
        .find(|scope| actor.require(scope).is_ok())
        .ok_or(Failure::Forbidden)
}

#[derive(Clone, Copy)]
pub struct Report {
    pub kind: &'static str,
    pub scope: &'static str,
    pub summary: &'static str,
}

pub const DAILY: Report = Report {
    kind: "daily",
    scope: OPERATIONS,
    summary: "Previous UTC day, %s requests, %s errors",
};
pub const SLOW: Report = Report {
    kind: "slow",
    scope: OPERATIONS,
    summary: "Peak latency %s ms",
};
pub const REVIEW: Report = Report {
    kind: "moderation",
    scope: MODERATION,
    summary: "Moderation event %s",
};
pub const TEST: Report = Report {
    kind: "test",
    scope: OPERATIONS,
    summary: "Notification test",
};

/// Only known kinds can be claimed, including failure alerts queued by the database.
pub const AUDIENCES: [(&str, &str); 5] = [
    (DAILY.kind, DAILY.scope),
    (SLOW.kind, SLOW.scope),
    (REVIEW.kind, REVIEW.scope),
    (TEST.kind, TEST.scope),
    ("failure", OPERATIONS),
];

pub struct DailyWindow {
    pub from: DateTime<Utc>,
    pub until: DateTime<Utc>,
    pub hour_utc: i32,
}

impl DailyWindow {
    pub fn at(now: DateTime<Utc>) -> Self {
        let until = super::day_start(now);
        Self {
            from: until - TimeDelta::days(1),
            until,
            hour_utc: now.hour() as i32,
        }
    }
}

pub struct ReportMail {
    pub id: i64,
    pub recipient: String,
    pub kind: String,
    pub detail: String,
    pub attempts: i32,
}

impl ReportMail {
    pub fn subject(&self) -> String {
        format!("NextAPI · {}", self.kind)
    }

    pub fn outcome(&self, delivered: bool) -> &'static str {
        if delivered {
            "sent"
        } else if self.attempts >= 5 {
            "failed"
        } else {
            "waiting"
        }
    }
}
