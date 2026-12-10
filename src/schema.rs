//! JSON Schema helpers: canonical form and a reviewer-friendly diff.

use std::collections::BTreeSet;

use serde_json::Value;

/// Puts a JSON Schema in canonical form: sorts `required` and `type` arrays,
/// whose order carries no meaning. Object keys are sorted by serialization.
#[must_use]
pub fn canonicalize(mut schema: Value) -> Value {
    canon(&mut schema);
    schema
}

fn canon(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (k, child) in map.iter_mut() {
                if matches!(k.as_str(), "required" | "type") {
                    if let Value::Array(items) = child {
                        if items.iter().all(Value::is_string) {
                            items.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
                            items.dedup();
                            continue;
                        }
                    }
                }
                canon(child);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(canon),
        _ => {}
    }
}

/// One explained difference between two schemas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaChange {
    /// Dotted location inside the schema (`prioridad`, `items[].name`); empty for the root.
    pub location: String,
    /// What changed, in words.
    pub message: String,
}

/// Explains the differences between two JSON Schemas in terms of properties.
#[must_use]
pub fn diff(old: &Value, new: &Value) -> Vec<SchemaChange> {
    let mut out = Vec::new();
    walk("", old, new, &mut out);
    out
}

fn required(schema: &Value) -> BTreeSet<&str> {
    schema
        .get("required")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

fn join(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_owned()
    } else {
        format!("{prefix}.{key}")
    }
}

fn walk(prefix: &str, old: &Value, new: &Value, out: &mut Vec<SchemaChange>) {
    if old == new {
        return;
    }
    let (Value::Object(o), Value::Object(n)) = (old, new) else {
        out.push(SchemaChange {
            location: prefix.to_owned(),
            message: format!("schema {} -> {}", compact(old), compact(new)),
        });
        return;
    };
    let empty = serde_json::Map::new();
    let op = o
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let np = n
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let (oreq, nreq) = (required(old), required(new));
    let names: BTreeSet<&String> = op.keys().chain(np.keys()).collect();
    for name in names {
        let loc = join(prefix, name);
        let status = |req: &BTreeSet<&str>| {
            if req.contains(name.as_str()) {
                "required"
            } else {
                "optional"
            }
        };
        match (op.get(name), np.get(name)) {
            (Some(a), Some(b)) => {
                let (before, after) = (status(&oreq), status(&nreq));
                if before != after {
                    out.push(SchemaChange {
                        location: loc.clone(),
                        message: format!("`{loc}` changed from {before} to {after}"),
                    });
                }
                walk(&loc, a, b, out);
            }
            (None, Some(_)) => out.push(SchemaChange {
                message: format!("`{loc}` added ({})", status(&nreq)),
                location: loc,
            }),
            (Some(_), None) => out.push(SchemaChange {
                message: format!("`{loc}` removed (was {})", status(&oreq)),
                location: loc,
            }),
            (None, None) => unreachable!("name comes from one of the maps"),
        }
    }
    let keys: BTreeSet<&String> = o.keys().chain(n.keys()).collect();
    for key in keys {
        if matches!(key.as_str(), "properties" | "required") {
            continue;
        }
        let (a, b) = (o.get(key), n.get(key));
        if a == b {
            continue;
        }
        if key == "items" {
            if let (Some(a), Some(b)) = (a, b) {
                walk(&format!("{prefix}[]"), a, b, out);
                continue;
            }
        }
        let subject = if prefix.is_empty() {
            key.clone()
        } else {
            format!("`{prefix}` {key}")
        };
        let message = match (a, b) {
            (Some(a), Some(b)) => format!("{subject}: {} -> {}", compact(a), compact(b)),
            (None, Some(b)) => format!("{subject} added: {}", compact(b)),
            (Some(a), None) => format!("{subject} removed (was {})", compact(a)),
            (None, None) => unreachable!("key comes from one of the maps"),
        };
        out.push(SchemaChange {
            location: prefix.to_owned(),
            message,
        });
    }
}

/// Short single-line JSON for messages.
#[must_use]
pub fn compact(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 80 {
        format!("{}...", s.chars().take(77).collect::<String>())
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn messages(old: &Value, new: &Value) -> Vec<String> {
        diff(old, new).into_iter().map(|c| c.message).collect()
    }

    #[test]
    fn canonicalize_sorts_required_and_type_only() {
        let s = canonicalize(json!({
            "type": ["string", "null"],
            "required": ["b", "a"],
            "enum": ["z", "a"],
            "properties": {"required": {"type": "string"}}
        }));
        assert_eq!(s["type"], json!(["null", "string"]));
        assert_eq!(s["required"], json!(["a", "b"]));
        assert_eq!(s["enum"], json!(["z", "a"]));
    }

    #[test]
    fn optional_to_required_is_explained() {
        let old = json!({"type": "object", "properties": {"prioridad": {"type": "string"}}});
        let new = json!({"type": "object", "properties": {"prioridad": {"type": "string"}}, "required": ["prioridad"]});
        assert_eq!(
            messages(&old, &new),
            ["`prioridad` changed from optional to required"]
        );
    }

    #[test]
    fn added_removed_and_nested_changes() {
        let old = json!({"properties": {"a": {"type": "string"}, "b": {"properties": {"c": {"type": "integer"}}}}});
        let new = json!({"properties": {"b": {"properties": {"c": {"type": "number"}}}, "d": {}}, "required": ["d"]});
        assert_eq!(
            messages(&old, &new),
            [
                "`a` removed (was optional)",
                "`b.c` type: \"integer\" -> \"number\"",
                "`d` added (required)",
            ]
        );
    }

    #[test]
    fn root_keyword_change() {
        let old = json!({"additionalProperties": true});
        let new = json!({"additionalProperties": false});
        assert_eq!(
            messages(&old, &new),
            ["additionalProperties: true -> false"]
        );
    }
}
