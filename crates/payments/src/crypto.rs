use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use rsa::{
    RsaPrivateKey, RsaPublicKey,
    pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey},
    pkcs1v15::Pkcs1v15Sign,
    pkcs8::{DecodePrivateKey, DecodePublicKey},
    traits::PublicKeyParts,
};
use sha2::{Digest, Sha256};

pub fn fresh(timestamp: &str, millis: bool) -> Result<(), Invalid> {
    let unit = if millis { 1000 } else { 1 };
    let time = timestamp.parse::<i64>().map_err(|_| Invalid::Malformed)?;
    if time.abs_diff(Utc::now().timestamp() * unit) > 300 * unit as u64 {
        return Err(Invalid::Invalid);
    }
    Ok(())
}
pub fn hmac(secret: &str, prefix: &str, body: &[u8], signature: &str) -> bool {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts arbitrary lengths");
    mac.update(prefix.as_bytes());
    mac.update(body);
    hex::decode(signature).is_ok_and(|digest| mac.verify_slice(&digest).is_ok())
}

#[derive(Deserialize)]
#[serde(try_from = "String")]
pub struct Private(RsaPrivateKey);
#[derive(Deserialize)]
#[serde(try_from = "String")]
pub struct Public(RsaPublicKey);

impl TryFrom<String> for Private {
    type Error = &'static str;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        RsaPrivateKey::from_pkcs8_pem(&text)
            .or_else(|_| RsaPrivateKey::from_pkcs1_pem(&text))
            .ok()
            .filter(|k| k.n().bits() >= 2048)
            .map(Self)
            .ok_or("invalid signing key")
    }
}
impl TryFrom<String> for Public {
    type Error = &'static str;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        RsaPublicKey::from_public_key_pem(&text)
            .or_else(|_| RsaPublicKey::from_pkcs1_pem(&text))
            .ok()
            .filter(|k| k.n().bits() >= 2048)
            .map(Self)
            .ok_or("invalid verification key")
    }
}
impl Private {
    pub fn sign(&self, message: &[u8]) -> Result<String, Failure> {
        self.0
            .sign_with_rng(
                &mut rand::rngs::OsRng,
                Pkcs1v15Sign::new::<Sha256>(),
                &Sha256::digest(message),
            )
            .map(|sig| STANDARD.encode(sig))
            .map_err(|_| Failure::Rejected)
    }
}
impl Public {
    pub fn verify(&self, message: &[u8], signature: &str) -> Result<(), Invalid> {
        let sig = STANDARD.decode(signature).map_err(|_| Invalid::Malformed)?;
        self.0
            .verify(
                Pkcs1v15Sign::new::<Sha256>(),
                &Sha256::digest(message),
                &sig,
            )
            .map_err(|_| Invalid::Invalid)
    }
}
