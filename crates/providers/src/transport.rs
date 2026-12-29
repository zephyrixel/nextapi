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
    client: reqwest::Client,
}

#[allow(dead_code)]
pub struct ResponseSource {
    response: reqwest::Response,
    remaining_bytes: u64,
}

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
    pub fn new(_timeout: Duration) -> Result<Self, TransportFailure> {
        todo!()
    }

    pub async fn connect(
        &self,
        _policy: &EndpointPolicy,
        _request: Payload,
    ) -> Result<ResponseSource, TransportFailure> {
        todo!()
    }
}
