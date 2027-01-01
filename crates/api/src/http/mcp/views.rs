use application::members::MemberChannel;
use commerce::subscription::{Detail, Summary};
use serde_json::{Value, json};

pub fn member_channel(channel: MemberChannel) -> Value {
    json!({
        "group_id": channel.group_id.get().to_string(),
        "name": channel.name,
        "platform": channel.platform,
        "models": channel.models,
    })
}

pub fn subscription_summary(summary: Summary) -> Value {
    json!({
        "dimension": summary.dimension,
        "plans": summary.plans,
        "ceiling": summary.ceiling,
        "used": summary.used,
        "held": summary.held,
    })
}

pub fn subscription_detail(detail: Detail) -> Value {
    let windows = detail
        .windows
        .into_iter()
        .map(|window| {
            json!({
                "dimension": window.dimension,
                "from": timestamp(window.starts_at),
                "to": timestamp(window.ends_at),
                "limit": window.ceiling,
                "used": window.used,
                "held": window.held,
            })
        })
        .collect::<Vec<_>>();
    json!({
        "id": detail.id.get().to_string(),
        "user_id": detail.user_id.get().to_string(),
        "group_id": detail.group_id.get().to_string(),
        "revision": detail.revision.to_string(),
        "valid_until": timestamp(detail.valid_until),
        "revoked": detail.revoked,
        "timezone": detail.timezone,
        "windows": windows,
    })
}

// Match PostgreSQL's JSON timestamptz output for UTC, including fractional seconds.
fn timestamp(value: chrono::DateTime<chrono::Utc>) -> String {
    use chrono::Timelike;
    let base = value.format("%Y-%m-%dT%H:%M:%S");
    if value.nanosecond() == 0 {
        format!("{base}+00:00")
    } else {
        let fraction = format!("{:09}", value.nanosecond());
        format!("{base}.{}+00:00", fraction.trim_end_matches('0'))
    }
}
