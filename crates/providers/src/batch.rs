//! Managed one-output JSONL shards. File references are obtained from this
//! client's upload or from the exact remote job, never from a caller-supplied URI.
use crate::media::{Client, Failure, Result, json, read, send};
use Failure::{NotSent, Unknown};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{
    Method, RequestBuilder, Url,
    multipart::{Form, Part},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vertex {
    project: String,
    location: String,
    bucket: String,
    prefix: String,
}
fn segment(s: &str) -> bool {
    (1..=200).contains(&s.len())
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
impl Vertex {
    pub(crate) fn valid(&self) -> bool {
        [&self.project, &self.location, &self.bucket, &self.prefix]
            .iter()
            .all(|s| segment(s))
    }
    fn jobs(&self) -> String {
        format!(
            "projects/{}/locations/{}/batchPredictionJobs",
            self.project, self.location
        )
    }
    fn output(&self, id: i64) -> String {
        format!("{}/{id}/out/", self.prefix)
    }
}

pub enum State {
    Pending,
    Failed,
    Done(String),
}
pub struct Batch<'a> {
    client: &'a Client,
    vertex: Option<&'a Vertex>,
    id: i64,
}
impl Client {
    pub fn batch(&self, protocol: &str, id: i64) -> Result<Batch<'_>> {
        let vertex = match protocol {
            "gemini_batch" => None,
            "vertex_batch" => Some(self.provider.config.vertex.as_ref().ok_or(NotSent)?),
            _ => return Err(NotSent),
        };
        Ok(Batch {
            client: self,
            vertex,
            id,
        })
    }
}

impl Batch<'_> {
    fn object(&self, method: Method, name: Option<&str>, upload: bool) -> Result<RequestBuilder> {
        let v = self.vertex.ok_or(NotSent)?;
        let mut url = if self.client.provider.local {
            self.client.provider.resource.clone()
        } else {
            Url::parse("https://storage.googleapis.com/").map_err(|_| NotSent)?
        };
        url.set_path(&format!(
            "{}/storage/v1/b/{}/o",
            if upload { "/upload" } else { "" },
            v.bucket
        ));
        url.set_query(None);
        if let Some(name) = name {
            if !name.starts_with(&format!("{}/{}/", v.prefix, self.id))
                || !name.split('/').all(segment)
            {
                return Err(NotSent);
            }
            if upload {
                url.query_pairs_mut()
                    .append_pair("uploadType", "media")
                    .append_pair("name", name)
                    .append_pair("ifGenerationMatch", "0");
            } else {
                url.path_segments_mut().map_err(|_| NotSent)?.push(name);
            }
        }
        Ok(self
            .client
            .authorize(self.client.provider.client.request(method, url)))
    }

    pub async fn upload(&self, prompt: &str, source: Option<Vec<u8>>) -> Result<String> {
        let mut parts = vec![json!({"text":prompt})];
        if let Some(bytes) = source {
            parts.push(json!({"inlineData":{"mimeType":"image/png","data":STANDARD.encode(bytes)}}))
        }
        let mut data=serde_json::to_vec(&json!({"key":self.id.to_string(),"request":{
            "contents":[{"role":"user","parts":parts}],"generationConfig":{"responseModalities":["TEXT","IMAGE"],"imageConfig":{"aspectRatio":"1:1"}}
        }})).map_err(|_|NotSent)?;
        data.push(b'\n');
        if let Some(v) = self.vertex {
            let name = format!("{}/{}/input.jsonl", v.prefix, self.id);
            send(
                self.object(Method::POST, Some(&name), true)?
                    .header("content-type", "application/jsonl")
                    .body(data),
            )
            .await?;
            return Ok(name);
        }
        let meta = Part::text(
            json!({"file":{"displayName":self.id.to_string(),"mimeType":"application/jsonl"}})
                .to_string(),
        )
        .mime_str("application/json")
        .map_err(|_| NotSent)?;
        let file = Part::bytes(data)
            .file_name("input.jsonl")
            .mime_str("application/jsonl")
            .map_err(|_| NotSent)?;
        let reply = json(
            self.client
                .request(Method::POST, "/upload/v1beta/files")?
                .query(&[("uploadType", "multipart")])
                .multipart(Form::new().part("metadata", meta).part("file", file)),
        )
        .await?;
        file_name(reply["file"].get("name").unwrap_or(&reply["name"]))
    }
    pub async fn submit(&self, model: &str, input: &str) -> Result<String> {
        let (path, body, prefix) = if let Some(v) = self.vertex {
            let jobs = v.jobs();
            (
                format!("/v1/{jobs}"),
                json!({"displayName":format!("image-{}",self.id),
                    "model":format!("publishers/google/models/{model}"),
                    "inputConfig":{"instancesFormat":"jsonl","gcsSource":{"uris":[format!("gs://{}/{input}",v.bucket)]}},
                    "outputConfig":{"predictionsFormat":"jsonl","gcsDestination":{"outputUriPrefix":format!("gs://{}/{}",v.bucket,v.output(self.id))}}
                }),
                jobs,
            )
        } else {
            (
                format!("/v1beta/models/{model}:batchGenerateContent"),
                json!({"batch":{
                    "displayName":self.id.to_string(),"inputConfig":{"fileName":input}
                }}),
                "batches".into(),
            )
        };
        let reply = json(self.client.request(Method::POST, &path)?.json(&body)).await?;
        let name = reply["name"].as_str().ok_or(Unknown)?;
        if !name
            .strip_prefix(&format!("{prefix}/"))
            .is_some_and(segment)
        {
            return Err(Unknown);
        }
        Ok(name.to_owned())
    }

    pub async fn status(&self, name: &str) -> Result<State> {
        let version = if self.vertex.is_some() {
            "v1"
        } else {
            "v1beta"
        };
        let reply = json(
            self.client
                .request(Method::GET, &format!("/{version}/{name}"))?,
        )
        .await?;
        if reply["name"] != name {
            return Err(Unknown);
        }
        let state = reply["state"]
            .as_str()
            .or_else(|| reply["metadata"]["state"].as_str());
        match state {
            Some("JOB_STATE_FAILED" | "JOB_STATE_CANCELLED" | "JOB_STATE_EXPIRED") => {
                return Ok(State::Failed);
            }
            Some("JOB_STATE_SUCCEEDED") => {}
            _ => return Ok(State::Pending),
        }
        if let Some(v) = self.vertex {
            let prefix = v.output(self.id);
            let res = json(
                self.object(Method::GET, None, false)?
                    .query(&[("prefix", prefix.as_str())]),
            )
            .await?;
            if res.get("nextPageToken").is_some() {
                return Err(Unknown);
            }
            let mut files = res["items"]
                .as_array()
                .ok_or(Unknown)?
                .iter()
                .filter_map(|entry| entry["name"].as_str())
                .filter(|s| {
                    s.starts_with(&prefix) && s.ends_with(".jsonl") && s.split('/').all(segment)
                });
            let file = files.next().ok_or(Unknown)?;
            if files.next().is_some() {
                return Err(Unknown);
            }
            return Ok(State::Done(file.to_owned()));
        }
        let output = reply["dest"]
            .get("fileName")
            .or_else(|| reply["response"].get("responsesFile"))
            .or_else(|| reply["metadata"]["output"].get("responsesFile"))
            .ok_or(Unknown)?;
        Ok(State::Done(file_name(output)?))
    }
    pub async fn result(&self, output: &str) -> Result<Vec<u8>> {
        let request = if self.vertex.is_some() {
            self.object(Method::GET, Some(output), false)?
                .query(&[("alt", "media")])
        } else {
            self.client
                .request(Method::GET, &format!("/download/v1beta/{output}:download"))?
                .query(&[("alt", "media")])
        };
        let bytes = read(send(request).await?, 14 * 1024 * 1024).await?;
        let record: Value = serde_json::from_slice(&bytes).map_err(|_| Unknown)?;
        if record["key"].as_str().and_then(|s| s.parse::<i64>().ok()) != Some(self.id) {
            return Err(Unknown);
        }
        let parts = record["response"]["candidates"][0]["content"]["parts"]
            .as_array()
            .ok_or(Unknown)?;
        let mut images = parts
            .iter()
            .filter_map(|p| p.get("inlineData").or_else(|| p.get("inline_data")));
        let image = images.next().ok_or(Unknown)?;
        if images.next().is_some()
            || image
                .get("mimeType")
                .or_else(|| image.get("mime_type"))
                .and_then(Value::as_str)
                != Some("image/png")
        {
            return Err(Unknown);
        }
        STANDARD
            .decode(image["data"].as_str().ok_or(Unknown)?)
            .map_err(|_| Unknown)
    }
    pub async fn delete(&self, name: &str) -> Result<()> {
        let request = if self.vertex.is_some() {
            self.object(Method::DELETE, Some(name), false)?
        } else {
            self.client
                .request(Method::DELETE, &format!("/v1beta/{name}"))?
        };
        let status = request.send().await.map_err(|_| Unknown)?.status();
        if status.is_success() || status == reqwest::StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(Unknown)
        }
    }
}
fn file_name(value: &Value) -> Result<String> {
    let name = value.as_str().ok_or(Unknown)?;
    name.strip_prefix("files/")
        .filter(|s| segment(s))
        .ok_or(Unknown)?;
    Ok(name.to_owned())
}
