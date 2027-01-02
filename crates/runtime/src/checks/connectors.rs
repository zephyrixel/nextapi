use super::Connections;
use crate::Error;
use application::resources::connectors::{SEARCH_PROBE_LIMIT, Search, SearchAction, Usage};
use std::sync::Arc;

#[derive(Clone)]
pub struct SearchConnector {
    pub connections: Option<Arc<Connections>>,
    pub search: storage::PgSearch,
    pub waiting: Arc<storage::RedisWaitRoom>,
}

impl SearchConnector {
    pub async fn execute(self, request: Search) -> Result<Usage, Error> {
        let Search {
            provider,
            group,
            action,
        } = request;
        let client = self
            .connections
            .as_ref()
            .and_then(|c| c.oauth.get(&provider))
            .ok_or(Error::Missing)?;
        let quota = client.search_quota(group).ok_or(Error::Forbidden)?;
        match action {
            SearchAction::Inspect => {}
            SearchAction::Probe(actor) => {
                self.waiting
                    .throttle_subject("discovery", actor, SEARCH_PROBE_LIMIT)
                    .await?;
                client.test_search().await.map_err(|_| Error::Upstream)?;
            }
            SearchAction::Reset(write) => {
                self.search.reset_search(write, &provider, group).await?;
            }
        }
        let used = self.search.search_used(&provider, group).await?;
        Ok(Usage { quota, used })
    }
}
