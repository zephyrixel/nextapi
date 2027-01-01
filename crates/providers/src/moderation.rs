use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

#[derive(Debug)]
pub enum DetectionError {
    Unsupported,
    Upstream,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetectorConfig {
    endpoint: String,
    credential: String,
    engine: String,
    models: Vec<String>,
    images: bool,
    #[serde(default)]
    questions: BTreeMap<String, String>,
}
pub struct Detector {
    config: DetectorConfig,
    client: reqwest::Client,
}
impl Detector {
    pub fn new(config: DetectorConfig, local: bool) -> std::result::Result<Self, &'static str> {
        if outbound::endpoint(&config.endpoint, local).is_none_or(|url| url.query().is_some())
            || config.credential.trim().is_empty()
            || config.models.is_empty()
            || !matches!(config.engine.as_str(), "moderation" | "typesafe" | "safety")
            || (config.engine == "typesafe" && (config.images || config.questions.is_empty()))
        {
            return Err("invalid moderation endpoint");
        }
        Ok(Self {
            config,
            client: outbound::client(Duration::from_secs(5)).map_err(|_| "moderation transport")?,
        })
    }
    pub fn engine(&self) -> &str {
        &self.config.engine
    }
    pub fn models(&self) -> &[String] {
        &self.config.models
    }
    pub fn images(&self) -> bool {
        self.config.images
    }

    pub async fn detect(
        &self,
        model: &str,
        content: &str,
        image: Option<&str>,
    ) -> Result<i32, DetectionError> {
        if !self.config.models.iter().any(|v| v == model) || image.is_some() && !self.config.images
        {
            return Err(DetectionError::Unsupported);
        }
        let payload = match self.engine() {
            "typesafe" => {
                let questions = self
                    .config
                    .questions
                    .iter()
                    .map(|(key, v)| (key, json!({"type":"noul","instructions":v})))
                    .collect::<BTreeMap<_, _>>();
                json!({"model":model,"state":content,"questions":questions})
            }
            "safety" => json!({"model":model,"text":content,"image":image}),
            _ => {
                if let Some(data) = image {
                    json!({"model":model,"input":[{"type":"image_url","image_url":{"url":data}}]})
                } else {
                    json!({"model":model,"input":content})
                }
            }
        };
        let mut reply = self
            .client
            .post(&self.config.endpoint)
            .bearer_auth(&self.config.credential)
            .json(&payload)
            .send()
            .await
            .map_err(|_| DetectionError::Upstream)?;
        if !reply.status().is_success() {
            return Err(DetectionError::Upstream);
        }
        let mut body = Vec::new();
        while let Some(bytes) = reply.chunk().await.map_err(|_| DetectionError::Upstream)? {
            if body.len() + bytes.len() > 65536 {
                return Err(DetectionError::Upstream);
            }
            body.extend_from_slice(&bytes);
        }
        let v: Value = serde_json::from_slice(&body).map_err(|_| DetectionError::Upstream)?;
        let scores = match self.engine() {
            "typesafe" => &v["answers"],
            "safety" => &v["scores"],
            _ => &v["results"][0]["category_scores"],
        }
        .as_object()
        .filter(|values| !values.is_empty())
        .ok_or(DetectionError::Upstream)?;
        if self.engine() == "typesafe"
            && self
                .config
                .questions
                .keys()
                .any(|k| !scores.contains_key(k))
        {
            return Err(DetectionError::Upstream);
        }
        let mut highest = 0;
        for value in scores.values() {
            let score = if self.engine() == "typesafe" {
                &value["noul"]
            } else {
                value
            };
            let score = score
                .as_f64()
                .filter(|s| (0.0..=1.0).contains(s))
                .ok_or(DetectionError::Upstream)?;
            highest = highest.max((score * 10000.0).round() as i32);
        }
        Ok(highest)
    }
}
