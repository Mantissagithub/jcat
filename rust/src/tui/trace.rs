use serde_json::Value;

use super::fields::{node_preview, safe_text};

fn items(value: Option<&Value>) -> &[Value] {
    match value {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

/// Walks traces[] -> nodes[] -> message in document order. A message is an
/// object whose "role" is a string that is not blank. The fields inspector
/// anchors and the chat blocks both come from here, so their indexes agree.
pub(super) fn message_nodes(root: &Value) -> Vec<(&Value, String)> {
    let mut out = Vec::new();
    for trace in items(root.get("traces")) {
        for node in items(trace.get("nodes")) {
            let Some(message) = node.get("message").filter(|m| m.is_object()) else {
                continue;
            };
            let role = message.get("role").and_then(Value::as_str).unwrap_or("");
            let role = safe_text(role)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !role.is_empty() {
                out.push((message, role));
            }
        }
    }
    out
}

/// One message of an agent trace.
#[derive(Clone, Debug)]
pub(super) struct TraceMessage {
    pub(super) role: String,
    pub(super) name: String,
    pub(super) text: String,
    /// A message without text shows its other fields instead.
    pub(super) fields: Vec<(String, String)>,
}

pub(super) fn trace_messages(root: &Value) -> Vec<TraceMessage> {
    message_nodes(root)
        .into_iter()
        .map(|(msg, role)| {
            let name = string_field(msg, "name")
                .filter(|n| !n.is_empty())
                .or_else(|| string_field(msg, "tool_name"))
                .unwrap_or("");
            let text = message_text(msg);
            let fields = match msg {
                Value::Object(o) if text.is_empty() => o
                    .iter()
                    .filter(|(k, _)| *k != "role" && *k != "name")
                    .map(|(k, v)| (safe_text(k), node_preview(v)))
                    .collect(),
                _ => Vec::new(),
            };
            TraceMessage {
                role,
                name: safe_text(name),
                text,
                fields,
            }
        })
        .collect()
}

fn string_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// The readable body of a message: its content (a string or the text of
/// content parts) followed by one line per tool call.
fn message_text(msg: &Value) -> String {
    let mut parts = Vec::new();
    match msg.get("content") {
        Some(Value::String(s)) => parts.push(s.clone()),
        Some(Value::Array(items)) => {
            for item in items {
                match item {
                    Value::String(s) => parts.push(s.clone()),
                    _ => parts.extend(
                        string_field(item, "text")
                            .filter(|t| !t.is_empty())
                            .map(str::to_owned),
                    ),
                }
            }
        }
        _ => {}
    }
    for call in items(msg.get("tool_calls")) {
        let func = call
            .get("function")
            .filter(|f| f.is_object())
            .unwrap_or(call);
        let args = match string_field(func, "arguments").filter(|a| !a.is_empty()) {
            Some(args) => args.to_owned(),
            None => func
                .get("arguments")
                .map(Value::to_string)
                .unwrap_or_default(),
        };
        let name = string_field(func, "name").unwrap_or("");
        parts.push(format!("→ {name}({args})"));
    }
    parts.join("\n")
}

/// One run of same-role messages in a role strip, sized by its share of the
/// conversation's text.
pub(super) struct RoleShare<'a> {
    pub(super) role: &'a str,
    pub(super) share: f64,
}

pub(super) fn role_shares(msgs: &[TraceMessage]) -> Vec<RoleShare<'_>> {
    let total: usize = msgs.iter().map(|m| m.text.len() + 1).sum();
    let mut out: Vec<RoleShare> = Vec::new();
    for msg in msgs {
        let share = (msg.text.len() + 1) as f64 / total as f64;
        match out.last_mut() {
            Some(last) if last.role == msg.role => last.share += share,
            _ => out.push(RoleShare {
                role: &msg.role,
                share,
            }),
        }
    }
    out
}
