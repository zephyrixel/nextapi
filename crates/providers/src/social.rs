//! Native identity exchanges use the operator's endpoints. No upstream token,
//! union ID, email or nickname is used for cross-application account linking.
use super::{Error, Platform, Provider, read};
use serde_json::{Value, json};
impl Platform {
    pub(super) fn wechat(self) -> bool {
        matches!(
            self,
            Self::WechatOpen | Self::WechatOfficial | Self::WechatMobile
        )
    }
    pub(super) fn channel(self) -> Option<&'static str> {
        match self {
            Self::WechatOpen => Some("wechat_open"),
            Self::WechatOfficial => Some("wechat_official"),
            Self::WechatMobile => Some("wechat_mobile"),
            Self::Dingtalk => Some("dingtalk"),
            _ => None,
        }
    }
}
pub struct External {
    pub subject: String,
    pub display: Option<String>,
    pub organization: Option<(String, Value)>,
}
fn field<'a>(body: &'a Value, key: &str) -> Result<&'a str, Error> {
    body[key]
        .as_str()
        .filter(|v| !v.trim().is_empty() && v.len() <= 255 && !v.contains(char::is_control))
        .ok_or(Error::Denied)
}
impl Provider {
    pub fn social(&self) -> bool {
        self.config.platform.channel().is_some()
    }
    pub async fn identity(
        &self,
        code: &str,
        state: &str,
        verifier: &str,
    ) -> Result<External, Error> {
        if code.trim().is_empty() || code.len() > 4096 {
            return Err(Error::Invalid);
        }
        let c = &self.config;
        if c.platform.wechat() {
            let secret = c.client_secret.as_deref().ok_or(Error::Invalid)?;
            let token = read(self.client.get(&c.token_url).query(&[
                ("appid", c.client_id.as_str()),
                ("secret", secret),
                ("code", code),
                ("grant_type", "authorization_code"),
            ]))
            .await?;
            if token.get("errcode").is_some_and(|n| n != 0) {
                return Err(Error::Denied);
            }
            let subject = field(&token, "openid")?.to_owned();
            let access = field(&token, "access_token")?;
            let display = if c.scope == "snsapi_base" {
                None
            } else {
                let profile = read(
                    self.client
                        .get(self.resource.clone())
                        .query(&[("access_token", access), ("openid", &subject)]),
                )
                .await?;
                if field(&profile, "openid")? != subject {
                    return Err(Error::Denied);
                }
                field(&profile, "nickname")
                    .ok()
                    .filter(|v| v.len() <= 128)
                    .map(String::from)
            };
            return Ok(External {
                subject,
                display,
                organization: None,
            });
        }
        if c.platform == Platform::Dingtalk {
            let token = read(self.client.post(&c.token_url).json(
                &json!({"clientId":c.client_id,"clientSecret":c.client_secret,
              "grantType":"authorization_code","code":code}),
            ))
            .await?;
            let corp = field(&token, "corpId")?;
            if !c.organizations.iter().any(|org| org == corp) {
                return Err(Error::Denied);
            }
            let profile = read(
                self.client
                    .get(self.resource.clone())
                    .header("x-acs-dingtalk-access-token", field(&token, "accessToken")?),
            )
            .await?;
            let union = field(&profile, "unionId")?;
            let mut attrs = json!({});
            for key in &c.organization_fields {
                let value = &profile[key];
                if value.as_str().is_some_and(|s| s.len() <= 256)
                    || value
                        .as_array()
                        .is_some_and(|a| a.len() <= 100 && a.iter().all(Value::is_u64))
                {
                    attrs[key] = value.clone();
                }
            }
            let subject = serde_json::to_string(&(corp, union)).map_err(|_| Error::Invalid)?;
            return Ok(External {
                subject,
                display: field(&profile, "nick")
                    .ok()
                    .filter(|v| v.len() <= 128)
                    .map(String::from),
                organization: Some((corp.into(), attrs)),
            });
        }
        let tokens = self.exchange(code, state, verifier).await?;
        let (subject, display) = self.subject(&tokens).await?;
        Ok(External {
            subject,
            display,
            organization: None,
        })
    }
}
