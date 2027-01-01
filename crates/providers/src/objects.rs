//! Evidence extracted from an upstream object response.
use chrono::{DateTime, Utc};
use serde_json::Value;

pub fn expiry(doc: &Value) -> Option<DateTime<Utc>> {
    serde_json::from_value(doc["expireTime"].clone()).ok()
}

pub fn cache(doc: &Value) -> Option<(&str, DateTime<Utc>, Option<i64>)> {
    Some((
        doc["name"].as_str()?,
        expiry(doc)?,
        doc["usageMetadata"]["totalTokenCount"].as_i64(),
    ))
}

pub fn interaction(doc: &Value) -> Option<&str> {
    doc["id"].as_str()
}
