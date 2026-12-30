//! Bind the signed identity to this PKCE flow and to the configured issuer.
//! Never resolve a URL supplied by a token. Fetch current keys on callback.
use crate::oauth::{Error, Provider, endpoint, read};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;

pub(crate) fn nonce(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(format!("oidc-nonce/{verifier}")))
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    nonce: String,
    iat: i64,
    exp: i64,
    aud: serde_json::Value,
    azp: Option<String>,
    at_hash: Option<String>,
}

impl Provider {
    pub(crate) async fn discover(&self) -> Result<Option<Url>, Error> {
        let c = &self.config;
        let Some(issuer) = &c.issuer else {
            return Ok(None);
        };
        let local = self.local;
        let url = format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        );
        let doc = read(self.client.get(endpoint(&url, local)?)).await?;
        if doc["issuer"] != *issuer
            || doc["authorization_endpoint"] != c.authorize_url
            || doc["token_endpoint"] != c.token_url
            || doc["userinfo_endpoint"] != c.resource_url
            || !doc["id_token_signing_alg_values_supported"]
                .as_array()
                .is_some_and(|a| a.iter().any(|alg| alg == "RS256"))
        {
            return Err(Error::Denied);
        }
        let jwks = endpoint(doc["jwks_uri"].as_str().ok_or(Error::Invalid)?, local)?;
        Ok(Some(jwks))
    }

    pub(crate) async fn verify_identity(
        &self,
        url: &Url,
        raw: &str,
        verifier: &str,
        access: &str,
    ) -> Result<String, Error> {
        let header = decode_header(raw).map_err(|_| Error::Denied)?;
        let kid = header.kid.filter(|s| !s.is_empty()).ok_or(Error::Denied)?;
        if header.alg != Algorithm::RS256 || header.crit.is_some() {
            return Err(Error::Denied);
        }
        let keys = read(self.client.get(url.clone())).await?;
        let mut matching = keys["keys"]
            .as_array()
            .ok_or(Error::Invalid)?
            .iter()
            .filter(|k| k["kid"] == kid);
        let k = matching.next().ok_or(Error::Denied)?;
        if matching.next().is_some()
            || k["kty"] != "RSA"
            || k.get("use").is_some_and(|u| u != "sig")
            || k.get("alg").is_some_and(|a| a != "RS256")
            || k.get("key_ops").is_some_and(|v| {
                !v.as_array()
                    .is_some_and(|ops| ops.iter().any(|op| op == "verify"))
            })
        {
            return Err(Error::Denied);
        }
        let key = DecodingKey::from_rsa_components(
            k["n"].as_str().ok_or(Error::Invalid)?,
            k["e"].as_str().ok_or(Error::Invalid)?,
        )
        .map_err(|_| Error::Invalid)?;
        let client = &self.config.client_id;
        let mut checks = Validation::new(Algorithm::RS256);
        checks.leeway = 0;
        checks.validate_nbf = true;
        checks.set_issuer(&[self.config.issuer.as_deref().ok_or(Error::Invalid)?]);
        checks.set_audience(&[client]);
        checks.set_required_spec_claims(&["iss", "aud", "exp", "sub"]);
        let claims = decode::<Claims>(raw, &key, &checks)
            .map_err(|_| Error::Denied)?
            .claims;
        let now = chrono::Utc::now().timestamp();
        if claims.nonce != nonce(verifier)
            || claims.iat > now + 30
            || claims.iat < now - 630
            || claims.exp <= now
            || claims.iat >= claims.exp
            || claims.azp.as_ref().is_some_and(|v| v != client)
            || (claims.aud.as_array().is_some_and(|a| a.len() > 1) && claims.azp.is_none())
            || claims
                .at_hash
                .is_some_and(|v| v != URL_SAFE_NO_PAD.encode(&Sha256::digest(access)[..16]))
        {
            return Err(Error::Denied);
        }
        Ok(claims.sub)
    }
}
