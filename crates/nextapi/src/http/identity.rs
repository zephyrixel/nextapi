pub struct IdentityReturn {
    pub source: access::IdentitySource,
    pub flow_id: u64,
    pub expires_at: core_types::InstantUtc,
}

pub fn routes(_store: std::sync::Arc<storage::PgStore>) -> axum::Router {
    todo!()
}
