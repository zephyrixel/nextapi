//! One registration policy per site. Only the public widget reaches the browser.
use aliyun_captcha_rust_sdk::{
    AliyunCaptchaClient, CaptchaEndpoint, VerifyIntelligentCaptchaRequest,
};
use application::registration::{ChallengeProvider, Region};
use serde::Deserialize;

#[cfg(test)]
mod tests;
use std::{net::IpAddr, time::Duration};
use tencent_cloud_common::{
    Credential, HttpClientOptions, SdkClient, SdkRequest, build_http_client,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turnstile {
    pub site_key: String,
    secret: String,
    verify_url: Option<String>,
}

impl Turnstile {
    fn valid(&self, local: bool) -> bool {
        !self.site_key.trim().is_empty()
            && !self.secret.trim().is_empty()
            && match self.verify_url.as_deref() {
                Some(url) => local && outbound::endpoint(url, true).is_some(),
                None => !local,
            }
    }

    /// Siteverify consumes a token once. Accept the registration action for the site host.
    async fn verify_signup(
        &self,
        client: &reqwest::Client,
        origin: &str,
        response: Option<&str>,
    ) -> bool {
        let Some(token) = response.filter(|s| !s.is_empty() && s.len() <= 2048) else {
            return false;
        };
        let Ok(url) = reqwest::Url::parse(origin) else {
            return false;
        };
        let endpoint = self
            .verify_url
            .as_deref()
            .unwrap_or("https://challenges.cloudflare.com/turnstile/v0/siteverify");
        let Ok(reply) = client
            .post(endpoint)
            .form(&[("secret", self.secret.as_str()), ("response", token)])
            .send()
            .await
        else {
            return false;
        };
        if !reply.status().is_success() {
            return false;
        }
        #[derive(Deserialize)]
        struct Verification {
            success: bool,
            hostname: String,
            action: String,
        }
        reply.json::<Verification>().await.is_ok_and(|v| {
            v.success && v.action == "register" && Some(v.hostname.as_str()) == url.host_str()
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "provider", rename_all = "snake_case", deny_unknown_fields)]
pub enum Cloud {
    Tencent {
        app_id: u64,
        app_secret_key: String,
        secret_id: String,
        secret_key: String,
    },
    Aliyun {
        region: ConfigRegion,
        prefix: String,
        scene_id: String,
        access_key_id: String,
        access_key_secret: String,
    },
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfigRegion {
    Cn,
    Sgp,
}

impl From<ConfigRegion> for Region {
    fn from(region: ConfigRegion) -> Self {
        match region {
            ConfigRegion::Cn => Self::Cn,
            ConfigRegion::Sgp => Self::Sgp,
        }
    }
}

enum Verifier {
    Tencent {
        client: SdkClient,
        app_id: u64,
        app_secret_key: String,
    },
    Aliyun {
        client: AliyunCaptchaClient,
        region: Region,
        prefix: String,
        scene_id: String,
    },
}

const INVALID: &str = "invalid registration challenge";

impl Cloud {
    fn configure(self, http: &reqwest::Client) -> Result<Verifier, &'static str> {
        match self {
            Self::Tencent {
                app_id,
                app_secret_key,
                secret_id,
                secret_key,
            } => {
                if app_id == 0
                    || [&app_secret_key, &secret_id, &secret_key]
                        .iter()
                        .any(|s| s.trim().is_empty())
                {
                    return Err(INVALID);
                }
                let http = build_http_client(&HttpClientOptions {
                    redirect_none: true,
                    timeout: Some(Duration::from_secs(8)),
                    ..Default::default()
                })
                .map_err(|_| INVALID)?;
                let client = SdkClient::builder()
                    .credential(Credential::new(secret_id, secret_key))
                    .endpoint("captcha.tencentcloudapi.com")
                    .client_name("nextapi")
                    .http_client(http)
                    .build()
                    .map_err(|_| INVALID)?;
                Ok(Verifier::Tencent {
                    client,
                    app_id,
                    app_secret_key,
                })
            }
            Self::Aliyun {
                region,
                prefix,
                scene_id,
                access_key_id,
                access_key_secret,
            } => {
                if [&prefix, &scene_id, &access_key_id, &access_key_secret]
                    .iter()
                    .any(|s| s.trim().is_empty())
                {
                    return Err(INVALID);
                }
                let region = Region::from(region);
                let endpoint = match region {
                    Region::Cn => CaptchaEndpoint::CnIpv4,
                    Region::Sgp => CaptchaEndpoint::SgpIpv4,
                };
                let client = AliyunCaptchaClient::new(access_key_id, access_key_secret, endpoint)
                    .map_err(|_| INVALID)?
                    .with_http_client(http.clone());
                Ok(Verifier::Aliyun {
                    client,
                    region,
                    prefix,
                    scene_id,
                })
            }
        }
    }
}

impl Verifier {
    async fn verify_signup(&self, response: Option<&str>, ip: IpAddr) -> bool {
        let Some(proof) = response.filter(|s| !s.trim().is_empty() && s.len() <= 8192) else {
            return false;
        };
        self.verify(proof, ip).await
    }

    fn widget(&self) -> ChallengeProvider {
        match self {
            Self::Tencent { app_id, .. } => ChallengeProvider::Tencent {
                app_id: app_id.to_string(),
            },
            Self::Aliyun {
                region,
                prefix,
                scene_id,
                ..
            } => ChallengeProvider::Aliyun {
                region: *region,
                prefix: prefix.clone(),
                scene_id: scene_id.clone(),
            },
        }
    }

    pub async fn verify(&self, response: &str, ip: IpAddr) -> bool {
        match self {
            Self::Tencent {
                client,
                app_id,
                app_secret_key,
            } => {
                let Ok(proof) = serde_json::from_str::<Ticket>(response) else {
                    return false;
                };
                if proof.ticket.is_empty() || proof.randstr.is_empty() {
                    return false;
                }
                let request = SdkRequest::builder()
                    .service("captcha")
                    .action("DescribeCaptchaResult")
                    .version("2019-07-22")
                    .payload(serde_json::json!({
                        "CaptchaType": 9, "CaptchaAppId": app_id, "AppSecretKey": app_secret_key,
                        "UserIp": ip.to_string(), "Ticket": proof.ticket, "Randstr": proof.randstr,
                    }))
                    .build();
                // DescribeCaptchaResult accepts only 1, even for a successful API call.
                client
                    .execute::<_, Verdict>(request)
                    .await
                    .is_ok_and(|v| v.data().captcha_code == 1)
            }
            Self::Aliyun {
                client, scene_id, ..
            } => {
                let request =
                    VerifyIntelligentCaptchaRequest::new(response).with_scene_id(scene_id);
                client
                    .verify(request)
                    .await
                    .is_ok_and(|v| v.success && v.result.is_some_and(|result| result.verify_result))
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ticket<'a> {
    ticket: &'a str,
    randstr: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Verdict {
    captcha_code: i64,
}

pub struct Signup {
    client: reqwest::Client,
    turnstile: Option<Turnstile>,
    captcha: Option<Verifier>,
}

impl Signup {
    pub fn new(
        client: reqwest::Client,
        turnstile: Option<Turnstile>,
        captcha: Option<Cloud>,
        local: bool,
    ) -> Result<Self, &'static str> {
        if (captcha.is_some() && (local || turnstile.is_some()))
            || turnstile.as_ref().is_some_and(|t| !t.valid(local))
        {
            return Err("invalid mail configuration");
        }
        let captcha = captcha.map(|c| c.configure(&client)).transpose()?;
        Ok(Self {
            client,
            turnstile,
            captcha,
        })
    }
    pub fn site_key(&self) -> Option<String> {
        self.turnstile.as_ref().map(|t| t.site_key.clone())
    }
    pub fn presentation(&self) -> Option<ChallengeProvider> {
        self.captcha.as_ref().map(Verifier::widget)
    }
    async fn verify(&self, origin: &str, ip: IpAddr, response: Option<&str>) -> bool {
        if let Some(captcha) = &self.captcha {
            captcha.verify_signup(response, ip).await
        } else if let Some(turnstile) = &self.turnstile {
            turnstile
                .verify_signup(&self.client, origin, response)
                .await
        } else {
            true
        }
    }
    pub(crate) async fn signup(
        &self,
        origin: &str,
        ip: IpAddr,
        response: Option<&str>,
    ) -> Result<(), application::write::Failure> {
        self.verify(origin, ip, response)
            .await
            .then_some(())
            .ok_or(application::write::Failure::Forbidden)
    }
}
