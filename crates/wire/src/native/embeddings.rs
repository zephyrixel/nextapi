use crate::{
    DecodeError as Error,
    chat::{LIMITS, Part},
};
use inference::chat::Usage;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Reply {
    object: String,
    data: Vec<Vector>,
    model: String,
    usage: Meter,
}
#[derive(Serialize, Deserialize)]
struct Vector {
    object: String,
    index: usize,
    embedding: Vec<f64>,
}
#[derive(Serialize, Deserialize)]
struct Meter {
    prompt_tokens: u32,
    total_tokens: u32,
}

pub struct Parser {
    upstream: String,
    count: usize,
    dimensions: Option<u32>,
    bytes: Vec<u8>,
}

impl Parser {
    pub fn new(upstream: &str, input: &super::Embeddings) -> Self {
        Self {
            upstream: upstream.into(),
            count: input.texts().len(),
            dimensions: input.dimensions,
            bytes: Vec::new(),
        }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<Part>, Error> {
        if chunk.len() > LIMITS.total_bytes.saturating_sub(self.bytes.len()) {
            return Err(Error::SizeLimit);
        }
        self.bytes.extend_from_slice(chunk);
        Ok(Vec::new())
    }

    pub fn finish(self, model: &str) -> Result<Part, Error> {
        let mut reply: Reply = serde_json::from_slice(&self.bytes).map_err(|_| Error::Malformed)?;
        if reply.object != "list"
            || reply.model != self.upstream
            || reply.data.len() != self.count
            || reply.usage.total_tokens == 0
            || reply.usage.total_tokens != reply.usage.prompt_tokens
        {
            return Err(Error::Malformed);
        }
        reply.data.sort_unstable_by_key(|row| row.index);
        let width = reply.data.first().ok_or(Error::Malformed)?.embedding.len();
        if width == 0
            || self.dimensions.is_some_and(|n| n as usize != width)
            || reply.data.iter().enumerate().any(|(index, row)| {
                row.index != index || row.object != "embedding" || row.embedding.len() != width
            })
        {
            return Err(Error::Malformed);
        }
        reply.model = model.into();
        let total = reply.usage.total_tokens;
        Ok(Part::Final {
            body: serde_json::to_vec(&reply).map_err(|_| Error::Malformed)?,
            units: Usage {
                total,
                input: Some(total),
                cache_written: None,
                cached_input: None,
                tier: None,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn no_settlement_for_missing_or_inconsistent_embeddings() {
        let input = serde_json::from_value(json!({"model":"public","input":["a","b"]})).unwrap();
        for (index, width, total) in [(0, 2, 4), (1, 3, 4), (1, 2, 5)] {
            let mut parser = Parser::new("upstream", &input);
            let data = json!({"object":"list","model":"upstream","data":[
                {"object":"embedding","index":0,"embedding":[1,2]},
                {"object":"embedding","index":index,"embedding":vec![1;width]}
            ],"usage":{"prompt_tokens":4,"total_tokens":total}});
            assert!(parser.push(data.to_string().as_bytes()).is_ok());
            assert!(parser.finish("public").is_err());
        }
    }
}
