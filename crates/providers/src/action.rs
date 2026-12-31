use crate::{
    connector::{Failure, Request, status},
    oauth::{Provider, Tokens},
    transport::{Decoder, Exchange},
};
use reqwest::Method;
use wire::native::action::{Action, Cache, Kind, Parser, Search};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connector {
    pub(crate) url: String,
    pub(crate) authorization: String,
    pub(crate) groups: Vec<i64>,
    pub(crate) quota: u32,
}

impl Provider {
    pub fn search_quota(&self, group: i64) -> Option<u32> {
        let c = self.config.search.as_ref()?;
        c.groups.contains(&group).then_some(c.quota)
    }
    pub async fn test_search(&self) -> Result<(), crate::oauth::Error> {
        let connector = self
            .config
            .search
            .as_ref()
            .ok_or(crate::oauth::Error::Denied)?;
        let req = self
            .client
            .get(&connector.url)
            .header("authorization", &connector.authorization);
        let response = crate::oauth::read(req).await?;
        if response["status"] != "ok" {
            return Err(crate::oauth::Error::Invalid);
        }
        Ok(())
    }
    pub(crate) async fn action(
        &self,
        tokens: &Tokens,
        request: &Request,
        a: &Action,
    ) -> Result<Exchange, Failure> {
        let resource;
        let (method, path) = match a.kind {
            Kind::Tts | Kind::Stt | Kind::Realtime => return Err(Failure::NotSent),
            Kind::SystemOne => (Method::POST, "/v1/systemone"),
            Kind::Interaction => (Method::POST, "/v1beta/interactions"),
            Kind::Cache(Cache::Create) => (Method::POST, "/v1beta/cachedContents"),
            Kind::Cache(op) => {
                let name = a.remote.as_deref().ok_or(Failure::NotSent)?;
                resource = format!("/v1beta/{name}");
                match op {
                    Cache::Get => (Method::GET, resource.as_str()),
                    Cache::Update => (Method::PATCH, resource.as_str()),
                    Cache::Delete => (Method::DELETE, resource.as_str()),
                    Cache::Create => return Err(Failure::NotSent),
                }
            }
            Kind::Search(Search::Alpha) if self.direct() => (Method::POST, "/v1/alpha/search"),
            Kind::Search(Search::Alpha) => (Method::POST, "/backend-api/codex/alpha/search"),
            Kind::Search(_) => (Method::POST, "/v1/responses"),
        };
        let mut url = self.api.join(path).map_err(|_| Failure::NotSent)?;
        if a.kind == Kind::Cache(Cache::Update) {
            url.query_pairs_mut()
                .append_pair("updateMask", "expireTime");
        }
        let has_body = method == Method::POST || method == Method::PATCH;
        let mut builder = if a.proxy {
            let c = self.config.search.as_ref().ok_or(Failure::NotSent)?;
            self.client
                .post(&c.url)
                .header("authorization", &c.authorization)
        } else {
            self.authorized(self.client.request(method, url), tokens)
        }
        .header("accept", "application/json")
        .timeout(std::time::Duration::from_secs(110));
        if has_body {
            builder = builder
                .header("content-type", "application/json")
                .body(request.body.clone())
        }
        let response = builder.send().await.map_err(|e| {
            if e.is_connect() || e.is_builder() {
                Failure::NotSent
            } else if e.is_timeout() {
                Failure::Timeout
            } else {
                Failure::Invalid
            }
        })?;
        status(&response)?;
        Exchange::wrapped(
            response,
            Decoder::Action(Parser::new(request.upstream())),
            false,
            None,
            None,
        )
        .map_err(|_| Failure::Invalid)
    }
}
