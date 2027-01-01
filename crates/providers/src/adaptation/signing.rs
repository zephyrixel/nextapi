//! RFC 9421 HTTP message signatures for operator-managed receivers. No access
//! token or OAuth secret is used as a signing key.
use super::AdaptationError;
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use inference::intent::beta_token as token;
use reqwest::Request;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
#[serde(try_from = "Material")]
pub(crate) struct Signing {
    key_id: String,
    mac: Hmac<Sha256>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Material {
    key_id: String,
    key: String,
}

impl TryFrom<Material> for Signing {
    type Error = &'static str;
    fn try_from(input: Material) -> Result<Self, Self::Error> {
        let key = STANDARD
            .decode(input.key)
            .map_err(|_| "invalid signing configuration")?;
        if !token(&input.key_id) || !(32..=64).contains(&key.len()) {
            return Err("invalid signing configuration");
        }
        Ok(Self {
            key_id: input.key_id,
            mac: Hmac::new_from_slice(&key).map_err(|_| "invalid signing configuration")?,
        })
    }
}

impl Signing {
    pub(crate) fn sign(
        &self,
        request: &mut Request,
        facts: &super::AttemptFacts,
    ) -> Result<(), AdaptationError> {
        use AdaptationError::Binding;
        let bytes = request.body().and_then(|b| b.as_bytes()).ok_or(Binding)?;
        let digest = format!("sha-256=:{}:", STANDARD.encode(Sha256::digest(bytes)));
        let agent = request
            .headers()
            .get("user-agent")
            .and_then(|v| v.to_str().ok())
            .ok_or(Binding)?;
        let created = chrono::Utc::now().timestamp();
        let nonce = facts.id(b"signature", &facts.call.get().to_be_bytes());
        let params = format!(
            r#"("@method" "@target-uri" "user-agent" "content-digest");created={created};nonce="{nonce}";keyid="{}";alg="hmac-sha256""#,
            self.key_id
        );
        let base = format!(
            "\"@method\": {}\n\"@target-uri\": {}\n\"user-agent\": {agent}\n\"content-digest\": {digest}\n\"@signature-params\": {params}",
            request.method(),
            request.url()
        );
        let mut mac = self.mac.clone();
        mac.update(base.as_bytes());
        let signature = STANDARD.encode(mac.finalize().into_bytes());
        let headers = request.headers_mut();
        headers.insert("content-digest", digest.parse().map_err(|_| Binding)?);
        headers.insert(
            "signature-input",
            format!("client={params}").parse().map_err(|_| Binding)?,
        );
        let mut value = reqwest::header::HeaderValue::from_str(&format!("client=:{signature}:"))
            .map_err(|_| Binding)?;
        value.set_sensitive(true);
        headers.insert("signature", value);
        Ok(())
    }
}
