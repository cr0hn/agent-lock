//! Export of a lock as a `CycloneDX` 1.6 BOM (JSON): libraries with package URLs,
//! machine-learning models and MCP servers. Deterministic: no timestamp, no serial number.

use serde_json::{Value, json};

use crate::lock::{Lock, ModelStatus};
use crate::rules::Ecosystem;

fn purl(eco: Ecosystem, name: &str, version: &str) -> String {
    match eco {
        Ecosystem::Pypi => format!(
            "pkg:pypi/{}@{version}",
            name.to_lowercase().replace('_', "-")
        ),
        Ecosystem::Npm => format!("pkg:npm/{}@{version}", name.replacen('@', "%40", 1)),
    }
}

fn prop(name: &str, value: &str) -> Value {
    json!({"name": format!("agent-lock:{name}"), "value": value})
}

/// Builds the BOM.
#[must_use]
pub fn export(lock: &Lock) -> Value {
    let mut components = Vec::new();
    for c in &lock.components {
        let kind = serde_json::to_value(c.kind).expect("kind serializes");
        let kind = kind.as_str().unwrap_or_default();
        for r in &c.resolved {
            let sep = if c.ecosystem == Ecosystem::Pypi {
                "=="
            } else {
                "@"
            };
            let Some((name, version)) = r.rsplit_once(sep) else {
                continue;
            };
            let p = purl(c.ecosystem, name, version);
            components.push(json!({
                "type": "library",
                "bom-ref": p,
                "name": name,
                "version": version,
                "purl": p,
                "properties": [prop("kind", kind), prop("rule", &c.id)],
            }));
        }
        if c.resolved.is_empty() {
            components.push(json!({
                "type": "library",
                "bom-ref": format!("component:{}", c.id),
                "name": c.name,
                "properties": [prop("kind", kind), prop("rule", &c.id), prop("version", "unresolved")],
            }));
        }
    }
    for m in &lock.models {
        let status = match m.status {
            ModelStatus::Pinned => "pinned",
            ModelStatus::Alias => "alias",
            ModelStatus::Dynamic => "dynamic",
        };
        let mut c = json!({
            "type": "machine-learning-model",
            "bom-ref": format!("model:{}/{}", m.provider, m.id),
            "name": m.id,
            "supplier": {"name": m.provider},
            "properties": [prop("status", status)],
        });
        if let Some(v) = &m.version {
            c["version"] = json!(v);
        }
        components.push(c);
    }
    for m in &lock.mcp {
        let mut c = json!({
            "type": "application",
            "bom-ref": format!("mcp:{}:{}", m.file, m.name),
            "name": m.package.clone().unwrap_or_else(|| m.name.clone()),
            "properties": [prop("mcp-server", &m.name), prop("config", &m.file)],
        });
        if let Some(v) = &m.version {
            c["version"] = json!(v);
        }
        components.push(c);
    }
    json!({
        "bomFormat": "CycloneDX",
        "specVersion": "1.6",
        "version": 1,
        "metadata": {
            "tools": {"components": [{
                "type": "application",
                "name": "agent-lock",
                "version": env!("CARGO_PKG_VERSION"),
            }]},
        },
        "components": components,
    })
}
