use inference::{ProxyPolicy, Transport};
use std::time::Duration;
use wire::Payload;

pub struct EndpointPolicy {
    pub destination: String,
    pub allowed_hosts: Vec<String>,
    pub proxy: ProxyPolicy,
    pub transport: Transport,
    pub max_redirects: u8,
    pub deadline: Duration,
    pub response_limit: u64,
}

#[allow(dead_code)]
pub struct Network {
    pub(crate) client: reqwest::Client,
}

#[allow(dead_code)]
pub struct ResponseSource {
    response: reqwest::Response,
    remaining_bytes: u64,
}

#[derive(Debug)]
pub enum TransportFailure {
    TargetDenied,
    AddressDenied,
    ProxyUnavailable,
    RedirectDenied,
    NotSent,
    Unknown,
    Timeout,
}

impl Network {
    fn builder(timeout: Duration) -> reqwest::ClientBuilder {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(timeout)
    }

    pub fn new(timeout: Duration) -> Result<Self, TransportFailure> {
        let client = Self::builder(timeout)
            .build()
            .map_err(|_| TransportFailure::NotSent)?;
        Ok(Self { client })
    }

    pub async fn connect(
        &self,
        _policy: &EndpointPolicy,
        _request: Payload,
    ) -> Result<ResponseSource, TransportFailure> {
        todo!()
    }
}

#[cfg(test)]
mod tests;
