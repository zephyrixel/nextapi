//! Local authenticated sealing for stored records. Callers own their record contexts.
use rand::{Rng, rngs::OsRng};
use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey};

pub(crate) const OVERHEAD: usize = 28;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Error {
    Invalid,
    Unavailable,
}

pub struct Sealer(LessSafeKey);

impl Sealer {
    pub fn new(key: &[u8]) -> Result<Self, &'static str> {
        Ok(Self(LessSafeKey::new(
            UnboundKey::new(&aead::AES_256_GCM, key).map_err(|_| "invalid sealing key")?,
        )))
    }

    pub(crate) fn seal_artifact(&self, id: i64, data: Vec<u8>) -> Result<Vec<u8>, Error> {
        self.seal(format!("media/{id}").as_bytes(), data)
    }

    pub(crate) fn open_artifact<'a>(&self, id: i64, data: &'a mut [u8]) -> Result<&'a [u8], Error> {
        self.open(format!("media/{id}").as_bytes(), data)
    }

    pub(crate) fn seal(&self, context: &[u8], mut data: Vec<u8>) -> Result<Vec<u8>, Error> {
        let nonce = OsRng.r#gen::<[u8; 12]>();
        self.0
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(context),
                &mut data,
            )
            .map_err(|_| Error::Unavailable)?;
        data.extend_from_slice(&nonce);
        Ok(data)
    }
    pub(crate) fn open<'a>(&self, context: &[u8], data: &'a mut [u8]) -> Result<&'a [u8], Error> {
        let (body, nonce) = data.split_at_mut(data.len().checked_sub(12).ok_or(Error::Invalid)?);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| Error::Invalid)?;
        self.0
            .open_in_place(nonce, Aad::from(context), body)
            .map(|plain| &*plain)
            .map_err(|_| Error::Invalid)
    }
}

impl From<Error> for application::write::Failure {
    fn from(error: Error) -> Self {
        match error {
            Error::Invalid => Self::Invalid,
            Error::Unavailable => Self::Unavailable,
        }
    }
}
