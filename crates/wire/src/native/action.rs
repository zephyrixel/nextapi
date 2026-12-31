//! Only constructed from validated endpoint DTOs. Resource names are resolved
//! in the authenticated scope before the adapter sees them.
use crate::DecodeError as Error;
use crate::chat::Part;
use inference::chat::Usage;
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Cache {
    Create,
    Get,
    Update,
    Delete,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Search {
    Alpha,
    Web,
    X,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tts,
    Stt,
    Realtime,
    Interaction,
    SystemOne,
    Cache(Cache),
    Search(Search),
}
impl Kind {
    pub fn operation(self) -> &'static str {
        match self {
            Self::Tts => "tts",
            Self::Stt => "stt",
            Self::Realtime => "realtime",
            Self::SystemOne => "systemone",
            Self::Interaction => "interactions",
            Self::Cache(_) => "cachedContents",
            Self::Search(Search::Alpha) => "alpha_search",
            Self::Search(Search::Web) => "web_search",
            Self::Search(Search::X) => "x_search",
        }
    }
}

pub struct Action {
    pub kind: Kind,
    pub model: String,
    pub body: Value,
    pub reference: Option<i64>,
    pub remote: Option<String>,
    pub version: i64,
    pub seconds: u32,
    pub native: bool,
    pub proxy: bool,
    pub limit: usize,
    pub file: Option<Vec<u8>>,
    pub stored_tokens: Option<u32>,
}

impl Action {
    pub fn new(kind: Kind, model: String, body: Value) -> Self {
        Self {
            kind,
            model,
            body,
            reference: None,
            remote: None,
            version: 0,
            seconds: 0,
            file: None,
            native: false,
            proxy: false,
            limit: 5,
            stored_tokens: None,
        }
    }
    pub fn input(self) -> super::Input {
        super::Input::Action(Box::new(self))
    }
    pub fn bound(&self, context: u32) -> Option<u32> {
        let op = inference::CallOperation::named(self.kind.operation())?;
        match self.kind {
            Kind::Tts => u32::try_from(self.body["text"].as_str()?.chars().count())
                .ok()
                .filter(|n| (1..=op.limit(context)).contains(n)),
            Kind::Stt | Kind::Realtime | Kind::Interaction | Kind::SystemOne | Kind::Search(_) => {
                Some(op.limit(context))
            }
            Kind::Cache(_) => Some(
                self.stored_tokens
                    .unwrap_or(context)
                    .checked_mul(self.seconds)?
                    .max(1),
            ),
        }
    }
    pub fn request(&self, upstream: &str) -> Option<Value> {
        let mut body = self.body.clone();
        match self.kind {
            Kind::Realtime | Kind::Stt | Kind::Tts => {}
            Kind::Interaction => {
                body["model"] = upstream.into();
                if self.reference.is_some() {
                    body["previous_interaction_id"] = self.remote.as_deref()?.into()
                }
            }
            Kind::Cache(Cache::Create) => body["model"] = format!("models/{upstream}").into(),
            Kind::Cache(_) => {}
            Kind::SystemOne | Kind::Search(Search::Alpha) => body["model"] = upstream.into(),
            Kind::Search(kind) if !self.proxy => {
                let tool = if kind == Search::X {
                    "x_search"
                } else {
                    "web_search"
                };
                body = json!({"model":upstream,"input":body["query"],"store":false,"stream":false,
                    "tool_choice":"required","tools":[{"type":tool}]});
                if kind == Search::Web {
                    body["include"] = json!(["web_search_call.action.sources"])
                }
            }
            Kind::Search(_) => {}
        }
        Some(body)
    }
}

fn number(v: &Value) -> Option<u32> {
    u32::try_from(v.as_u64()?).ok()
}

pub fn units(total: u32) -> Usage {
    Usage {
        total,
        input: None,
        tier: None,
        cached_input: None,
        cache_written: None,
    }
}

fn interaction(v: &Value) -> Option<Usage> {
    if v["status"] != "completed"
        || v["outputs"].as_array()?.is_empty()
        || v["outputs"]
            .as_array()?
            .iter()
            .any(|o| o["type"] != "text" || o["text"].as_str().is_none())
    {
        return None;
    }
    let u = &v["usage"];
    let input = number(&u["total_input_tokens"])?;
    let output = number(&u["total_output_tokens"])?;
    let thought = match u.get("total_thought_tokens") {
        Some(n) => number(n)?,
        None => 0,
    };
    let total = input.checked_add(output)?.checked_add(thought)?;
    let cached = match u.get("total_cached_tokens") {
        Some(n) => Some(number(n)?),
        None => None,
    };
    if total == 0
        || cached.is_some_and(|n| n > input)
        || u.get("total_tokens")
            .is_some_and(|n| number(n) != Some(total))
    {
        return None;
    }
    Some(Usage {
        total,
        input: Some(input),
        cached_input: cached,
        ..units(total)
    })
}

pub struct Parser {
    data: Vec<u8>,
    upstream: String,
}
impl Parser {
    pub fn new(upstream: &str) -> Self {
        Self {
            upstream: upstream.into(),
            data: Vec::new(),
        }
    }
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Part>, Error> {
        if self.data.len() + bytes.len() > crate::chat::LIMITS.total_bytes {
            return Err(Error::SizeLimit);
        }
        self.data.extend_from_slice(bytes);
        Ok(Vec::new())
    }
    pub fn finish(self, input: &super::Input) -> Result<Part, Error> {
        let super::Input::Action(a) = input else {
            return Err(Error::Malformed);
        };
        let mut doc: Value = serde_json::from_slice(&self.data).map_err(|_| Error::Malformed)?;
        if !doc.is_object() || doc.get("error").is_some_and(|v| !v.is_null()) {
            return Err(Error::Malformed);
        }
        let usage = match a.kind {
            Kind::Stt | Kind::Tts | Kind::Realtime => return Err(Error::Unsupported),
            Kind::SystemOne => {
                if doc["model"] != self.upstream {
                    return Err(Error::ModelConflict);
                }
                doc["model"] = a.model.clone().into();
                super::system_one::usage(&a.body, &doc).ok_or(Error::Malformed)?
            }
            Kind::Interaction => {
                if doc["model"] != self.upstream {
                    return Err(Error::ModelConflict);
                }
                doc["model"] = a.model.clone().into();
                if let Some(id) = a.reference {
                    doc["previous_interaction_id"] = id.to_string().into()
                }
                interaction(&doc).ok_or(Error::Malformed)?
            }
            Kind::Cache(Cache::Delete) => {
                if doc != json!({}) {
                    return Err(Error::Malformed);
                }
                units(0)
            }
            Kind::Cache(_) => {
                if doc["model"] != format!("models/{}", self.upstream)
                    || a.remote.as_ref().is_some_and(|n| n != &doc["name"])
                {
                    return Err(Error::ModelConflict);
                }
                let tokens = number(&doc["usageMetadata"]["totalTokenCount"])
                    .or_else(|| {
                        doc.get("usageMetadata")
                            .is_none()
                            .then_some(a.stored_tokens)
                            .flatten()
                    })
                    .filter(|n| *n > 0)
                    .ok_or(Error::Malformed)?;
                if a.stored_tokens.is_some_and(|n| n != tokens) {
                    return Err(Error::Malformed);
                }
                doc["model"] = format!("models/{}", a.model).into();
                doc["usageMetadata"]["totalTokenCount"] = tokens.into();
                units(tokens.checked_mul(a.seconds).ok_or(Error::Malformed)?)
            }
            Kind::Search(kind) => {
                doc =
                    crate::search::result(a, kind, doc, &self.upstream).ok_or(Error::Malformed)?;
                units(1)
            }
        };
        Ok(Part::Final {
            body: serde_json::to_vec(&doc).map_err(|_| Error::Malformed)?,
            units: usage,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(a: Action, reply: Value) -> Result<Part, Error> {
        let mut decoder = Parser::new("upstream");
        decoder.push(reply.to_string().as_bytes())?;
        decoder.finish(&a.input())
    }
    #[test]
    fn cache_uses_only_trusted_token_seconds() {
        let mut a = Action::new(Kind::Cache(Cache::Update), "alias".into(), json!({}));
        a.remote = Some("cachedContents/local".into());
        a.seconds = 3;
        a.stored_tokens = Some(40);
        let doc = json!({"name":"cachedContents/local","model":"models/upstream","usageMetadata":{"totalTokenCount":40}});
        assert_eq!(a.bound(4096), Some(120));
        assert!(matches!(parse(a,doc.clone()),Ok(Part::Final{units,..})if units.total==120));
        let mut other = Action::new(Kind::Cache(Cache::Get), "alias".into(), json!({}));
        other.remote = Some("cachedContents/other".into());
        assert!(parse(other, doc).is_err());
    }
    #[test]
    fn interaction_aggregates_reasoning_once_and_refuses_bad_evidence() {
        let action = || Action::new(Kind::Interaction, "alias".into(), json!({}));
        let mut doc = json!({"model":"upstream","status":"completed","outputs":[{"type":"text","text":"ok"}],
            "usage":{"total_input_tokens":9,"total_output_tokens":3,"total_thought_tokens":4,"total_cached_tokens":2}});
        assert!(
            matches!(parse(action(),doc.clone()),Ok(Part::Final{units,..}) if units.total==16 && units.cached_input==Some(2))
        );
        doc["usage"]["total_tokens"] = 15.into();
        assert!(parse(action(), doc).is_err());
    }
    #[test]
    fn search_requires_the_requested_tool_and_preserves_only_attributed_sources() {
        let action =
            |kind| Action::new(Kind::Search(kind), "alias".into(), json!({"query":"topic"}));
        let mut doc = json!({"status":"completed","output":[{"type":"web_search_call","status":"completed",
            "action":{"sources":[{"url":"https://example.org/","title":"A"},{"url":"https://example.org/"}]}}]});
        assert!(parse(action(Search::X), doc.clone()).is_err());
        let Part::Final { units, body } =
            parse(action(Search::Web), doc.clone()).expect("successful search")
        else {
            panic!("missing terminal")
        };
        assert_eq!(units.total, 1);
        let reply: Value = serde_json::from_slice(&body).expect("reply");
        assert_eq!(reply["results"].as_array().map(Vec::len), Some(1));
        doc["output"][0]["status"] = "failed".into();
        assert!(parse(action(Search::Web), doc).is_err());
        assert!(parse(action(Search::Alpha), json!({"error":{"message":"failed"}})).is_err());
    }
}
