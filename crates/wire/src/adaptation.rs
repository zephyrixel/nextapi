//! Only named, typed fields can change. In particular, never descend into
//! arguments, result payloads, schemas, thinking blocks or arbitrary objects.
use crate::{DecodeError as Error, chat::Format};
use chrono::NaiveDate;
use inference::chat::Tool;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Default, Clone)]
pub struct ToolNames(BTreeMap<String, String>);

impl ToolNames {
    /// Some compatible targets only accept alphanumerics and underscore.
    pub fn restricted(tools: &[Tool]) -> Result<Self, Error> {
        let mut names = BTreeMap::new();
        for tool in tools {
            let name = &tool.function().name;
            if names.insert(name.replace('-', "_"), name.clone()).is_some() {
                return Err(Error::InvalidTool);
            }
        }
        Ok(Self(names))
    }

    pub(crate) fn restore(&self, name: &mut String) -> Result<(), Error> {
        if !self.0.is_empty() {
            *name = self.0.get(name).ok_or(Error::InvalidTool)?.clone();
        }
        Ok(())
    }

    fn encode(&self, item: &mut Value) -> Result<(), Error> {
        let name = item["name"].as_str().ok_or(Error::InvalidTool)?;
        let mapped = name.replace('-', "_");
        if self.0.get(&mapped).map(String::as_str) != Some(name) {
            return Err(Error::InvalidTool);
        }
        item["name"] = Value::String(mapped);
        Ok(())
    }

    pub fn apply(&self, format: Format, body: &mut Value) -> Result<(), Error> {
        if self.0.is_empty() {
            return Ok(());
        }
        for tool in array(body, "tools") {
            self.encode(if format == Format::Chat {
                &mut tool["function"]
            } else {
                tool
            })?;
        }
        match format {
            Format::Responses => {
                for item in array(body, "input").filter(|v| v["type"] == "function_call") {
                    self.encode(item)?;
                }
            }
            Format::Messages => {
                for item in array(body, "messages").filter(|m| m["role"] == "assistant") {
                    for block in array(item, "content").filter(|b| b["type"] == "tool_use") {
                        self.encode(block)?;
                    }
                }
            }
            Format::Chat => {
                for item in array(body, "messages").filter(|m| m["role"] == "assistant") {
                    for call in array(item, "tool_calls") {
                        self.encode(&mut call["function"])?;
                    }
                }
            }
            Format::Live => return Err(Error::Unsupported),
        }
        Ok(())
    }
}

fn array<'a>(item: &'a mut Value, key: &str) -> impl Iterator<Item = &'a mut Value> {
    item.get_mut(key)
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
}

pub fn normalize_dates(body: &mut Value) {
    if let Some(Value::String(s)) = body.get_mut("system") {
        *s = dates(s);
    }
    for message in array(body, "messages") {
        match message.get_mut("content") {
            Some(Value::String(s)) => *s = reminders(s),
            Some(Value::Array(blocks)) => {
                for block in blocks.iter_mut().filter(|b| b["type"] == "text") {
                    if let Some(Value::String(s)) = block.get_mut("text") {
                        *s = reminders(s);
                    }
                }
            }
            _ => {}
        }
    }
}

fn reminders(mut text: &str) -> String {
    const START: &str = "<system-reminder>";
    const END: &str = "</system-reminder>";
    let mut out = String::with_capacity(text.len());
    while let Some((before, inside)) = text.split_once(START) {
        let Some((part, rest)) = inside.split_once(END) else {
            break;
        };
        out.push_str(before);
        out.push_str(START);
        out.push_str(&dates(part));
        out.push_str(END);
        text = rest;
    }
    out.push_str(text);
    out
}

fn dates(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (start, _) in text.match_indices("Today") {
        if text[..start].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let Some(raw) = text[start + 5..]
            .strip_prefix(['\'', '’', 'ʼ', 'ʹ'])
            .and_then(|s| s.strip_prefix("s date is "))
        else {
            continue;
        };
        let Some(date) = raw
            .get(..10)
            .filter(|_| raw.as_bytes().get(10) == Some(&b'.'))
        else {
            continue;
        };
        // Chrono also accepts space-padded fields. Only rewrite fixed-width dates.
        if date.bytes().filter(u8::is_ascii_digit).count() != 8 {
            continue;
        }
        let format = if date.contains('/') {
            "%Y/%m/%d"
        } else {
            "%Y-%m-%d"
        };
        let Ok(day) = NaiveDate::parse_from_str(date, format) else {
            continue;
        };
        out.push_str(&text[copied..start]);
        out.push_str("Today's date is ");
        out.push_str(&day.to_string());
        copied = text.len() - raw.len() + 10;
    }
    out.push_str(&text[copied..]);
    out
}

/// Decode one list without giving duplicate tokens a fresh share of the limit.
pub fn decode_beta_tokens(
    line: &str,
    count: &mut usize,
    tokens: &mut std::collections::BTreeSet<String>,
) -> bool {
    for value in line.split(',').map(str::trim) {
        *count += 1;
        if *count > 16 || !inference::intent::beta_token(value) {
            return false;
        }
        tokens.insert(value.to_owned());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn date_changes_are_local_valid_and_idempotent() {
        let old = "Today’s date is 2024/02/29.";
        let new = "Today's date is 2024-02-29.";
        let unchanged = format!("Not{old} Today’s date is 2023/02/29. Today’s date is 2024/ 2/29.");
        let remind = |s| format!("<system-reminder>{s}</system-reminder>");
        let mut body = json!({"system":format!("{old} {unchanged}"),
            "messages":[{"role":"user","content":format!("{old}{}{}<system-reminder>{old}",remind(old),remind(old))},
                {"role":"assistant","content":[{"type":"thinking","thinking":remind(old)},
                    {"type":"tool_use","input":{"date":old}}]},
                {"role":"user","content":[{"type":"tool_result","content":remind(old)}]}]});
        let mut expected = body.clone();
        expected["system"] = json!(format!("{new} {unchanged}"));
        expected["messages"][0]["content"] = json!(format!(
            "{old}{}{}<system-reminder>{old}",
            remind(new),
            remind(new)
        ));
        normalize_dates(&mut body);
        normalize_dates(&mut body);
        assert_eq!(body, expected);
    }
}
