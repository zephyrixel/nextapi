//! A grant can narrow its owner's access. It cannot broaden a network or join a group.
use ipnet::IpNet;
use std::net::IpAddr;

/// A console subject can only inspect its own ordinary grants. A presented
/// grant can additionally request the dedicated protocol at the ingress.
#[derive(Clone, Copy)]
pub enum Subject {
    Presented { dedicated: bool },
    Owner(i64),
}

pub struct GrantScope {
    pub address: IpAddr,
    pub owner: Option<i64>,
    pub dedicated: bool,
}

impl Subject {
    pub fn scope(self, address: IpAddr) -> GrantScope {
        GrantScope {
            address: address.to_canonical(),
            owner: match self {
                Self::Owner(user) => Some(user),
                Self::Presented { .. } => None,
            },
            dedicated: matches!(self, Self::Presented { dedicated: true }),
        }
    }
}

pub fn networks(entries: Vec<String>) -> Option<Vec<String>> {
    if entries.len() > 64 {
        return None;
    }
    entries
        .into_iter()
        .map(|raw| {
            let net = raw
                .parse::<IpNet>()
                .or_else(|_| raw.parse::<std::net::IpAddr>().map(IpNet::from))
                .ok()?;
            // Reject non-canonical addresses instead of silently extending access to a subnet.
            (net == net.trunc() && net.addr() == net.addr().to_canonical()).then(|| net.to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_bits_are_not_silently_discarded() {
        assert_eq!(
            networks(vec!["192.0.2.1".into()]),
            Some(vec!["192.0.2.1/32".into()])
        );
        assert!(networks(vec!["192.0.2.1/24".into()]).is_none());
        assert!(networks(vec!["2001:db8::/32".into()]).is_some());
        assert!(networks(vec!["::ffff:192.0.2.1".into()]).is_none());
        assert!(networks(vec!["192.0.2.1".into(); 65]).is_none());
    }
}
