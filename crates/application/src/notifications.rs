pub const OPS_MAIL_LEASE_SECONDS: i32 = 120;
pub const SUBSCRIPTION_NOTICE_DAYS: i32 = 3;
pub const QUOTA_LOW_REMAINING: i32 = 10;

pub fn delivery_state(delivered: bool, attempts: i32) -> &'static str {
    if delivered {
        "sent"
    } else if attempts >= 5 {
        "failed"
    } else {
        "waiting"
    }
}

pub const PREVIOUS_DAY_REPORT: &str = "Previous UTC day, %s requests, %s errors";
pub const PEAK_LATENCY_REPORT: &str = "Peak latency %s ms";
