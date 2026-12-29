pub enum Mode {
    Hosted,
    Embedded,
}

pub struct Stripe {
    pub network: crate::Network,
    pub mode: Mode,
}
