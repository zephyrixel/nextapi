//! Only a successful native tool call (or an explicit standalone result)
//! is billable. Never extract a link from generated text as provenance.
use crate::native::action::{Action, Kind, Search};
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub(crate) fn result(a: &Action, kind: Search, mut doc: Value, upstream: &str) -> Option<Value> {
    if doc.get("status").is_some_and(|s| s != "completed")
        || doc.get("model").is_some_and(|m| m != upstream)
        || doc.get("success") == Some(&Value::Bool(false))
    {
        return None;
    }
    if kind == Search::Alpha {
        if doc["output"].as_str().is_none_or(|t| t.trim().is_empty())
            && doc["results"].as_array().is_none_or(Vec::is_empty)
        {
            return None;
        }
        if doc.get("model").is_some() {
            doc["model"] = a.model.clone().into()
        }
        return Some(doc);
    }
    let mut seen = BTreeSet::new();
    let mut sources = Vec::new();
    let mut add = |item: &Value| -> Option<()> {
        let raw = item.as_str().or_else(|| item["url"].as_str())?;
        let url = url::Url::parse(raw).ok()?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.has_host()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        if sources.len() < a.limit && seen.insert(url) {
            sources.push(
                json!({"url":raw,"title":item["title"].as_str().unwrap_or_default(),
                "snippet":item["snippet"].as_str().unwrap_or_default()}),
            );
        }
        Some(())
    };
    if a.proxy {
        if kind != Search::Web || a.native {
            return None;
        }
        for item in doc["results"].as_array()? {
            add(item)?
        }
    } else {
        if doc["status"] != "completed" {
            return None;
        }
        let target = if kind == Search::X {
            "x_search_call"
        } else {
            "web_search_call"
        };
        let mut success = false;
        for item in doc["output"].as_array()? {
            match item["type"].as_str()? {
                "web_search_call" | "x_search_call"
                    if item["type"] == target && item["status"] == "completed" =>
                {
                    success = true;
                    if let Some(items) = item["action"].get("sources") {
                        for src in items.as_array()? {
                            add(src)?
                        }
                    }
                }
                "message" => {
                    for block in item["content"].as_array()? {
                        if block["type"] != "output_text" {
                            return None;
                        }
                        if let Some(items) = block.get("annotations") {
                            for src in items.as_array()? {
                                if src["type"] == "url_citation" {
                                    add(src)?
                                }
                            }
                        }
                    }
                }
                "reasoning" => {}
                _ => return None,
            }
        }
        if !success {
            return None;
        }
        if a.native {
            doc["model"] = a.model.clone().into();
            return Some(doc);
        }
    }
    Some(
        json!({"model":a.model,"query":a.body["query"],"type":Kind::Search(kind).operation(),"results":sources,
        "max_results":a.limit,"provider":if a.proxy{"connector"}else{"native"}}),
    )
}
