//! JSON Schema helpers: canonical form and a reviewer-friendly diff.

use std::collections::BTreeSet;

use serde_json::Value;

/// Puts a JSON Schema in canonical form: sorts `required` and `type` arrays,
/// whose order carries no meaning (except inside data keywords such as `default`
/// or `enum`), and normalizes integral floats. Object keys are sorted by serialization.
#[must_use]
pub fn canonicalize(schema: Value) -> Value {
    let mut schema = canonicalize_numbers(schema);
    canon(&mut schema);
    schema
}

/// Normalizes numbers in every value of a map (see [`canonicalize`]).
#[must_use]
pub fn normalize_map(map: serde_json::Map<String, Value>) -> serde_json::Map<String, Value> {
    match canonicalize_numbers(Value::Object(map)) {
        Value::Object(m) => m,
        _ => unreachable!("an object stays an object"),
    }
}

/// Writes floats with no fractional part as integers (`0.0` -> `0`), at any depth,
/// so exporters that print numbers differently produce the same lock.
#[must_use]
pub fn canonicalize_numbers(mut v: Value) -> Value {
    numbers(&mut v);
    v
}

fn numbers(v: &mut Value) {
    match v {
        Value::Number(n) => {
            if let Some(f) = n.as_f64()
                && n.is_f64()
                && f.fract() == 0.0
                && f.abs() < 9_007_199_254_740_992.0
            {
                #[allow(clippy::cast_possible_truncation)] // integral and within 2^53
                let i = f as i64;
                *v = Value::from(i);
            }
        }
        Value::Object(m) => m.values_mut().for_each(numbers),
        Value::Array(a) => a.iter_mut().for_each(numbers),
        _ => {}
    }
}

/// Keywords whose value is data, not a subschema: never rewritten.
const DATA_KEYWORDS: &[&str] = &["default", "const", "examples", "enum", "example"];

fn canon(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (k, child) in map.iter_mut() {
                if DATA_KEYWORDS.contains(&k.as_str()) {
                    continue;
                }
                if matches!(k.as_str(), "required" | "type")
                    && let Value::Array(items) = child
                    && items.iter().all(Value::is_string)
                {
                    items.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
                    items.dedup();
                    continue;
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
    for name in oreq.symmetric_difference(&nreq) {
        if op.contains_key(*name) || np.contains_key(*name) {
            continue;
        }
        let loc = join(prefix, name);
        let (before, after) = if nreq.contains(name) {
            ("optional", "required")
        } else {
            ("required", "optional")
        };
        out.push(SchemaChange {
            message: format!("`{loc}` changed from {before} to {after}"),
            location: loc,
        });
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
        if key == "items"
            && let (Some(a), Some(b)) = (a, b)
        {
            walk(&format!("{prefix}[]"), a, b, out);
            continue;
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
    fn required_without_properties_is_reported() {
        let old = json!({"type": "object"});
        let new = json!({"type": "object", "required": ["q"]});
        assert_eq!(
            messages(&old, &new),
            ["`q` changed from optional to required"]
        );
    }

    #[test]
    fn data_keywords_are_left_alone_and_numbers_normalized() {
        let s =
            canonicalize(json!({"default": {"type": ["b", "a"]}, "maximum": 1.0, "minimum": 0.5}));
        assert_eq!(s["default"]["type"], json!(["b", "a"]));
        assert_eq!(s["maximum"].to_string(), "1");
        assert_eq!(s["minimum"].to_string(), "0.5");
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
