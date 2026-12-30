//! OpenAI image generation returns inline PNG. Never fetch provider-supplied URLs.
use crate::oauth::{Provider, Tokens};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::StatusCode;
use std::{io::Cursor, time::Duration};

const MAX_BYTES: usize = 8 * 1024 * 1024;
pub enum ImageFailure {
    NotSent,
    Rejected,
    Uncertain,
}

impl Provider {
    pub async fn generate_png(
        &self,
        tokens: &Tokens,
        model: &str,
        prompt: &str,
        source: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, ImageFailure> {
        let path = if source.is_some() {
            "/v1/images/edits"
        } else {
            "/v1/images/generations"
        };
        let url = self
            .resource
            .join(path)
            .map_err(|_| ImageFailure::NotSent)?;
        let base = self
            .headers(self.client.post(url))
            .bearer_auth(&tokens.access_token)
            .timeout(Duration::from_secs(120));
        let request = if let Some(image) = source {
            use reqwest::multipart::{Form, Part};
            let part = Part::bytes(image)
                .file_name("source.png")
                .mime_str("image/png")
                .map_err(|_| ImageFailure::NotSent)?;
            base.multipart(
                Form::new()
                    .part("image", part)
                    .text("model", model.to_owned())
                    .text("prompt", prompt.to_owned())
                    .text("n", "1")
                    .text("size", "1024x1024")
                    .text("output_format", "png"),
            )
        } else {
            base.json(&serde_json::json!({"model":model,"prompt":prompt,"n":1,"size":"1024x1024","output_format":"png"}))
        };
        let mut response = request.send().await.map_err(|e| {
            if e.is_connect() || e.is_builder() {
                ImageFailure::NotSent
            } else {
                ImageFailure::Uncertain
            }
        })?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::BAD_REQUEST
            | StatusCode::UNAUTHORIZED
            | StatusCode::FORBIDDEN
            | StatusCode::TOO_MANY_REQUESTS
            | StatusCode::UNPROCESSABLE_ENTITY => return Err(ImageFailure::Rejected),
            _ => return Err(ImageFailure::Uncertain),
        }
        let mut data = Vec::new();
        while let Some(bytes) = response
            .chunk()
            .await
            .map_err(|_| ImageFailure::Uncertain)?
        {
            if data.len() + bytes.len() > 12 * 1024 * 1024 {
                return Err(ImageFailure::Uncertain);
            }
            data.extend_from_slice(&bytes);
        }
        let json: serde_json::Value =
            serde_json::from_slice(&data).map_err(|_| ImageFailure::Uncertain)?;
        let Some([item]) = json["data"].as_array().map(Vec::as_slice) else {
            return Err(ImageFailure::Uncertain);
        };
        STANDARD
            .decode(item["b64_json"].as_str().ok_or(ImageFailure::Uncertain)?)
            .ok()
            .filter(|bytes| bytes.len() <= MAX_BYTES)
            .ok_or(ImageFailure::Uncertain)
    }
}

/// Reject truncated or oversized rasters and remove text chunks/metadata.
pub fn clean_png(bytes: Vec<u8>) -> Option<Vec<u8>> {
    let decoder = png::Decoder::new_with_limits(
        Cursor::new(bytes),
        png::Limits {
            bytes: 16 * 1024 * 1024,
        },
    );
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    if (info.width, info.height) != (1024, 1024)
        || info.animation_control.is_some()
        || !matches!(info.color_type, png::ColorType::Rgb | png::ColorType::Rgba)
        || info.bit_depth != png::BitDepth::Eight
    {
        return None;
    }
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    reader.finish().ok()?;
    let mut clean = Vec::new();
    let mut encoder = png::Encoder::new(&mut clean, frame.width, frame.height);
    encoder.set_color(frame.color_type);
    encoder.set_depth(frame.bit_depth);
    let mut writer = encoder.write_header().ok()?;
    writer
        .write_image_data(&pixels[..frame.buffer_size()])
        .ok()?;
    writer.finish().ok()?;
    (clean.len() <= MAX_BYTES).then_some(clean)
}
