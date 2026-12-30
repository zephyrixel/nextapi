use crate::oauth::{Error, Provider, Tokens, read};
use chrono::{DateTime, Utc};

impl Provider {
    /// Project only configured aliases. A partial page cannot replace a directory.
    pub async fn directory(&self, tokens: &Tokens) -> Result<Vec<String>, Error> {
        let url = self.config.models_url.as_ref().ok_or(Error::Denied)?;
        if self.config.platform == crate::oauth::Platform::Antigravity {
            let request = self
                .client
                .post(url)
                .json(&serde_json::json!({"project":self.config.project}));
            let value = read(self.authorized(request, tokens)).await?;
            if value.get("error").is_some() || value.get("nextPageToken").is_some_and(|v| v != "") {
                return Err(Error::Invalid);
            }
            let names = value["models"].as_object().ok_or(Error::Invalid)?;
            return Ok(self
                .models()
                .iter()
                .filter(|(_, m)| names.contains_key(&m.upstream))
                .map(|(k, _)| k.clone())
                .collect());
        }
        let request = self.client.get(url);
        let request = if self.config.platform == crate::oauth::Platform::Bedrock {
            crate::bedrock::sign(
                request,
                self.config.region.as_deref().ok_or(Error::Invalid)?,
                tokens,
                &[],
            )?
        } else {
            self.authorized(request, tokens)
        };
        let value = read(request).await?;
        if value["has_more"] == true
            || value.get("nextPageToken").is_some_and(|v| v != "")
            || value.get("nextToken").is_some_and(|v| v != "")
            || value.get("error").is_some()
        {
            return Err(Error::Invalid);
        }
        let names = value["data"]
            .as_array()
            .or_else(|| value["models"].as_array())
            .or_else(|| value["modelSummaries"].as_array())
            .ok_or(Error::Invalid)?
            .iter()
            .map(|item| {
                item["id"]
                    .as_str()
                    .or_else(|| item["name"].as_str())
                    .or_else(|| item["modelId"].as_str())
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
    /// Authenticated observations keep monetary balances separate from percentages.
    pub async fn quota(&self, tokens: &Tokens) -> Result<crate::Quota, Error> {
        let url = self.config.quota_url.as_ref().ok_or(Error::Denied)?;
        let value = read(self.authorized(self.client.get(url), tokens)).await?;
        if value.get("error").is_some_and(|e| !e.is_null()) {
            return Err(Error::Invalid);
        }
        if self.config.platform != crate::oauth::Platform::Openai {
            return crate::quota::parse(&self.config, &value).ok_or(Error::Invalid);
        }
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
        Ok(crate::Quota::percent(100.0 - used as f64, reset))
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
