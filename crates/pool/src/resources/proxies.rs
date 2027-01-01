use core_types::InstantUtc;
use std::collections::BTreeMap;

pub struct Route {
    pub id: i64,
    pub revision: i64,
    pub name: String,
    pub transport: String,
    pub fallback: Option<String>,
    pub expires_at: Option<InstantUtc>,
}

pub fn valid_name(name: &str) -> bool {
    name.starts_with('@')
        && (2..=40).contains(&name.len())
        && name[1..].bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

pub type Directory = BTreeMap<String, Vec<i64>>;

pub fn groups<'a>(
    transport: &str,
    fallback: Option<&str>,
    available: impl Fn(&str) -> Option<&'a [i64]>,
) -> Option<&'a [i64]> {
    let groups = available(transport)?;
    if let Some(name) = fallback {
        let allowed = available(name)?;
        if name == transport || !groups.iter().all(|group| allowed.contains(group)) {
            return None;
        }
    }
    Some(groups)
}
