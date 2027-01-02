//! Direct HTTP for operator-configured integrations. The resolver supplies the
//! checked addresses to the connection itself, including on later reconnects.
mod tls;
pub use tls::TlsProfile;

use reqwest::{
    Client,
    dns::{Addrs, Name, Resolve, Resolving},
};
use std::{io, net::IpAddr, sync::Arc, time::Duration};
use url::{Host, Url};

fn public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(ip) => !matches!(
            ip.octets(),
            [0 | 10 | 127 | 224.., ..]
                | [100, 64..=127, ..]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 0, 0 | 2, _]
                | [192, 88, 99, _]
                | [192, 168, ..]
                | [198, 18 | 19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
        ),
        // Global unicast only. Exclude transition, protocol and documentation prefixes.
        IpAddr::V6(ip) => {
            matches!(ip.segments(), [0x2000..=0x3fff, ..])
                && !matches!(
                    ip.segments(),
                    [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002, ..] | [0x3fff, 0..=0xfff, ..]
                )
        }
    }
}

struct PublicDns;

impl Resolve for PublicDns {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let addresses: Vec<_> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            if addresses.is_empty() || addresses.iter().any(|a| !public(a.ip())) {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied).into());
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

/// A loopback deployment is isolated from public providers, even over HTTPS.
pub fn endpoint(value: &str, local: bool) -> Option<Url> {
    validated_url(value, local, false)
}

/// Proxy clients accept a transport endpoint without an application path or query.
pub fn proxy_endpoint(value: &str, local: bool) -> Option<Url> {
    endpoint(value, local).filter(|url| url.path() == "/" && url.query().is_none())
}

/// The WebAuthn relying party may use localhost in a local browser. This host
/// must never become a permitted network destination for the server.
pub fn browser_url(value: &str, local: bool) -> Option<Url> {
    validated_url(value, local, true)
}

fn validated_url(value: &str, local: bool, browser: bool) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.port() == Some(0)
        || value.contains(['\\', '\n', '\r', '\t'])
    {
        return None;
    }
    let allowed = match url.host()? {
        Host::Domain("localhost") => local && browser,
        Host::Domain(_) => !local,
        Host::Ipv4(ip) if local => ip.is_loopback(),
        Host::Ipv6(ip) if local => ip.is_loopback(),
        Host::Ipv4(ip) => public(ip.into()),
        Host::Ipv6(ip) => public(ip.into()),
    };
    (allowed && (url.scheme() == "https" || local && url.scheme() == "http")).then_some(url)
}

pub fn client(timeout: Duration) -> Result<Client, reqwest::Error> {
    build(timeout, None, None)
}

/// Only operator-declared, validated proxy destinations. A configured proxy
/// is mandatory for every request made with this client, including refresh.
pub fn proxied(timeout: Duration, proxy: Url) -> Result<Client, reqwest::Error> {
    build(timeout, Some(reqwest::Proxy::all(proxy)?), None)
}

fn build(
    timeout: Duration,
    proxy: Option<reqwest::Proxy>,
    tls: Option<rustls::ClientConfig>,
) -> Result<Client, reqwest::Error> {
    let client = Client::builder().no_proxy();
    let client = match proxy {
        Some(proxy) => client.proxy(proxy),
        None => client,
    };
    // Existing integrations advertise only HTTP/1.1. A profile supplies its
    // own ALPN list and never changes DNS, redirects or the selected proxy.
    let client = match tls {
        None => client.http1_only(),
        Some(tls) => client.use_preconfigured_tls(tls),
    };
    client
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .dns_resolver(Arc::new(PublicDns))
        .connect_timeout(timeout.min(Duration::from_secs(5)))
        .timeout(timeout)
        .user_agent("NextAPI")
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relying_party_is_not_an_outbound_destination() {
        let callback = "http://localhost:9000/return";
        assert!(browser_url(callback, true).is_some());
        assert!(endpoint(callback, true).is_none());
        assert!(browser_url(callback, false).is_none());
        assert!(browser_url("http://localhost.invalid", true).is_none());
        assert!(browser_url("http://localhost:0", true).is_none());
    }

    #[test]
    fn literal_hosts_cannot_bypass_dns_policy() {
        for host in [
            "127.1",
            "0",
            "10.0.0.1",
            "100.64.1.1",
            "169.254.169.254",
            "[::ffff:127.0.0.1]",
            "[::1]",
            "[64:ff9b::1]",
            "[fc00::1]",
            "[2001:db8::1]",
        ] {
            assert!(endpoint(&format!("https://{host}/"), false).is_none());
        }
        assert!(endpoint("https://example.org", false).is_some());
        assert!(endpoint("http://[::1]", true).is_some());
    }

    #[tokio::test]
    async fn rejects_local_resolution() {
        let name = "localhost".parse().unwrap();
        assert!(PublicDns.resolve(name).await.is_err());
    }
}
