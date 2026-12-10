//! Semantic diff between two locks, by agent, component, item and field.

use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::lock::{AgentLock, Lock};
use crate::manifest::Component;
use crate::schema::{self, compact};

/// Kind of change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ChangeKind {
    /// Present only in the new side.
    Added,
    /// Present only in the old side.
    Removed,
    /// Present in both with different values.
    Changed,
}

/// One difference.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    /// Agent id.
    pub agent: String,
    /// Component, absent when the whole agent was added or removed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<Component>,
    /// Item id inside the component (tool name, prompt id...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// Field inside the item (`input_schema`, `version`, `catalog.tools.x.description`...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// Kind of change.
    pub kind: ChangeKind,
    /// Human explanation.
    pub message: String,
}

/// Something a reviewer must know that is not a difference.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    /// Agent id.
    pub agent: String,
    /// Component.
    pub component: Component,
    /// Item id.
    pub item: String,
    /// Explanation.
    pub message: String,
}

/// Result of comparing two locks.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Report {
    /// Differences, in agent, component and item order.
    pub changes: Vec<Change>,
    /// Notes about the new side.
    pub notes: Vec<Note>,
}

/// Note text for an MCP connection without catalog snapshot.
pub const MCP_NO_SNAPSHOT: &str =
    "no catalog snapshot supplied; the remote catalog was not verified in this run";

/// Compares `old` (approved) with `new` (current or proposed).
#[must_use]
pub fn compare(old: &Lock, new: &Lock) -> Report {
    let mut r = Report::default();
    let ids: BTreeSet<&String> = old.agents.keys().chain(new.agents.keys()).collect();
    for id in ids {
        match (old.agents.get(id), new.agents.get(id)) {
            (Some(a), Some(b)) => agent(&mut r, id, a, b),
            (None, Some(_)) => r.changes.push(whole(id, ChangeKind::Added, "agent added")),
            (Some(_), None) => r
                .changes
                .push(whole(id, ChangeKind::Removed, "agent removed")),
            (None, None) => unreachable!("id comes from one of the maps"),
        }
    }
    r.notes = notes(new);
    r
}

/// Notes for one lock: MCP connections without catalog snapshot.
#[must_use]
pub fn notes(lock: &Lock) -> Vec<Note> {
    let mut out = Vec::new();
    for (id, a) in &lock.agents {
        for m in a.mcp.iter().flatten() {
            if m.catalog.is_none() {
                out.push(Note {
                    agent: id.clone(),
                    component: Component::Mcp,
                    item: m.id.clone(),
                    message: MCP_NO_SNAPSHOT.to_owned(),
                });
            }
        }
    }
    out
}

fn whole(agent: &str, kind: ChangeKind, message: &str) -> Change {
    Change {
        agent: agent.to_owned(),
        component: None,
        item: None,
        field: None,
        kind,
        message: message.to_owned(),
    }
}

fn to_value(a: &AgentLock) -> Map<String, Value> {
    match serde_json::to_value(a).expect("lock types always serialize") {
        Value::Object(m) => m,
        _ => unreachable!("an agent serializes to an object"),
    }
}

#[allow(clippy::many_single_char_names)]
fn agent(r: &mut Report, id: &str, a: &AgentLock, b: &AgentLock) {
    let (va, vb) = (to_value(a), to_value(b));
    for c in Component::ALL {
        let push =
            |r: &mut Report, item: Option<String>, field: Option<String>, kind, message: String| {
                r.changes.push(Change {
                    agent: id.to_owned(),
                    component: Some(c),
                    item,
                    field,
                    kind,
                    message,
                });
            };
        let (ua, ub) = (a.unresolved.get(&c), b.unresolved.get(&c));
        match (ua, ub) {
            (None, Some(reason)) => {
                push(
                    r,
                    None,
                    None,
                    ChangeKind::Removed,
                    format!("no longer captured ({reason})"),
                );
                continue;
            }
            (Some(reason), None) => {
                push(
                    r,
                    None,
                    None,
                    ChangeKind::Added,
                    format!("now captured (was unresolved: {reason})"),
                );
            }
            (Some(x), Some(y)) if x != y => {
                push(
                    r,
                    None,
                    None,
                    ChangeKind::Changed,
                    format!("unresolved reason: {x:?} -> {y:?}"),
                );
                continue;
            }
            (Some(_), Some(_)) => continue,
            (None, None) => {}
        }
        let (old, new) = (va.get(c.as_str()), vb.get(c.as_str()));
        if c == Component::Model {
            if let (Some(o), Some(n)) = (old, new) {
                for f in fields("", o, n) {
                    push(r, None, Some(f.field), ChangeKind::Changed, f.message);
                }
            }
            continue;
        }
        let empty = Vec::new();
        let old = old.and_then(Value::as_array).unwrap_or(&empty);
        let new = new.and_then(Value::as_array).unwrap_or(&empty);
        for item in items(c, old, new) {
            let ItemChange { item, kind, fields } = item;
            if fields.is_empty() {
                let message = match kind {
                    ChangeKind::Added => "added",
                    ChangeKind::Removed => "removed",
                    ChangeKind::Changed => "changed",
                };
                push(r, Some(item.clone()), None, kind, message.to_owned());
            }
            for f in fields {
                push(r, Some(item.clone()), Some(f.field), kind, f.message);
            }
        }
    }
}

struct FieldChange {
    field: String,
    message: String,
}

struct ItemChange {
    item: String,
    kind: ChangeKind,
    fields: Vec<FieldChange>,
}

fn key(v: &Value) -> String {
    v.get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn items(c: Component, old: &[Value], new: &[Value]) -> Vec<ItemChange> {
    let find = |list: &[Value], id: &str| list.iter().find(|v| key(v) == id).cloned();
    let mut ids: Vec<String> = old.iter().map(key).collect();
    for k in new.iter().map(key) {
        if !ids.contains(&k) {
            ids.push(k);
        }
    }
    let mut out = Vec::new();
    for id in ids {
        match (find(old, &id), find(new, &id)) {
            (Some(o), Some(n)) => {
                let fields = fields("", &o, &n);
                if !fields.is_empty() {
                    out.push(ItemChange {
                        item: id,
                        kind: ChangeKind::Changed,
                        fields,
                    });
                }
            }
            (None, Some(_)) => out.push(ItemChange {
                item: id,
                kind: ChangeKind::Added,
                fields: vec![],
            }),
            (Some(_), None) => out.push(ItemChange {
                item: id,
                kind: ChangeKind::Removed,
                fields: vec![],
            }),
            (None, None) => {}
        }
    }
    if c.is_ordered() {
        let common = |a: &[Value], b: &[Value]| -> Vec<String> {
            a.iter()
                .map(key)
                .filter(|k| b.iter().any(|v| key(v) == *k))
                .collect()
        };
        let (oa, na) = (common(old, new), common(new, old));
        if oa != na {
            out.push(ItemChange {
                item: "(order)".to_owned(),
                kind: ChangeKind::Changed,
                fields: vec![FieldChange {
                    field: "order".to_owned(),
                    message: format!("order changed: [{}] -> [{}]", oa.join(", "), na.join(", ")),
                }],
            });
        }
    }
    out
}

fn join(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_owned()
    } else {
        format!("{prefix}.{key}")
    }
}

/// Field-level differences with knowledge of schemas, catalogs and skill files.
fn fields(prefix: &str, old: &Value, new: &Value) -> Vec<FieldChange> {
    let mut out = Vec::new();
    let (Value::Object(o), Value::Object(n)) = (old, new) else {
        if old != new {
            out.push(FieldChange {
                field: prefix.to_owned(),
                message: format!("{}: {} -> {}", label(prefix), compact(old), compact(new)),
            });
        }
        return out;
    };
    let keys: BTreeSet<&String> = o.keys().chain(n.keys()).collect();
    for k in keys {
        let path = join(prefix, k);
        match (o.get(k), n.get(k)) {
            (Some(a), Some(b)) if a == b => {}
            (Some(a), Some(b)) if k == "input_schema" || k == "output_schema" => {
                let side = if k == "input_schema" {
                    "input"
                } else {
                    "output"
                };
                for s in schema::diff(a, b) {
                    out.push(FieldChange {
                        field: path.clone(),
                        message: format!("{side}: {}", s.message),
                    });
                }
            }
            (Some(Value::Array(a)), Some(Value::Array(b))) if k == "tools" => {
                for item in items(Component::Tools, a, b) {
                    let base = format!("{path}.{}", item.item);
                    let verb = match item.kind {
                        ChangeKind::Added => "added to the catalog",
                        ChangeKind::Removed => "removed from the catalog",
                        ChangeKind::Changed => "",
                    };
                    if item.fields.is_empty() {
                        out.push(FieldChange {
                            field: base.clone(),
                            message: format!("catalog tool `{}` {verb}", item.item),
                        });
                    }
                    for f in item.fields {
                        out.push(FieldChange {
                            field: format!("{base}.{}", f.field),
                            message: format!("catalog tool `{}` {}", item.item, f.message),
                        });
                    }
                }
            }
            (Some(Value::Object(_)), Some(Value::Object(_))) => {
                out.extend(fields(&path, &o[k], &n[k]));
            }
            (Some(a), Some(b)) => out.push(FieldChange {
                message: format!("{}: {} -> {}", label(&path), compact(a), compact(b)),
                field: path,
            }),
            (None, Some(b)) => out.push(FieldChange {
                message: format!("{} added: {}", label(&path), compact(b)),
                field: path,
            }),
            (Some(a), None) => out.push(FieldChange {
                message: format!("{} removed (was {})", label(&path), compact(a)),
                field: path,
            }),
            (None, None) => {}
        }
    }
    out
}

fn label(path: &str) -> String {
    if path.is_empty() {
        "value".to_owned()
    } else {
        path.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lock(v: &Value) -> Lock {
        Lock::from_slice(v.to_string().as_bytes(), "test").unwrap()
    }

    #[test]
    fn identical_locks_have_no_changes() {
        let l = lock(&json!({"lock_version": 1, "agents": {"a": {"tools": []}}}));
        assert_eq!(compare(&l, &l).changes, []);
    }

    #[test]
    fn prompt_reorder_is_reported_but_permission_reorder_cannot_happen() {
        let a = lock(&json!({"lock_version": 1, "agents": {"a": {"prompts": [
            {"id": "x", "sha256": "0".repeat(64)}, {"id": "y", "sha256": "1".repeat(64)}]}}}));
        let b = lock(&json!({"lock_version": 1, "agents": {"a": {"prompts": [
            {"id": "y", "sha256": "1".repeat(64)}, {"id": "x", "sha256": "0".repeat(64)}]}}}));
        let r = compare(&a, &b);
        assert_eq!(r.changes.len(), 1);
        assert_eq!(r.changes[0].message, "order changed: [x, y] -> [y, x]");
    }

    #[test]
    fn mcp_catalog_description_change_is_explained() {
        let base = |d: &str| {
            lock(&json!({"lock_version": 1, "agents": {"a": {"mcp": [{
            "id": "t", "connection": {"transport": "stdio", "server": "x"},
            "catalog": {"tools": [{"id": "search", "description": d, "input_schema": {}}]}}]}}}))
        };
        let r = compare(&base("old"), &base("new"));
        assert_eq!(r.changes.len(), 1);
        assert_eq!(
            r.changes[0].message,
            "catalog tool `search` description: \"old\" -> \"new\""
        );
    }
}
