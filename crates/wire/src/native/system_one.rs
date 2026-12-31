//! System One is a native, non-streaming evaluation. Only the model alias changes.
use super::{
    Input,
    action::{Action, Kind, units},
};
use inference::chat::Usage;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Deserialize, Serialize)]
pub struct Request {
    model: String,
    state: Value,
    questions: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
    #[serde(flatten)]
    extensions: Map<String, Value>,
}

fn description(value: &Value) -> bool {
    value.is_object() || value.is_array() || value.as_str().is_some_and(|s| !s.trim().is_empty())
}

fn valid(question: &Value) -> bool {
    let criteria = &question["criteria"];
    if !question["instructions"].is_null() && !description(&question["instructions"]) {
        return false;
    }
    match question["type"].as_str() {
        Some("noul") => {
            criteria.is_null()
                || criteria.is_object()
                    && ["true", "false"]
                        .iter()
                        .all(|k| criteria[k].is_null() || description(&criteria[k]))
        }
        Some("choice") => criteria
            .as_object()
            .is_some_and(|items| items.values().all(|v| v.is_null() || description(v))),
        Some("score") => criteria
            .as_array()
            .is_some_and(|items| !items.is_empty() && items.iter().all(description)),
        _ => false,
    }
}

impl Request {
    pub fn input(self) -> Option<Input> {
        if self.stream == Some(true)
            || self.model.trim() != self.model
            || self.model.is_empty()
            || !description(&self.state)
            || self.questions.is_empty()
            || !self
                .questions
                .iter()
                .all(|(key, q)| !key.trim().is_empty() && valid(q))
        {
            return None;
        }
        let model = self.model.clone();
        Some(Action::new(Kind::SystemOne, model, serde_json::to_value(self).ok()?).input())
    }
}

pub(super) fn usage(request: &Value, reply: &Value) -> Option<Usage> {
    let questions = request["questions"].as_object()?;
    let answers = reply["answers"].as_object()?;
    if answers.len() != questions.len()
        || !questions.iter().all(|(id, q)| {
            answers
                .get(id)
                .is_some_and(|answer| answer["type"] == q["type"])
        })
    {
        return None;
    }
    let count = |key: &str| u32::try_from(reply["usage"][key].as_u64()?).ok();
    let input = count("input_tokens")?;
    let total = input.checked_add(count("output_tokens")?)?;
    (total > 0).then_some(Usage {
        input: Some(input),
        ..units(total)
    })
}
