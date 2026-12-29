use core_types::InstantUtc;
use inference::{MaterialId, MaterialRef};

/// Resolved only for an individual outbound operation.
pub struct Material(Box<[u8]>);

impl Material {
    pub fn new(bytes: Box<[u8]>) -> Self {
        Self(bytes)
    }

    pub fn into_bytes(self) -> Box<[u8]> {
        self.0
    }
}

pub struct RefreshClaim {
    pub reference: MaterialRef,
    pub generation: u64,
    pub expires_at: InstantUtc,
}

pub enum AuthFailure {
    Stale,
    Revoked,
    Expired,
    Busy,
    Unavailable,
}

pub trait MaterialSource: Send + Sync {
    fn resolve(
        &self,
        reference: MaterialId,
        revision: u64,
    ) -> impl Future<Output = Result<Material, AuthFailure>> + Send;
    fn claim(
        &self,
        reference: MaterialRef,
    ) -> impl Future<Output = Result<RefreshClaim, AuthFailure>> + Send;
    fn commit(
        &self,
        claim: RefreshClaim,
        material: Material,
    ) -> impl Future<Output = Result<MaterialRef, AuthFailure>> + Send;
}
