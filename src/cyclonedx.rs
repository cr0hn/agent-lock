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
    json!({"name": format!("ai-lockfile:{name}"), "value": value})
}

/// `base`, or `base#2`, `base#3`... when a component already uses it.
fn unique_ref(components: &[Value], base: &str) -> String {
    let taken = |r: &str| components.iter().any(|c| c["bom-ref"] == r);
    let mut r = base.to_owned();
    let mut n = 2;
    while taken(&r) {
        r = format!("{base}#{n}");
        n += 1;
    }
    r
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
            // A package shared by several rules is one component; the rules are all listed.
            if let Some(i) = components.iter().position(|x: &Value| x["bom-ref"] == p) {
                if let Some(props) = components[i]["properties"].as_array_mut() {
                    props.push(prop("rule", &c.id));
                }
                continue;
            }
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
            "bom-ref": unique_ref(
                &components,
                &format!(
                    "model:{}/{}{}",
                    m.provider,
                    m.id,
                    m.via.as_ref().map_or_else(String::new, |v| format!("?via={v}"))
                ),
            ),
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
            "bom-ref": unique_ref(&components, &format!("mcp:{}:{}", m.file, m.name)),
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
                "name": "ai-lockfile",
                "version": env!("CARGO_PKG_VERSION"),
            }]},
        },
        "components": components,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn bom_refs_are_unique() {
        let lock: Lock = toml::from_str(
            r#"
version = 1
rules = "x"
[[component]]
id = "bedrock"
name = "Bedrock"
kind = "provider-sdk"
ecosystem = "pypi"
resolved = ["boto3==1.35.0"]
[[component]]
id = "s3"
name = "S3"
kind = "provider-sdk"
ecosystem = "pypi"
resolved = ["boto3==1.35.0"]
[[model]]
provider = "openai"
id = "gpt-4o"
status = "alias"
via = "openrouter"
files = ["a.py"]
[[model]]
provider = "openai"
id = "gpt-4o"
status = "alias"
via = "litellm"
files = ["b.py"]
"#,
        )
        .unwrap();
        let bom = export(&lock);
        let comps = bom["components"].as_array().unwrap();
        let refs: Vec<&str> = comps
            .iter()
            .map(|c| c["bom-ref"].as_str().unwrap())
            .collect();
        assert_eq!(
            refs.iter().collect::<HashSet<_>>().len(),
            refs.len(),
            "{refs:?}"
        );
        assert_eq!(refs.iter().filter(|r| r.contains("boto3")).count(), 1);
        assert!(refs.iter().any(|r| r.contains("via=openrouter")));
    }
}
