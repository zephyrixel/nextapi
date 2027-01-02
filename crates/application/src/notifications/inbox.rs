use chrono::{DateTime, Utc};

pub const SUBSCRIPTION_NOTICE_DAYS: i32 = 3;
pub const QUOTA_LOW_REMAINING: i32 = 10;
/// Quota warnings go to administrators only, without a delegated scope.
pub const QUOTA_SCOPE: Option<&str> = None;
pub const QUOTA_SAMPLE_MINUTES: i32 = 10;
pub const DELIVERY_HOURS: i32 = 24;
pub const ADDRESS_LIMIT: i64 = 10;

pub const SUBSCRIPTION_ENDING: &str = "subscription_ending";
pub const QUOTA_LOW: &str = "quota_low";

pub struct InboxMail {
    pub inbox_id: i64,
    pub destination: i64,
    pub address: String,
    pub kind: String,
    pub verified: DateTime<Utc>,
    pub attempts: i32,
}

impl InboxMail {
    /// The final interval is also the grace period before an unconfirmed job expires.
    pub fn retry_seconds() -> [i32; 5] {
        std::array::from_fn(|attempt| 120 * (attempt as i32 + 1))
    }

    pub fn message(&self, unsubscribe_url: &str) -> Option<(&'static str, String)> {
        let title = match self.kind.as_str() {
            "low_balance" => "余额不足",
            SUBSCRIPTION_ENDING => "订阅即将到期",
            QUOTA_LOW => "剩余额度较低",
            _ => return None,
        };
        let body = format!("{title}。请登录查看详情。\n退订此邮箱的通知：{unsubscribe_url}");
        Some((title, body))
    }
}
