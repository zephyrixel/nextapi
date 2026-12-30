//! Bedrock InvokeModel uses a SigV4 signed JSON body and (for streams)
//! CRC-protected AWS EventStream framing around Anthropic events.
use crate::{
    connector::Failure,
    oauth::{Error, Provider, Tokens},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use inference::chat::Proof;
use reqwest::RequestBuilder;
use serde_json::Value;
use sha2::{Digest, Sha256};
use wire::chat::LIMITS;

fn mac(key: &[u8], value: &str) -> Result<Vec<u8>, Error> {
    let mut state = Hmac::<Sha256>::new_from_slice(key).map_err(|_| Error::Invalid)?;
    state.update(value.as_bytes());
    Ok(state.finalize().into_bytes().to_vec())
}

pub(crate) fn sign(
    builder: RequestBuilder,
    region: &str,
    tokens: &Tokens,
    body: &[u8],
) -> Result<RequestBuilder, Error> {
    let req = builder
        .try_clone()
        .ok_or(Error::Invalid)?
        .build()
        .map_err(|_| Error::Invalid)?;
    let url = req.url();
    if url.query().is_some() {
        return Err(Error::Invalid);
    }
    let host = &url[url::Position::BeforeHost..url::Position::AfterPort];
    let id = tokens.aws_id.as_deref().ok_or(Error::Invalid)?;
    let date = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let day = &date[..8];
    let hash = hex::encode(Sha256::digest(body));
    let mut headers = format!("host:{host}\nx-amz-content-sha256:{hash}\nx-amz-date:{date}\n");
    let mut names = String::from("host;x-amz-content-sha256;x-amz-date");
    let mut signed = builder
        .header("x-amz-date", &date)
        .header("x-amz-content-sha256", &hash);
    if let Some(session) = &tokens.aws_session {
        headers.push_str(&format!("x-amz-security-token:{session}\n"));
        names.push_str(";x-amz-security-token");
        signed = signed.header("x-amz-security-token", session);
    }
    // SigV4 applies URI encoding to the already escaped request path (non-S3).
    let path = url.path().replace('%', "%25").replace(':', "%3A");
    let request = format!("{}\n{path}\n\n{headers}\n{names}\n{hash}", req.method());
    let scope = format!("{day}/{region}/bedrock/aws4_request");
    let data = format!(
        "AWS4-HMAC-SHA256\n{date}\n{scope}\n{}",
        hex::encode(Sha256::digest(request))
    );
    let mut key = format!("AWS4{}", tokens.access_token).into_bytes();
    for field in [day, region, "bedrock", "aws4_request"] {
        key = mac(&key, field)?
    }
    let signature = hex::encode(mac(&key, &data)?);
    Ok(signed.header(
        "authorization",
        format!(
            "AWS4-HMAC-SHA256 Credential={id}/{scope}, SignedHeaders={names}, Signature={signature}"
        ),
    ))
}

impl Provider {
    pub(crate) fn bedrock(
        &self,
        tokens: &Tokens,
        model: &str,
        body: &[u8],
        stream: bool,
    ) -> Result<(RequestBuilder, bytes::Bytes), Failure> {
        let mut doc: Value = serde_json::from_slice(body).map_err(|_| Failure::NotSent)?;
        let fields = doc.as_object_mut().ok_or(Failure::NotSent)?;
        fields.remove("model");
        fields.remove("stream");
        doc["anthropic_version"] = "bedrock-2023-05-31".into();
        let body = serde_json::to_vec(&doc).map_err(|_| Failure::NotSent)?;
        let action = if stream {
            "invoke-with-response-stream"
        } else {
            "invoke"
        };
        let path = format!("/model/{}/{action}", model.replace(':', "%3A"));
        let url = self.api.join(&path).map_err(|_| Failure::NotSent)?;
        let signed = sign(
            self.client.post(url),
            self.config.region.as_deref().ok_or(Failure::NotSent)?,
            tokens,
            &body,
        )
        .map_err(|_| Failure::NotSent)?;
        Ok((signed, body.into()))
    }
}

#[derive(Default)]
pub(crate) struct Events {
    pending: bytes::BytesMut,
    total: usize,
}

fn word(b: &[u8]) -> Result<u32, Proof> {
    Ok(u32::from_be_bytes(
        b.try_into().map_err(|_| Proof::Unknown)?,
    ))
}

fn chunk_header(mut headers: &[u8]) -> Option<()> {
    let mut chunk = false;
    let mut event = false;
    while !headers.is_empty() {
        let (&n, rest) = headers.split_first()?;
        let (name, rest) = rest.split_at_checked(n as usize)?;
        if rest.first() != Some(&7) {
            return None;
        }
        let n = u16::from_be_bytes(rest.get(1..3)?.try_into().ok()?);
        let (value, next) = rest.get(3..)?.split_at_checked(n as usize)?;
        match name {
            b":message-type" if value == b"event" && !event => event = true,
            b":event-type" if value == b"chunk" && !chunk => chunk = true,
            b":content-type" if value == b"application/json" => {}
            _ => return None,
        }
        headers = next;
    }
    (chunk && event).then_some(())
}

impl Events {
    pub fn push(&mut self, input: &[u8]) -> Result<Vec<u8>, Proof> {
        self.total += input.len();
        if self.total > LIMITS.total_bytes * 2 {
            return Err(Proof::Unknown);
        }
        self.pending.extend_from_slice(input);
        let mut out = Vec::new();
        while self.pending.len() >= 12 {
            let len = word(&self.pending[..4])? as usize;
            let headers = word(&self.pending[4..8])? as usize;
            if !(16..=LIMITS.event_bytes * 2).contains(&len)
                || headers > len - 16
                || headers > 16384
                || crc32fast::hash(&self.pending[..8]) != word(&self.pending[8..12])?
            {
                return Err(Proof::Unknown);
            }
            if self.pending.len() < len {
                break;
            }
            let frame = self.pending.split_to(len);
            if crc32fast::hash(&frame[..len - 4]) != word(&frame[len - 4..])? {
                return Err(Proof::Unknown);
            }
            chunk_header(&frame[12..12 + headers]).ok_or(Proof::Unknown)?;
            let wrapper: Value = serde_json::from_slice(&frame[12 + headers..len - 4])
                .map_err(|_| Proof::Unknown)?;
            let payload = STANDARD
                .decode(wrapper["bytes"].as_str().ok_or(Proof::Unknown)?)
                .map_err(|_| Proof::Unknown)?;
            let mut msg: Value = serde_json::from_slice(&payload).map_err(|_| Proof::Unknown)?;
            let fields = msg.as_object_mut().ok_or(Proof::Unknown)?;
            fields.remove("amazon-bedrock-invocationMetrics");
            let event = msg["type"]
                .as_str()
                .filter(|s| s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
                .ok_or(Proof::Unknown)?;
            out.extend_from_slice(format!("event: {event}\ndata: {msg}\n\n").as_bytes());
        }
        Ok(out)
    }
    pub fn finish(&self) -> Result<(), Proof> {
        if self.pending.is_empty() {
            Ok(())
        } else {
            Err(Proof::Unknown)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragmented_events_require_both_checksums_and_a_clean_eof() {
        let headers = b"\x0d:message-type\x07\x00\x05event\x0b:event-type\x07\x00\x05chunk";
        let payload =
            serde_json::json!({"bytes":STANDARD.encode(br#"{"type":"message_stop"}"#)}).to_string();
        let len = (headers.len() + payload.len() + 16) as u32;
        let mut bytes = len.to_be_bytes().to_vec();
        bytes.extend_from_slice(&(headers.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&crc32fast::hash(&bytes).to_be_bytes());
        bytes.extend_from_slice(headers);
        bytes.extend_from_slice(payload.as_bytes());
        bytes.extend_from_slice(&crc32fast::hash(&bytes).to_be_bytes());
        let mut events = Events::default();
        assert!(events.push(&bytes[..13]).expect("prelude").is_empty());
        assert!(events.finish().is_err());
        assert!(
            events
                .push(&bytes[13..])
                .expect("chunk")
                .starts_with(b"event: message_stop\n")
        );
        assert!(events.finish().is_ok());
        for pos in [8, 15] {
            let mut invalid = bytes.clone();
            invalid[pos] ^= 1;
            assert!(Events::default().push(&invalid).is_err());
        }
    }
}
