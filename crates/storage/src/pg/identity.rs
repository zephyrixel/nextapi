use super::PgStore;
use access::{
    Authority, ChangeError, IdentityChange, IdentityRef, IdentityResult, IdentityStore, LookupError,
};

impl IdentityStore for PgStore {
    async fn apply(&self, _change: IdentityChange) -> Result<IdentityResult, ChangeError> {
        todo!()
    }

    async fn load(&self, _selector: IdentityRef) -> Result<Authority, LookupError> {
        todo!()
    }
}

pub enum MaterialPurpose {
    ModelOpen,
    Refresh,
    PaymentConfirmation,
    PaymentCreate,
}

pub struct MaterialSelector {
    pub identity: u64,
    pub revision: u64,
    pub purpose: MaterialPurpose,
}

pub struct ResolvedMaterial(Box<[u8]>);

impl ResolvedMaterial {
    pub fn new(bytes: Box<[u8]>) -> Self {
        Self(bytes)
    }

    pub fn into_bytes(self) -> Box<[u8]> {
        self.0
    }
}

pub struct RefreshOwner {
    pub identity: u64,
    pub revision: u64,
    pub generation: u64,
    pub expires_at: core_types::InstantUtc,
}

impl PgStore {
    pub async fn load_material(
        &self,
        _selector: MaterialSelector,
    ) -> Result<ResolvedMaterial, LookupError> {
        todo!()
    }

    pub async fn claim_refresh(
        &self,
        _selector: MaterialSelector,
    ) -> Result<RefreshOwner, ChangeError> {
        todo!()
    }

    pub async fn commit_refresh(
        &self,
        _owner: RefreshOwner,
        _updated: ResolvedMaterial,
    ) -> Result<u64, ChangeError> {
        todo!()
    }
}
