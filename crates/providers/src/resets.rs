//! Manual Claude reset. Never route a grant or organization supplied by a browser.
use crate::oauth::{Error, Provider, Tokens, read};
use chrono::Utc;
use serde_json::json;

pub struct Credit {
    pub grant: String,
    pub remaining: u32,
}

impl Provider {
    pub async fn credit(&self, tokens: &Tokens) -> Result<Option<Credit>, Error> {
        if self.upstream() != Some("claude") || self.setup_only() || self.direct() {
            return Err(Error::Denied);
        }
        let url = self
            .api
            .join("/api/oauth/usage?cedar_ember=1&skip_spend=1")
            .map_err(|_| Error::Invalid)?;
        let usage = read(self.authorized(self.client.get(url), tokens)).await?;
        let block = &usage["cedar_ember"];
        if block["eligible"] != true || block["at_limit"] != true {
            return Ok(None);
        }
        let now = Utc::now();
        let time = |v: &serde_json::Value| -> Result<Option<chrono::DateTime<Utc>>, Error> {
            serde_json::from_value(v.clone()).map_err(|_| Error::Invalid)
        };
        if time(&block["cooldown_until"])?.is_some_and(|end| end > now) {
            return Ok(None);
        }
        let Some(id) = block["next_grant_id"].as_str() else {
            return Ok(None);
        };
        let Some(g) = block["grants"]
            .as_array()
            .and_then(|rows| rows.iter().find(|g| g["id"] == id))
        else {
            return Ok(None);
        };
        if g["usable_now"] != true
            || g["paused"] == true
            || id.is_empty()
            || id.len() > 40
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            || time(&g["starts_at"])?.is_some_and(|t| t > now)
            || time(&g["ends_at"])?.is_some_and(|t| t <= now)
        {
            return Ok(None);
        }
        let remaining =
            serde_json::from_value(g["resets_left"].clone()).map_err(|_| Error::Invalid)?;
        Ok((remaining > 0).then(|| Credit {
            grant: id.to_owned(),
            remaining,
        }))
    }

    pub async fn redeem(
        &self,
        tokens: &Tokens,
        credit: Credit,
        request_id: &str,
    ) -> Result<&'static str, Error> {
        let profile = self
            .api
            .join("/api/oauth/profile")
            .map_err(|_| Error::Invalid)?;
        let profile = read(self.authorized(self.client.get(profile), tokens)).await?;
        let org = profile["organization"]["uuid"]
            .as_str()
            .filter(|org| {
                !org.is_empty()
                    && org.len() <= 64
                    && org.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
            .ok_or(Error::Invalid)?;
        let url = self
            .api
            .join(&format!("/api/organizations/{org}/reset_rate_limits"))
            .map_err(|_| Error::Invalid)?;
        let response = read(self.authorized(self.client.post(url), tokens).json(&json!({
            "program":"cedar_ember","grant_id":credit.grant,"request_id":request_id
        })))
        .await?;
        if matches!(
            response["reason"].as_str(),
            Some("reset_unconfirmed" | "stamp_indeterminate")
        ) {
            return Ok("review");
        }
        Ok([
            "reset",
            "already_used",
            "not_limited",
            "cooldown",
            "ineligible",
        ]
        .into_iter()
        .find(|outcome| response["result"] == *outcome)
        .unwrap_or("review"))
    }
}
