/// Provider evidence observed while opening or reading an attempt.
#[derive(Clone, Copy)]
pub enum Evidence {
    ContentRefused,
    NotSent,
    ModelPermission,
    AuthorizationRejected,
    RateLimited(Option<u32>),
    Timeout,
    Unavailable(Option<u32>),
    Invalid,
}
