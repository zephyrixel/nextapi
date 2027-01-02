use crate::{
    chat::{Invocation, Plan, Platform},
    invoke::{Catalog, Rejection},
};
use core_types::AccountId;

impl Invocation {
    pub fn uses_grok_media(&self) -> bool {
        self.channel == Some(Platform::Grok)
    }
}

#[derive(Clone, Copy)]
pub enum MediaOperation {
    Speech,
    Transcription,
    Realtime,
    Seedance,
    Video,
    VideoEdit,
    VideoExtension,
    GrokVideo,
    VideoRead,
}

impl MediaOperation {
    pub fn name(self) -> &'static str {
        match self {
            Self::Speech => "tts",
            Self::Transcription => "stt",
            Self::Realtime => "realtime",
            Self::Seedance => "seedance",
            Self::Video | Self::GrokVideo => "generations",
            Self::VideoEdit => "edits",
            Self::VideoExtension => "extensions",
            Self::VideoRead => "video_read",
        }
    }

    pub fn action(self) -> &'static str {
        match self {
            Self::Seedance | Self::Video | Self::VideoEdit | Self::VideoExtension => {
                "generate_video"
            }
            Self::GrokVideo => "grok_video",
            operation => operation.name(),
        }
    }
}

pub fn capability(operation: &str) -> &str {
    match operation {
        "generations" | "extensions" | "edits" => "videos",
        other => other,
    }
}

impl MediaOperation {
    pub fn accepts_upstream(self, platform: Option<&str>, media_protocol: bool) -> bool {
        match self {
            Self::GrokVideo => platform == Some(Platform::Grok.as_str()),
            _ => media_protocol,
        }
    }

    pub fn streaming(self) -> bool {
        matches!(self, Self::Realtime)
    }

    pub fn capability(self) -> &'static str {
        match self {
            Self::GrokVideo => "video",
            _ => capability(self.name()),
        }
    }

    pub fn bound(self, requested: Option<u32>, limit: u32) -> Result<u32, Rejection> {
        let bound = requested.unwrap_or(limit);
        if bound == 0 || (!matches!(self, Self::GrokVideo) && bound > limit) {
            return Err(Rejection::InvalidInput);
        }
        Ok(bound)
    }
}

pub struct Target<'a> {
    pub provider: &'a str,
    pub upstream: &'a str,
    pub account: Option<AccountId>,
}

pub fn plan(
    mut catalog: Catalog,
    invocation: Invocation,
    target: Option<Target<'_>>,
    stream: bool,
    bound: u32,
) -> Result<Plan, Rejection> {
    match target {
        Some(target) => {
            catalog.require_model_provider(target.provider, target.upstream)?;
            if let Some(account) = target.account {
                catalog.require_account(account);
            }
        }
        None if matches!(
            catalog.route.platform,
            Platform::Simulated | Platform::Compatible
        ) => {}
        None => return Err(Rejection::Unsatisfied),
    }
    catalog.into_plan(invocation, stream, bound, None)
}

/// Resolve a single media capability using the ranked accounts and an optional
/// owner. A bound voice can only use the account that created it.
pub fn select<'a, T>(
    catalog: &Catalog,
    owner: Option<AccountId>,
    mut lookup: impl FnMut(&str) -> Option<(&'a str, T)>,
) -> Option<T> {
    catalog.candidates().iter().copied().find_map(|account| {
        if owner.is_some_and(|owner| owner != account) {
            return None;
        }
        let provider = catalog.provider(account)?;
        let (upstream, target) = lookup(provider)?;
        crate::pricing::matches_basis(catalog.basis_name.as_deref(), upstream).then_some(target)
    })
}
