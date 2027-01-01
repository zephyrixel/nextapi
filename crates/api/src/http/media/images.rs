use crate::http::{boundary::InflationLimit, error::Error};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use utoipa::ToSchema;

#[derive(Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Generation {
    pub model: String,
    pub prompt: String,
    pub n: Option<u8>,
    pub size: Option<String>,
    #[serde(skip)]
    pub source: Option<Vec<u8>>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageTool {
    model: String,
    input: String,
    tools: [Tool; 1],
}
#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Tool {
    ImageGeneration { size: Option<String> },
}

impl ImageTool {
    pub fn generation(self) -> Generation {
        let [Tool::ImageGeneration { size }] = self.tools;
        Generation {
            model: self.model,
            prompt: self.input,
            n: Some(1),
            size,
            source: None,
        }
    }
}

pub async fn edit(
    inflating: &InflationLimit,
    mut multipart: axum::extract::Multipart,
    clean: impl AsyncFnOnce(Vec<u8>) -> Result<Vec<u8>, Error>,
) -> Result<Generation, Error> {
    let _permit = inflating.0.try_acquire().map_err(|_| Error::Capacity)?;
    let mut source = None;
    let mut fields = std::collections::BTreeMap::new();
    let read = async {
        while let Some(mut field) = multipart
            .next_field()
            .await
            .map_err(|_| Error::InvalidInput)?
        {
            let name = field.name().ok_or(Error::InvalidInput)?.to_string();
            let image = name == "image";
            if image && (source.is_some() || field.content_type() != Some("image/png"))
                || !image
                    && (!matches!(name.as_str(), "model" | "prompt" | "size" | "n")
                        || fields.contains_key(&name))
            {
                return Err(Error::InvalidInput);
            }
            let limit = if image { 8 * 1024 * 1024 } else { 4096 };
            let mut data = Vec::new();
            while let Some(chunk) = field.chunk().await.map_err(|_| Error::InvalidInput)? {
                if data.len() + chunk.len() > limit {
                    return Err(Error::InvalidInput);
                }
                data.extend_from_slice(&chunk);
            }
            if image {
                source = Some(data)
            } else {
                fields.insert(
                    name,
                    String::from_utf8(data).map_err(|_| Error::InvalidInput)?,
                );
            }
        }
        Ok(())
    };
    tokio::time::timeout(Duration::from_secs(30), read)
        .await
        .map_err(|_| Error::Timeout)??;
    let image = clean(source.ok_or(Error::InvalidInput)?).await?;
    Ok(Generation {
        model: fields.remove("model").ok_or(Error::InvalidInput)?,
        prompt: fields.remove("prompt").ok_or(Error::InvalidInput)?,
        size: fields.remove("size"),
        n: fields
            .remove("n")
            .map(|n| n.parse())
            .transpose()
            .map_err(|_| Error::InvalidInput)?,
        source: Some(image),
    })
}

pub fn accepted(id: i64) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    (
        axum::http::StatusCode::ACCEPTED,
        axum::Json(serde_json::json!({"id":id.to_string()})),
    )
        .into_response()
}

pub fn generated(id: i64, data: Option<Vec<u8>>, tool: bool) -> axum::response::Response {
    use axum::{Json, response::IntoResponse as _};
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde_json::json;
    let Some(data) = data else {
        return accepted(id);
    };
    let data = STANDARD.encode(data);
    let at = chrono::Utc::now().timestamp();
    if tool {
        Json(json!({"id":id.to_string(),"object":"response","status":"completed","created_at":at,
            "output":[{"type":"image_generation_call","id":format!("{id}.0"),"status":"completed","result":data}]})).into_response()
    } else {
        Json(json!({"id":id.to_string(),"created":at,"data":[{"b64_json":data}]})).into_response()
    }
}

pub async fn zip(files: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, Error> {
    tokio::task::spawn_blocking(move || -> zip::result::ZipResult<Vec<u8>> {
        use std::io::{Cursor, Write};
        let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in files {
            output.start_file(name, options)?;
            output.write_all(&data)?;
        }
        Ok(output.finish()?.into_inner())
    })
    .await
    .map_err(|_| Error::Unavailable)?
    .map_err(|_| Error::Unavailable)
}

pub fn download(mime: &str, bytes: Vec<u8>) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    (
        [
            ("content-type", mime),
            ("content-disposition", "attachment"),
            ("content-security-policy", "default-src 'none'; sandbox"),
        ],
        bytes,
    )
        .into_response()
}
