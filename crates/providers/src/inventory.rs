use crate::oauth::{Error, Provider, Tokens, read};
use chrono::{DateTime, Utc};

impl Provider {
    /// Project only configured aliases. A partial page cannot replace a directory.
    pub async fn directory(&self, tokens: &Tokens) -> Result<Vec<String>, Error> {
        let url = self.config.models_url.as_ref().ok_or(Error::Denied)?;
        let request = self.client.get(url).bearer_auth(&tokens.access_token);
        let value = read(self.headers(request)).await?;
        if value["has_more"] == true
            || value.get("nextPageToken").is_some_and(|v| v != "")
            || value.get("error").is_some()
        {
            return Err(Error::Invalid);
        }
        let names = value["data"]
            .as_array()
            .or_else(|| value["models"].as_array())
            .ok_or(Error::Invalid)?
            .iter()
            .map(|item| {
                item["id"]
                    .as_str()
                    .or_else(|| item["name"].as_str())
                    .filter(|id| !id.is_empty())
                    .map(|id| id.strip_prefix("models/").unwrap_or(id))
                    .ok_or(Error::Invalid)
            })
            .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
        Ok(self
            .models()
            .iter()
            .filter(|(_, m)| names.contains(m.upstream.as_str()))
            .map(|(alias, _)| alias.clone())
            .collect())
    }
    /// OpenAI plan usage. Missing data must never read as a zero balance.
    pub async fn quota(&self, tokens: &Tokens) -> Result<(i32, Option<DateTime<Utc>>), Error> {
        let url = self.config.quota_url.as_ref().ok_or(Error::Denied)?;
        let req = self.client.get(url).bearer_auth(&tokens.access_token);
        let value = read(self.headers(req)).await?;
        if let Some(id) = &self.config.personal_account
            && (value["account_id"] != *id
                || !matches!(
                    value["plan_type"].as_str(),
                    Some("free" | "plus" | "pro" | "go")
                ))
        {
            return Err(Error::Denied);
        }
        let window = &value["rate_limit"]["primary_window"];
        let used = window["used_percent"]
            .as_i64()
            .filter(|n| (0..=100).contains(n))
            .ok_or(Error::Invalid)?;
        let reset = window
            .get("reset_at")
            .map(|n| {
                n.as_i64()
                    .and_then(|s| DateTime::from_timestamp(s, 0))
                    .ok_or(Error::Invalid)
            })
            .transpose()?;
        if reset.is_some_and(|at| at <= Utc::now()) {
            return Err(Error::Invalid);
        }
        Ok((100 - used as i32, reset))
    }

    pub fn has_directory(&self) -> bool {
        self.config.models_url.is_some()
    }
    pub fn has_quota(&self) -> bool {
        self.config.quota_url.is_some()
    }
    pub fn personal(&self) -> bool {
        self.config.personal_account.is_some()
    }
}
