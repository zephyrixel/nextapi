use super::*;
use serde_json::{Value, json};

// Parse the known fields and construct a fresh public event. Upstream metadata,
// debug information, obfuscation and provider IDs are never copied through.
#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    sequence_number: u64,
    response: Option<Response>,
    output_index: Option<usize>,
    item: Option<Item>,
    item_id: Option<String>,
    content_index: Option<usize>,
    part: Option<Text>,
    delta: Option<String>,
    text: Option<String>,
    arguments: Option<String>,
    name: Option<String>,
}

#[derive(PartialEq, Eq)]
enum Phase {
    Open,
    Text,
    TextDone,
    ArgumentsDone,
    Closed,
}

struct Slot {
    item: Item,
    phase: Phase,
}

#[derive(Default)]
pub(super) struct Stream {
    next: Option<u64>,
    source: Option<(String, u64)>,
    in_progress: bool,
    items: Vec<Slot>,
    tool_bytes: usize,
}

impl Parser {
    pub(super) fn event(
        &mut self,
        label: Option<&str>,
        value: &str,
        model: &str,
    ) -> Result<Part, Error> {
        let mut event: Event = serde_json::from_str(value).map_err(|_| Error::Malformed)?;
        if let Some(response) = &mut event.response {
            self.restore_names(&mut response.output)?;
        }
        if let Some(item) = &mut event.item {
            self.restore_names(std::slice::from_mut(item))?;
        }
        if let Some(name) = &mut event.name {
            self.names.restore(name)?;
        }
        let kind = event.kind.as_str();
        let seq = event.sequence_number;
        let state = &mut self.stream;
        if label.is_some_and(|name| name != kind)
            || !state.next.map_or(seq <= 1, |n| seq == n)
            || (state.source.is_none() != (kind == "response.created"))
        {
            return Err(Error::EventOrder);
        }
        state.next = seq.checked_add(1);
        let mut usage = None;
        let mut body = match kind {
            "response.created"
            | "response.in_progress"
            | "response.completed"
            | "response.incomplete" => {
                let mut response = event.response.take().ok_or(Error::Malformed)?;
                let source = (response.id.clone(), response.created_at);
                if state.source.get_or_insert_with(|| source.clone()) != &source {
                    return Err(Error::ModelConflict);
                }
                match kind {
                    "response.created" | "response.in_progress" => {
                        if response.status != Status::InProgress
                            || response.usage.is_some()
                            || response.incomplete_details.is_some()
                            || !response.output.is_empty()
                            || state.in_progress
                            || !state.items.is_empty()
                        {
                            return Err(Error::EventOrder);
                        }
                        state.in_progress = kind == "response.in_progress";
                        // A preference is not evidence of the tier delivered.
                        response.service_tier = None;
                    }
                    _ => {
                        if (kind == "response.completed") != (response.status == Status::Completed)
                            || state.items.len() != response.output.len()
                            || state
                                .items
                                .iter()
                                .zip(&response.output)
                                .any(|(slot, item)| {
                                    slot.phase != Phase::Closed || slot.item != *item
                                })
                        {
                            return Err(Error::EventOrder);
                        }
                        usage = Some(response.validate(&self.tools)?);
                    }
                }
                response.project(self.upstream.as_deref().unwrap_or(model), model, self.call)?;
                json!({"response":response})
            }
            "response.output_item.added" | "response.output_item.done" => {
                let index = event.output_index.ok_or(Error::EventOrder)?;
                let item = event.item.take().ok_or(Error::Malformed)?;
                let mut public = json!(item);
                public["id"] = json!(format!("{}.{index}", self.call));
                if kind == "response.output_item.added" {
                    state.add(index, item, &self.tools)?;
                } else {
                    let slot = state.items.get_mut(index).ok_or(Error::EventOrder)?;
                    slot.close(item)?;
                }
                json!({"output_index":index,"item":public})
            }
            _ => state.delta(&event, self.call)?,
        };
        body["type"] = json!(kind);
        body["sequence_number"] = json!(seq);
        let body = format!("event: {kind}\ndata: {body}\n\n").into_bytes();
        Ok(match usage {
            Some(units) => Part::Final { body, units },
            None => Part::Data(body),
        })
    }
}

impl Stream {
    fn add(&mut self, index: usize, item: Item, tools: &[Tool]) -> Result<(), Error> {
        if index != self.items.len()
            || !valid_id(&item.id)
            || self.items.iter().any(|slot| slot.item.id == item.id)
            || item.status.is_some_and(|s| s != Status::InProgress)
        {
            return Err(Error::EventOrder);
        }
        match &item.output {
            Output::Message { role, content } if role == "assistant" && content.is_empty() => {}
            Output::Reasoning { .. } => {}
            Output::FunctionCall {
                call_id,
                name,
                arguments,
            } => {
                let mut prior = self.items.iter().filter_map(|s| match &s.item.output {
                    Output::FunctionCall { call_id, .. } => Some(call_id),
                    _ => None,
                });
                if !valid_id(call_id)
                    || !arguments.is_empty()
                    || prior.clone().count() >= 16
                    || prior.any(|id| id == call_id)
                    || !tools.iter().any(|t| t.function().name == *name)
                {
                    return Err(Error::InvalidTool);
                }
            }
            _ => return Err(Error::Malformed),
        }
        self.items.push(Slot {
            item,
            phase: Phase::Open,
        });
        Ok(())
    }

    fn delta(&mut self, event: &Event, call: i64) -> Result<Value, Error> {
        let index = event.output_index.ok_or(Error::EventOrder)?;
        let slot = self.items.get_mut(index).ok_or(Error::EventOrder)?;
        if event.item_id.as_ref() != Some(&slot.item.id) {
            return Err(Error::EventOrder);
        }
        let mut body = json!({"item_id":format!("{call}.{index}"),"output_index":index});
        match &mut slot.item.output {
            Output::Message { content, .. } => {
                let part = event.content_index.ok_or(Error::EventOrder)?;
                body["content_index"] = json!(part);
                if event.kind == "response.content_part.added" {
                    if slot.phase != Phase::Open
                        || part != content.len()
                        || event.part.as_ref().is_none_or(|p| !p.text.is_empty())
                    {
                        return Err(Error::EventOrder);
                    }
                    body["part"] = json!(event.part);
                    content.push(Text {
                        kind: TextKind::OutputText,
                        text: String::new(),
                        annotations: [],
                    });
                    slot.phase = Phase::Text;
                    return Ok(body);
                }
                if part.checked_add(1) != Some(content.len()) {
                    return Err(Error::EventOrder);
                }
                let text = content.last_mut().ok_or(Error::EventOrder)?;
                match event.kind.as_str() {
                    "response.output_text.delta" if slot.phase == Phase::Text => {
                        let delta = event.delta.as_deref().ok_or(Error::Malformed)?;
                        text.text.push_str(delta);
                        body["delta"] = json!(delta);
                    }
                    "response.output_text.done"
                        if slot.phase == Phase::Text && event.text.as_ref() == Some(&text.text) =>
                    {
                        slot.phase = Phase::TextDone;
                        body["text"] = json!(text.text);
                    }
                    "response.content_part.done"
                        if slot.phase == Phase::TextDone && event.part.as_ref() == Some(text) =>
                    {
                        slot.phase = Phase::Open;
                        body["part"] = json!(text);
                    }
                    _ => return Err(Error::EventOrder),
                }
            }
            Output::FunctionCall {
                arguments, name, ..
            } if slot.phase == Phase::Open => match event.kind.as_str() {
                "response.function_call_arguments.delta" => {
                    let delta = event.delta.as_deref().ok_or(Error::Malformed)?;
                    self.tool_bytes += delta.len();
                    if self.tool_bytes > LIMITS.tool_bytes {
                        return Err(Error::SizeLimit);
                    }
                    arguments.push_str(delta);
                    body["delta"] = json!(delta);
                }
                "response.function_call_arguments.done"
                    if event.arguments.as_ref() == Some(arguments)
                        && event.name.as_ref().is_none_or(|n| n == name) =>
                {
                    slot.phase = Phase::ArgumentsDone;
                    body["arguments"] = json!(arguments);
                    body["name"] = json!(name);
                }
                _ => return Err(Error::EventOrder),
            },
            _ => return Err(Error::EventOrder),
        }
        Ok(body)
    }
}

impl Slot {
    fn close(&mut self, item: Item) -> Result<(), Error> {
        let expected = match self.item.output {
            Output::FunctionCall { .. } => Phase::ArgumentsDone,
            _ => Phase::Open,
        };
        if self.phase != expected
            || item.status == Some(Status::InProgress)
            || item.id != self.item.id
            || item.output != self.item.output
        {
            return Err(Error::EventOrder);
        }
        self.item = item;
        self.phase = Phase::Closed;
        Ok(())
    }
}
