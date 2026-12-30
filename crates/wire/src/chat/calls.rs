//! Shared bounds and schema checks for parallel calls in Chat and Messages.
use super::LIMITS;
use crate::DecodeError as Error;
use inference::chat::Tool;

pub(crate) struct Call {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Default)]
pub(crate) struct Calls {
    pub declared: Vec<Tool>,
    pub names: crate::adaptation::ToolNames,
    pub items: Vec<Call>,
    bytes: usize,
    pub(super) text: bool,
}

impl Calls {
    pub fn begin(&mut self, id: &str, name: &str) -> Result<(), Error> {
        if self.items.len() >= 16 {
            return Err(Error::SizeLimit);
        }
        if id.trim().is_empty()
            || id.len() > 128
            || self.items.iter().any(|c| c.id == id)
            || !self.declared.iter().any(|t| t.function().name == name)
        {
            return Err(Error::Malformed);
        }
        self.items.push(Call {
            id: id.to_owned(),
            name: name.to_owned(),
            arguments: String::new(),
        });
        Ok(())
    }

    pub fn append(&mut self, index: usize, arguments: &str) -> Result<(), Error> {
        let call = self.items.get_mut(index).ok_or(Error::EventOrder)?;
        self.bytes += arguments.len();
        if self.bytes > LIMITS.tool_bytes {
            return Err(Error::SizeLimit);
        }
        call.arguments.push_str(arguments);
        Ok(())
    }

    pub fn complete(&self) -> Result<(), Error> {
        if self.items.is_empty() {
            return Err(Error::EventOrder);
        }
        for item in &self.items {
            let tool = self
                .declared
                .iter()
                .find(|t| t.function().name == item.name)
                .ok_or(Error::Malformed)?;
            if !tool.function().accepts(&item.arguments) {
                return Err(Error::Malformed);
            }
        }
        Ok(())
    }
}
