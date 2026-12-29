//! The simulator accepts only named functions with string-valued arguments.
//! Unknown schema keywords must fail before admission.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Tool {
    Function { function: Function },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Function {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub parameters: Parameters,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Parameters {
    Object {
        properties: BTreeMap<String, Property>,
        #[serde(default)]
        required: Vec<String>,
        #[serde(rename = "additionalProperties")]
        additional_properties: bool,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Property {
    String {
        #[serde(skip_serializing_if = "Option::is_none")]
        description: Option<String>,
    },
}

impl Tool {
    pub fn function(&self) -> &Function {
        let Self::Function { function } = self;
        function
    }
    pub fn valid_set(tools: &[Self]) -> bool {
        tools.len() <= 16
            && tools.iter().enumerate().all(|(i, tool)| {
                tool.valid()
                    && tools[..i]
                        .iter()
                        .all(|other| other.function().name != tool.function().name)
            })
    }

    fn valid(&self) -> bool {
        fn name(s: &str) -> bool {
            (1..=64).contains(&s.len())
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        }
        let f = self.function();
        let Parameters::Object {
            properties,
            required,
            additional_properties,
        } = &f.parameters;
        name(&f.name)
            && !additional_properties
            && properties.len() <= 32
            && properties.keys().all(|s| name(s))
            && required.len() <= properties.len()
            && required
                .iter()
                .enumerate()
                .all(|(i, k)| properties.contains_key(k) && !required[..i].contains(k))
    }
}

#[derive(Clone, Deserialize, Serialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ToolCall {
    Function { id: String, function: Arguments },
}

#[derive(Clone, Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    pub name: String,
    pub arguments: String,
}

impl Function {
    /// Apply the same string-only schema to both sides of a tool round trip.
    pub fn accepts(&self, raw: &str) -> bool {
        let Parameters::Object {
            properties,
            required,
            ..
        } = &self.parameters;
        serde_json::from_str::<BTreeMap<String, String>>(raw).is_ok_and(|args| {
            required.iter().all(|name| args.contains_key(name))
                && args.keys().all(|name| properties.contains_key(name))
        })
    }
}
