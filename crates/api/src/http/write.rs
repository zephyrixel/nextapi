use access::Actor;
use application::write::{AuthenticatedWrite, WriteMeta};
use axum::http::HeaderMap;
use headers::{HeaderMapExt, IfMatch};
use serde::Serialize;

use super::{error::Error, session::digest};

pub fn metadata(
    headers: &HeaderMap,
    target: Option<i64>,
    body: &impl Serialize,
) -> Result<WriteMeta, Error> {
    let key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty() && s.len() <= 128)
        .ok_or(Error::InvalidInput)?
        .to_owned();
    let precondition = headers.get("if-match").map(|h| h.as_bytes());
    fingerprint(key, precondition, target, body)
}

/// Fingerprint the original precondition bytes. MCP uses the canonical quoted revision.
pub fn fingerprint(
    key: String,
    precondition: Option<&[u8]>,
    target: Option<i64>,
    body: &impl Serialize,
) -> Result<WriteMeta, Error> {
    let digest =
        digest(serde_json::to_vec(&(target, precondition, body)).map_err(|_| Error::InvalidInput)?);
    Ok(WriteMeta::console(key, digest))
}
pub fn revision(headers: &HeaderMap) -> Result<i64, Error> {
    // Writes need exactly one strong numeric tag, including on replay.
    let raw = headers
        .get("if-match")
        .ok_or(Error::PreconditionRequired)?
        .to_str()
        .map_err(|_| Error::InvalidInput)?;
    let value = raw.trim_matches('"');
    let revision = canonical_revision(value)
        .filter(|&n| n > 0)
        .ok_or(Error::InvalidInput)?;
    if headers.typed_get::<IfMatch>() != Some(IfMatch::from(super::response::etag(value))) {
        return Err(Error::InvalidInput);
    }
    Ok(revision)
}
pub(crate) fn nonnegative(value: &str) -> Result<i64, Error> {
    value
        .parse::<i64>()
        .ok()
        .filter(|&n| n >= 0)
        .ok_or(Error::InvalidInput)
}

pub fn id(value: &str) -> Result<i64, Error> {
    value
        .parse::<i64>()
        .ok()
        .filter(|&n| n > 0)
        .ok_or(Error::InvalidInput)
}

/// Noncanonical versions are mismatches, including on operations checked only after replay.
pub(crate) fn canonical_revision(value: &str) -> Option<i64> {
    value.parse::<i64>().ok().filter(|n| n.to_string() == value)
}

/// Creates omit both fields. An update carries the complete version pair.
pub(crate) fn existing(
    key: Option<&str>,
    revision: Option<&str>,
) -> Result<Option<(i64, i64)>, Error> {
    match (key, revision) {
        (None, None) => Ok(None),
        (Some(key), Some(revision)) => Ok(Some((id(key)?, id(revision)?))),
        _ => Err(Error::InvalidInput),
    }
}

pub(crate) fn ids(values: &[String]) -> Result<Vec<i64>, Error> {
    values.iter().map(|value| id(value)).collect()
}

pub(crate) fn account_query(value: &str) -> Result<Vec<i64>, Error> {
    let accounts = value.split(',').map(id).collect::<Result<Vec<_>, _>>()?;
    if !pool::resources::valid_batch_size(accounts.len()) {
        return Err(Error::InvalidInput);
    }
    Ok(accounts)
}

pub fn typed_id<T: TryFrom<i64, Error = core_types::IdError>>(value: &str) -> Result<T, Error> {
    Ok(id(value)?.try_into()?)
}

pub fn typed_ids<T: TryFrom<i64, Error = core_types::IdError>>(
    values: &[String],
) -> Result<Vec<T>, Error> {
    values.iter().map(|value| typed_id(value)).collect()
}

pub fn text(value: String) -> Result<String, Error> {
    if value.trim().is_empty() || value.len() > 128 {
        return Err(Error::InvalidInput);
    }
    Ok(value)
}

pub fn authenticated(
    actor: &access::Actor,
    headers: &HeaderMap,
    target: Option<i64>,
    body: &impl Serialize,
) -> Result<AuthenticatedWrite, Error> {
    Ok(AuthenticatedWrite::new(
        actor,
        metadata(headers, target, body)?,
    ))
}

/// The panel and MCP share material construction and command fingerprints.
pub struct WriteRequest<'a> {
    pub actor: &'a Actor,
    source: WriteSource<'a>,
}

enum WriteSource<'a> {
    Console(&'a HeaderMap),
    Delegated {
        key: Option<String>,
        revision: Option<i64>,
        binding: access::delegation::Binding,
    },
}

impl<'a> WriteRequest<'a> {
    pub fn console(actor: &'a Actor, headers: &'a HeaderMap) -> Self {
        Self {
            actor,
            source: WriteSource::Console(headers),
        }
    }

    pub fn delegated(
        actor: &'a Actor,
        key: Option<String>,
        revision: Option<i64>,
        binding: access::delegation::Binding,
    ) -> Self {
        Self {
            actor,
            source: WriteSource::Delegated {
                key,
                revision,
                binding,
            },
        }
    }

    pub fn revision(&self) -> Result<i64, Error> {
        match &self.source {
            WriteSource::Console(headers) => revision(headers),
            WriteSource::Delegated { revision, .. } => revision.ok_or(Error::PreconditionRequired),
        }
    }

    pub fn metadata(self, target: Option<i64>, body: &impl Serialize) -> Result<WriteMeta, Error> {
        match self.source {
            WriteSource::Console(headers) => metadata(headers, target, body),
            WriteSource::Delegated {
                key,
                revision,
                binding,
            } => {
                let key = key
                    .filter(|value| {
                        value
                            .bytes()
                            .all(|byte| (32..=126).contains(&byte) || byte == b'\t')
                    })
                    .ok_or(Error::InvalidInput)?;
                let tag = revision.map(|n| format!("\"{n}\""));
                Ok(
                    fingerprint(key, tag.as_deref().map(str::as_bytes), target, body)?
                        .delegated(binding),
                )
            }
        }
    }

    pub fn authenticated(
        self,
        target: Option<i64>,
        body: &impl Serialize,
    ) -> Result<AuthenticatedWrite, Error> {
        let actor = self.actor;
        Ok(AuthenticatedWrite::new(actor, self.metadata(target, body)?))
    }
}
