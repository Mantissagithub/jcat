use serde_json::Value;

use super::fields::safe_text;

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
