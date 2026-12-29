pub struct Asset {
    pub path: &'static str,
    pub content_type: &'static str,
    pub bytes: &'static [u8],
}

pub struct Manifest {
    pub version: &'static str,
    pub entry: Asset,
    pub assets: &'static [Asset],
}

pub fn routes(_manifest: std::sync::Arc<Manifest>) -> axum::Router {
    todo!()
}
