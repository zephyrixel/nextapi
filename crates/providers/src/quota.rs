//! No page scraping or cookie replay. Only whitelisted fields from a
//! configured, authenticated endpoint are persisted. Missing data is unknown.
use crate::{
    oauth::{Config, Platform, Provider},
    profile::Mode,
};
use chrono::{DateTime, Utc};
use serde_json::Value;

pub struct Quota {
    pub remaining: Option<i32>,
    pub resets_at: Option<DateTime<Utc>>,
    pub unit: &'static str,
    pub amount: String,
}
impl Quota {
    pub(crate) fn percent(remaining: f64, resets_at: Option<DateTime<Utc>>) -> Self {
        Self {
            remaining: Some(remaining.floor() as i32),
            resets_at,
            unit: "percent",
            amount: remaining.to_string(),
        }
    }
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim_end_matches('%').parse().ok())
        .filter(|n| n.is_finite() && *n >= 0.)
}
fn reset(v: &Value) -> Option<DateTime<Utc>> {
    if let Some(s) = v.as_str()
        && let Ok(time) = s.parse()
    {
        return Some(time);
    }
    let timestamp = v.as_i64().or_else(|| v.as_str()?.parse().ok())?;
    if timestamp >= 1_000_000_000_000 {
        DateTime::from_timestamp_millis(timestamp)
    } else {
        DateTime::from_timestamp(timestamp, 0)
    }
}
fn window(used: f64, at: &Value) -> Option<Quota> {
    if !(0.0..=100.0).contains(&used) {
        return None;
    }
    let end = if at.is_null() {
        None
    } else {
        Some(reset(at).filter(|t| *t > Utc::now())?)
    };
    Some(Quota::percent(100. - used, end))
}
fn balance(value: &Value, unit: &'static str) -> Option<Quota> {
    let amount = if let Some(s) = value.as_str() {
        s.to_owned()
    } else {
        value.as_number()?.to_string()
    };
    if amount.len() > 48
        || !amount
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b'.' || b == b'-')
        || !amount.parse::<f64>().ok()?.is_finite()
    {
        return None;
    }
    Some(Quota {
        amount,
        unit,
        remaining: None,
        resets_at: None,
    })
}

pub(crate) fn parse(c: &Config, v: &Value) -> Option<Quota> {
    use Platform::*;
    if !v.is_object() || v.get("error").is_some_and(|e| !e.is_null()) || v["success"] == false {
        return None;
    }
    let most_limited = |q: &Quota| q.remaining;
    match (c.platform, c.mode) {
        (Kimi, Some(Mode::Payg)) => balance(&v["data"]["available_balance"], "CNY"),
        (Deepseek, _) => {
            let rows = v["balance_infos"].as_array()?;
            let row = rows
                .iter()
                .find(|x| x["currency"] == "CNY")
                .or_else(|| rows.iter().find(|x| x["currency"] == "USD"))?;
            balance(
                &row["total_balance"],
                if row["currency"] == "CNY" {
                    "CNY"
                } else {
                    "USD"
                },
            )
        }
        (Kimi, Some(Mode::Coding)) => {
            let parse_one = |u: &Value| {
                let limit = number(&u["limit"])?;
                window(
                    (limit - number(&u["remaining"])?) * 100. / limit,
                    &u["resetTime"],
                )
            };
            if let Some(limits) = v["limits"].as_array() {
                limits
                    .iter()
                    .filter_map(|i| parse_one(&i["detail"]))
                    .min_by_key(most_limited)
            } else {
                parse_one(&v["usage"])
            }
        }
        (Zhipu, Some(Mode::Coding)) => v["data"]["limits"]
            .as_array()?
            .iter()
            .filter(|w| matches!(w["type"].as_str(), Some("TOKENS_LIMIT" | "CREDIT_LIMIT")))
            .filter_map(|w| window(number(&w["percentage"])?, &w["nextResetTime"]))
            .min_by_key(most_limited),
        (Minimax, Some(Mode::Coding)) => {
            if v["base_resp"].get("status_code").is_some_and(|s| s != 0) {
                return None;
            }
            let m = v["model_remains"]
                .as_array()?
                .iter()
                .find(|m| m["model_name"] == "general")?;
            [
                ("current_interval", "end_time"),
                ("current_weekly", "weekly_end_time"),
            ]
            .into_iter()
            .filter_map(|(p, end)| {
                let used = match m[format!("{p}_status")].as_i64() {
                    Some(2) => 100.,
                    Some(3) => return None,
                    Some(1) | None if p == "current_interval" || m[format!("{p}_status")] == 1 => {
                        number(&m[format!("{p}_used_percent")]).or_else(|| {
                            Some(100. - number(&m[format!("{p}_remaining_percent")])?)
                        })?
                    }
                    _ => return None,
                };
                window(used, &m[end])
            })
            .min_by_key(most_limited)
        }
        (OllamaCloud, Some(Mode::Credits)) => balance(&v["credits_remaining"], "credit"),
        (OllamaCloud, _) | (OpencodeGo, _) => {
            let usage = v.get("usage").or_else(|| v.get("data")).unwrap_or(v);
            ["rolling", "session", "weekly", "monthly"]
                .iter()
                .filter_map(|k| {
                    let w = &usage[*k];
                    let percent = w.get("used_percent").or_else(|| w.get("percent"))?;
                    window(
                        number(percent)?,
                        w.get("resetsAt").unwrap_or(&w["resets_at"]),
                    )
                })
                .min_by_key(most_limited)
        }
        (Grok, _) => {
            let remaining = v["remaining"].as_u64()?;
            let limit = v["limit"].as_u64()?;
            let mut q = window(
                limit.checked_sub(remaining)? as f64 * 100. / limit as f64,
                &v["reset_at"],
            )?;
            q.amount = remaining.to_string();
            q.unit = "request";
            Some(q)
        }
        _ => None,
    }
}

impl Provider {
    pub fn quota_source(&self) -> Option<&'static str> {
        if !self.has_quota() {
            return None;
        }
        Some(match (self.config.platform, self.config.mode) {
            (Platform::Openai, _) => "openai_usage",
            (Platform::OllamaCloud, Some(Mode::Credits)) => "ollama_credits",
            (Platform::OllamaCloud, _) => "ollama_legacy",
            (Platform::OpencodeGo, Some(Mode::Zen)) => "opencode_zen",
            _ => self.upstream()?,
        })
    }
}
