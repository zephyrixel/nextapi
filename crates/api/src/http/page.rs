use super::{dto::datetime, error::Error, session::digest};
use chrono::{DateTime, SubsecRound, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Deserialize, Serialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    pub cursor: Option<String>,
    pub limit: Option<u32>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub group_id: Option<String>,
    pub model: Option<String>,
    pub status: Option<String>,
}

pub(crate) fn limit(value: Option<u32>) -> Result<u32, Error> {
    let limit = value.unwrap_or(50);
    (1..=100)
        .contains(&limit)
        .then_some(limit)
        .ok_or(Error::InvalidInput)
}

pub(crate) struct Snapshot {
    scope: String,
    limit: u32,
    pub at: DateTime<Utc>,
    pub before: Option<String>,
}

/// Exclusive upper bound representable by both PostgreSQL and query cursors.
pub(crate) fn watermark() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(6)
}

pub(crate) fn timestamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
}

pub(crate) fn position(value: &str) -> Result<(DateTime<Utc>, i64), Error> {
    let (time, row) = value.split_once('|').ok_or(Error::InvalidInput)?;
    Ok((datetime(time)?, super::write::id(row)?))
}

impl Snapshot {
    pub fn fetch_limit(&self) -> i64 {
        i64::from(self.limit) + 1
    }

    /// The exclusive end may narrow a snapshot, but never extend it.
    pub(crate) fn window(
        &self,
        q: &ListQuery,
    ) -> Result<(Option<DateTime<Utc>>, DateTime<Utc>), Error> {
        let from = q.from.as_deref().map(datetime).transpose()?;
        let until =
            q.to.as_deref()
                .map(datetime)
                .transpose()?
                .unwrap_or(self.at);
        Ok((from, until.min(self.at)))
    }

    /// Keep each endpoint's timestamp encoding identical in the response and the cursor.
    pub(crate) fn page<T>(
        self,
        rows: impl Iterator<Item = T>,
        key: impl FnOnce(&T) -> String,
    ) -> Page<T> {
        let as_of = timestamp(self.at);
        let mut page = Page::with_cursor(rows, self.limit as usize, |row| {
            format!("{}|{as_of}|{}", self.scope, key(row))
        });
        page.as_of = as_of;
        page
    }
}

impl ListQuery {
    pub(crate) fn snapshot(
        &mut self,
        resource: &str,
        user: i64,
        revision: i64,
    ) -> Result<Snapshot, Error> {
        let cursor = self.cursor.take();
        let limit = limit(self.limit)?;
        let scope = hex::encode(digest(
            serde_json::to_vec(&(resource, user, revision, &self))
                .map_err(|_| Error::InvalidInput)?,
        ));
        let (at, before) = if let Some(value) = cursor {
            let mut parts = value.splitn(3, '|');
            if parts.next() != Some(scope.as_str()) {
                return Err(Error::InvalidInput);
            }
            let at = datetime(parts.next().ok_or(Error::InvalidInput)?)?;
            let key = parts
                .next()
                .filter(|v| !v.is_empty())
                .ok_or(Error::InvalidInput)?;
            (at, Some(key.to_owned()))
        } else {
            // Continuation requests accept at most microsecond precision.
            (watermark(), None)
        };
        Ok(Snapshot {
            scope,
            at,
            limit,
            before,
        })
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
pub struct Page<T> {
    pub items: Vec<T>,
    #[schema(required = true)]
    pub next_cursor: Option<String>,
    pub as_of: String,
}

impl<T> FromIterator<T> for Page<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        Self {
            items: items.into_iter().collect(),
            next_cursor: None,
            as_of: timestamp(watermark()),
        }
    }
}

impl<T> Page<T> {
    pub(crate) fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(f).collect(),
            as_of: self.as_of,
            next_cursor: self.next_cursor,
        }
    }

    pub fn with_cursor(
        mut rows: impl Iterator<Item = T>,
        limit: usize,
        key: impl FnOnce(&T) -> String,
    ) -> Self {
        let mut page: Self = rows.by_ref().take(limit).collect();
        if rows.next().is_some() {
            page.next_cursor = page.items.last().map(key);
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_round_trips_both_key_shapes_and_binds_the_query() {
        let mut q: ListQuery = serde_json::from_str(r#"{"limit":1}"#).unwrap();
        for key in ["42", "2026-01-01T00:00:00Z|42"] {
            let snapshot = q.snapshot("items", 7, 3).unwrap();
            let at = snapshot.at;
            let page = snapshot.page([key, "sentinel"].into_iter(), |row| row.to_string());
            let cursor = page.next_cursor.unwrap();
            assert_eq!(cursor.split('|').nth(1), Some(page.as_of.as_str()));
            q.cursor = Some(cursor.clone());
            let next = q.snapshot("items", 7, 3).unwrap();
            assert_eq!(next.at, at);
            assert_eq!(next.before.as_deref(), Some(key));
            q.cursor = Some(cursor.clone());
            assert!(q.snapshot("items", 7, 4).is_err());
            q.cursor = Some(cursor.clone());
            assert!(q.snapshot("items", 8, 3).is_err());
            q.cursor = Some(cursor);
            q.limit = Some(2);
            assert!(q.snapshot("items", 7, 3).is_err());
            q.limit = Some(1);
        }
    }

    #[test]
    fn optional_limit_is_bounded() {
        assert!(limit(Some(0)).is_err());
        assert_eq!(limit(Some(1)).unwrap(), 1);
        assert_eq!(limit(None).unwrap(), 50);
        assert_eq!(limit(Some(100)).unwrap(), 100);
        assert!(limit(Some(101)).is_err());
    }

    #[test]
    fn sentinel_does_not_become_the_cursor() {
        let page = Page::with_cursor((1..=51).rev(), 50, |id| id.to_string());
        assert_eq!(page.items.len(), 50);
        assert_eq!(page.next_cursor.as_deref(), Some("2"));
        let page = Page::with_cursor((1..=50).rev(), 50, |id| id.to_string());
        assert_eq!(page.next_cursor, None);
    }
}
