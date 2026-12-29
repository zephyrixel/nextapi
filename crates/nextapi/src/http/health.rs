pub enum Availability {
    Ready,
    Degraded,
    Unavailable,
}

pub struct Readiness {
    pub consumption: Availability,
    pub callbacks: Availability,
    pub retrieval: Availability,
    pub control: Availability,
}

pub fn routes(_handles: crate::workers::Handles) -> axum::Router {
    todo!()
}
