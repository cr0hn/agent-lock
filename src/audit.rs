//! Coverage report and evidence requirements.

use serde::Serialize;

use crate::lock::Lock;
use crate::manifest::Component;

/// How an entry is pinned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Coverage {
    /// The lock holds a digest or the full normalized content.
    Content,
    /// The lock holds a reference (identifier, URL, version) whose target it cannot check.
    Reference,
    /// Nothing was captured.
    Unresolved,
}

/// One audited entry.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    /// Agent id.
    pub agent: String,
    /// Component.
    pub component: Component,
    /// Item id, absent for the model and for whole components.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// Coverage.
    pub coverage: Coverage,
    /// Declared by the project (guardrails, permissions), not observed.
    pub declared: bool,
    /// Short explanation.
    pub detail: String,
}

/// Lists every entry of the lock with its coverage.
#[must_use]
#[allow(clippy::too_many_lines)] // one flat block per component reads better than seven helpers
pub fn audit(lock: &Lock) -> Vec<Entry> {
    let mut out = Vec::new();
    for (agent, a) in &lock.agents {
        let mut push = |component, item: Option<&str>, coverage, detail: String| {
            out.push(Entry {
                agent: agent.clone(),
                component,
                item: item.map(str::to_owned),
                coverage,
                declared: matches!(component, Component::Guardrails | Component::Permissions),
                detail,
            });
        };
        for (c, reason) in &a.unresolved {
            push(*c, None, Coverage::Unresolved, reason.clone());
        }
        if let Some(m) = &a.model {
            let kind = if m.mutable {
                "mutable alias"
            } else {
                "pinned identifier"
            };
            push(
                Component::Model,
                None,
                Coverage::Reference,
                format!(
                    "{}/{} ({kind}; does not prove which weights serve it)",
                    m.provider, m.id
                ),
            );
        }
        for p in a.prompts.iter().flatten() {
            match &p.unresolved {
                Some(r) => push(
                    Component::Prompts,
                    Some(&p.id),
                    Coverage::Unresolved,
                    r.clone(),
                ),
                None => push(
                    Component::Prompts,
                    Some(&p.id),
                    Coverage::Content,
                    format!("sha256{}", if p.template { " of template" } else { "" }),
                ),
            }
        }
        for s in a.skills.iter().flatten() {
            let (cov, detail) = match (&s.unresolved, &s.sha256, &s.files, &s.source) {
                (Some(r), ..) => (Coverage::Unresolved, r.clone()),
                (None, Some(_), Some(f), _) => (
                    Coverage::Content,
                    format!("fingerprint of {} file(s)", f.len()),
                ),
                (None, Some(_), None, _) => (Coverage::Content, "supplied fingerprint".to_owned()),
                (None, None, _, Some(src)) => (Coverage::Reference, format!("source {src}")),
                (None, None, _, None) => (Coverage::Unresolved, "no evidence".to_owned()),
            };
            push(Component::Skills, Some(&s.id), cov, detail);
        }
        for t in a.tools.iter().flatten() {
            match &t.unresolved {
                Some(r) => push(
                    Component::Tools,
                    Some(&t.id),
                    Coverage::Unresolved,
                    r.clone(),
                ),
                None => push(
                    Component::Tools,
                    Some(&t.id),
                    Coverage::Content,
                    if t.output_schema.is_some() {
                        "input and output schema"
                    } else {
                        "input schema"
                    }
                    .to_owned(),
                ),
            }
        }
        for m in a.mcp.iter().flatten() {
            match &m.catalog {
                Some(c) => push(
                    Component::Mcp,
                    Some(&m.id),
                    Coverage::Content,
                    format!(
                        "{} {}; catalog snapshot with {} tool(s), not checked against the live server",
                        m.connection.transport,
                        m.connection.server,
                        c.tools.len()
                    ),
                ),
                None => push(
                    Component::Mcp,
                    Some(&m.id),
                    Coverage::Reference,
                    format!(
                        "{} {}; connection only, no catalog snapshot",
                        m.connection.transport, m.connection.server
                    ),
                ),
            }
        }
        for (c, list) in [
            (Component::Guardrails, &a.guardrails),
            (Component::Permissions, &a.permissions),
        ] {
            for d in list.iter().flatten() {
                let (cov, detail) = match (&d.unresolved, &d.sha256) {
                    (Some(r), _) => (Coverage::Unresolved, r.clone()),
                    (None, Some(_)) => {
                        (Coverage::Content, "declared; definition hashed".to_owned())
                    }
                    (None, None) => (
                        Coverage::Reference,
                        format!(
                            "declared{}",
                            d.version
                                .as_ref()
                                .map(|v| format!(" version {v}"))
                                .unwrap_or_default()
                        ),
                    ),
                };
                push(c, Some(&d.id), cov, detail);
            }
        }
    }
    out.sort_by(|a, b| (&a.agent, a.component, &a.item).cmp(&(&b.agent, b.component, &b.item)));
    out
}

/// Checks that the selected components carry complete evidence. Returns one message per gap.
///
/// Complete means: nothing unresolved; the model is not a mutable alias; every skill
/// has a fingerprint; every MCP connection has a catalog snapshot.
#[must_use]
pub fn missing_evidence(lock: &Lock, required: &[Component]) -> Vec<String> {
    audit(lock)
        .into_iter()
        .filter(|e| required.contains(&e.component))
        .filter_map(|e| {
            let gap = match (e.coverage, e.component) {
                (Coverage::Unresolved, _) => "unresolved",
                (Coverage::Reference, Component::Model)
                    if lock.agents[&e.agent]
                        .model
                        .as_ref()
                        .is_some_and(|m| m.mutable) =>
                {
                    "mutable model alias"
                }
                (Coverage::Reference, Component::Skills) => "skill without fingerprint",
                (Coverage::Reference, Component::Mcp) => "MCP connection without catalog snapshot",
                _ => return None,
            };
            let item = e.item.map(|i| format!(" `{i}`")).unwrap_or_default();
            Some(format!(
                "agent `{}`, {}{item}: {gap} ({})",
                e.agent, e.component, e.detail
            ))
        })
        .collect()
}
