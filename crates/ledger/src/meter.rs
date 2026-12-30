#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dimension {
    TotalTokens,
    ImageCount,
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
    RealtimeAudio,
    Request,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unit {
    Tokens,
    Images,
    Seconds,
    Milliseconds,
    Characters,
    Requests,
    ByteSeconds,
    TokenSeconds,
}

impl Dimension {
    pub(crate) fn supports(&self, unit: &Unit) -> bool {
        match self {
            Self::TotalTokens
            | Self::Input
            | Self::Output
            | Self::Reasoning
            | Self::CacheRead
            | Self::CacheWrite => *unit == Unit::Tokens,
            Self::CacheStorage => matches!(unit, Unit::ByteSeconds | Unit::TokenSeconds),
            Self::ImageCount | Self::Image { .. } => *unit == Unit::Images,
            Self::Video | Self::Audio | Self::RealtimeAudio => {
                matches!(unit, Unit::Seconds | Unit::Milliseconds)
            }
            Self::SearchSuccess | Self::Request => *unit == Unit::Requests,
            Self::Speech => *unit == Unit::Characters,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quantity {
    pub dimension: Dimension,
    pub unit: Unit,
    pub value: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Completeness {
    Complete,
    Missing(Vec<Dimension>),
    Conflicting,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meter {
    pub quantities: Vec<Quantity>,
    pub completeness: Completeness,
    pub response_model: Option<String>,
    pub confirmed_tier: Option<String>,
}
