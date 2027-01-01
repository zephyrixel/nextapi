pub fn domain_ok(s: &str) -> bool {
    s.len() <= 253
        && s.contains('.')
        && s.split('.').all(|p| {
            (1..=63).contains(&p.len())
                && !p.starts_with('-')
                && !p.ends_with('-')
                && p.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
}

pub fn address(raw: &str, plus_domains: &std::collections::BTreeSet<String>) -> Option<String> {
    if raw.len() > 96 {
        return None;
    }
    let folded = raw.to_ascii_lowercase();
    let (mut local, domain) = folded.split_once('@')?;
    if !domain_ok(domain)
        || local.len() > 64
        || !local
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".+-_".contains(&c))
    {
        return None;
    }
    if plus_domains.contains(domain)
        && let Some((base, _)) = local.split_once('+')
    {
        local = base;
    }
    if local.is_empty() || local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return None;
    }
    Some(format!("{local}@{domain}"))
}

pub fn accepts_domain(
    address: &str,
    allowed: &std::collections::BTreeSet<String>,
    blocked: &std::collections::BTreeSet<String>,
) -> bool {
    address.split_once('@').is_some_and(|(_, domain)| {
        !blocked.iter().any(|item| item == domain)
            && (allowed.is_empty() || allowed.iter().any(|item| item == domain))
    })
}

/// Administrator-created accounts are named locally. The external namespace is reserved.
pub fn valid_local_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && !name.starts_with("external-")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
