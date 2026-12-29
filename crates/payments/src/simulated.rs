pub enum Behavior {
    Immediate,
    Delayed,
    DuplicateNotice,
    DisconnectAfterAcceptance,
}

pub struct Simulated {
    pub at: core_types::InstantUtc,
    pub behavior: Behavior,
}
