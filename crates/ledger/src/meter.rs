pub enum Dimension {
    Input,
    Output,
    Reasoning,
    CacheRead,
    CacheWrite,
    CacheStorage,
    Image { size: String },
    Video,
    SearchSuccess,
    Speech,
    Audio,
    Request,
}

pub enum Unit {
    Tokens,
    Images,
    Seconds,
    Milliseconds,
    Characters,
    Requests,
    ByteSeconds,
}

pub struct Quantity {
    pub dimension: Dimension,
    pub unit: Unit,
    pub value: u64,
}

pub enum Completeness {
    Complete,
    Missing(Vec<Dimension>),
    Conflicting,
}

pub struct Meter {
    pub quantities: Vec<Quantity>,
    pub completeness: Completeness,
    pub response_model: Option<String>,
    pub confirmed_tier: Option<String>,
}
