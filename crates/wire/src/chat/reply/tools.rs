//! A declaration permits forwarding a call, never executing one here.
use super::Error;
use crate::chat::Calls;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Fragment {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    pub function: Function,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Function {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    pub arguments: String,
}

impl Calls {
    pub(super) fn observe(
        &mut self,
        fragments: &mut [Fragment],
        text: bool,
        stream: bool,
    ) -> Result<(), Error> {
        self.text |= text;
        if self.text && !(self.items.is_empty() && fragments.is_empty()) {
            return Err(Error::EventOrder);
        }
        for (position, part) in fragments.iter_mut().enumerate() {
            let index = match (stream, part.index) {
                (true, Some(index)) => index,
                (false, None) => position,
                _ => return Err(Error::EventOrder),
            };
            if index == self.items.len() {
                if part.kind.as_deref() != Some("function") {
                    return Err(Error::Malformed);
                }
                self.names
                    .restore(part.function.name.as_mut().ok_or(Error::Malformed)?)?;
                self.begin(
                    part.id.as_deref().ok_or(Error::Malformed)?,
                    part.function.name.as_deref().ok_or(Error::Malformed)?,
                )?;
            } else if part.id.is_some() || part.kind.is_some() || part.function.name.is_some() {
                return Err(Error::EventOrder);
            }
            self.append(index, &part.function.arguments)?;
        }
        Ok(())
    }
}
