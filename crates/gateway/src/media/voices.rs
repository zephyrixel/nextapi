use super::Failure;

pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 80 && !name.chars().any(char::is_control)
}

pub fn outcome(result: Result<(), Failure>) -> &'static str {
    match result {
        Ok(()) => "ok",
        Err(Failure::Unknown) => "review",
        Err(_) => "failed",
    }
}

pub struct Voice {
    pub id: i64,
    pub model: String,
    pub name: String,
    pub state: String,
    pub revision: i64,
    pub remote_id: Option<String>,
    pub account_id: i64,
    pub binding_id: i64,
}
impl Voice {
    pub fn ready(&self) -> bool {
        self.state == "ready" && self.remote_id.is_some()
    }
}

pub fn speech_units(text: &str, language: Option<&str>) -> Option<u32> {
    let chars = u32::try_from(text.chars().count()).ok()?;
    if text.trim().is_empty()
        || chars > crate::meter::CallOperation::Synthesize.limit(0)
        || language.is_some_and(|s| {
            s.len() > 16 || !s.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')
        })
    {
        return None;
    }
    Some(chars)
}
pub fn valid_external_voice(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 128
}
pub fn custom_voice(id: &str) -> Option<Option<i64>> {
    match id {
        "ara" | "rex" | "sal" | "eve" | "leo" => Some(None),
        _ => id.parse().ok().filter(|&id| id > 0).map(Some),
    }
}
