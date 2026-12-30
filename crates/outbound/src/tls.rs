//! Named ClientHello preferences. Only the TLS backend's verified suites and
//! groups may be selected. There is no interface for custom trust or raw bytes.
use rustls::{ClientConfig, RootCertStore, crypto::aws_lc_rs, version};
use serde::Deserialize;
use std::time::Duration;
use url::Url;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TlsProfile {
    cipher_suites: Vec<u16>,
    groups: Vec<u16>,
    #[serde(default)]
    tls13_only: bool,
    #[serde(default)]
    http2: bool,
}

fn select<T: Copy>(ids: &[u16], all: &[T], number: impl Fn(&T) -> u16) -> Option<Vec<T>> {
    if ids.is_empty() || ids.len() > all.len() {
        return None;
    }
    ids.iter()
        .enumerate()
        .map(|(index, id)| {
            if ids[..index].contains(id) {
                return None;
            }
            all.iter().find(|entry| number(entry) == *id).copied()
        })
        .collect()
}

impl TlsProfile {
    fn config(&self) -> Option<ClientConfig> {
        let mut crypto = aws_lc_rs::default_provider();
        crypto.cipher_suites = select(&self.cipher_suites, &crypto.cipher_suites, |c| {
            c.suite().into()
        })?;
        crypto.kx_groups = select(&self.groups, &crypto.kx_groups, |g| g.name().into())?;
        if !crypto.cipher_suites.iter().any(|s| s.tls13().is_some())
            || self.tls13_only && crypto.cipher_suites.iter().any(|s| s.tls13().is_none())
        {
            return None;
        }
        let versions: &[_] = if self.tls13_only {
            &[&version::TLS13]
        } else {
            &[&version::TLS13, &version::TLS12]
        };
        let mut config = ClientConfig::builder_with_provider(crypto.into())
            .with_protocol_versions(versions)
            .ok()?
            .with_root_certificates(RootCertStore::from_iter(
                webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
            ))
            .with_no_client_auth();
        if self.http2 {
            config.alpn_protocols.push(b"h2".to_vec());
        }
        config.alpn_protocols.push(b"http/1.1".to_vec());
        Some(config)
    }

    pub fn client(&self, timeout: Duration, proxy: Option<Url>) -> Option<reqwest::Client> {
        let proxy = proxy.map(reqwest::Proxy::all).transpose().ok()?;
        super::build(timeout, proxy, Some(self.config()?)).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_supported_suites_and_groups_only() {
        let mut profile = TlsProfile {
            cipher_suites: vec![0x1303, 0x1301],
            groups: vec![23, 29],
            tls13_only: true,
            http2: true,
        };
        let config = profile.config().unwrap();
        assert_eq!(config.alpn_protocols[0], b"h2");
        let provider = config.crypto_provider();
        assert_eq!(u16::from(provider.cipher_suites[0].suite()), 0x1303);
        assert_eq!(u16::from(provider.kx_groups[0].name()), 23);
        for ids in [vec![], vec![23, 23], vec![0]] {
            profile.groups = ids;
            assert!(profile.config().is_none());
        }
        profile.groups = vec![29];
        profile.cipher_suites = vec![0xc02f];
        assert!(profile.config().is_none());
    }
}
