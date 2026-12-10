//! Coverage report of a lock and the `--require` policies.

use std::fmt::Write as _;

use serde::Serialize;

use crate::lock::{Lock, ModelStatus};

/// A policy a build can require.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum Requirement {
    /// Every model reference is a pinned snapshot (no aliases, nothing chosen at runtime).
    PinnedModels,
    /// Every MCP server launched from a package fixes its version.
    PinnedMcp,
    /// Every component has a version resolved by a lockfile.
    ResolvedVersions,
    /// At least one guardrail is detected.
    Guardrails,
}

/// Coverage summary.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Audit {
    /// Components by kind and how many have a resolved version.
    pub components: usize,
    /// Components without a version from a lockfile.
    pub unresolved_components: Vec<String>,
    /// Pinned model ids.
    pub pinned_models: Vec<String>,
    /// Alias model ids.
    pub alias_models: Vec<String>,
    /// Models chosen at runtime.
    pub dynamic_models: Vec<String>,
    /// Guardrails (libraries and usages).
    pub guardrails: Vec<String>,
    /// MCP servers whose package version is pinned.
    pub pinned_mcp: Vec<String>,
    /// MCP servers launched from a package without a version.
    pub unpinned_mcp: Vec<String>,
    /// Remote MCP servers (URL): the lock records the URL, not what it serves.
    pub remote_mcp: Vec<String>,
    /// Tools found.
    pub tools: usize,
    /// Inline prompts hashed.
    pub prompts: usize,
    /// AI files hashed.
    pub files: usize,
    /// Settings recorded.
    pub settings: usize,
    /// Provider env var names.
    pub env: usize,
}

/// Builds the coverage summary.
#[must_use]
pub fn audit(lock: &Lock) -> Audit {
    let mut a = Audit {
        components: lock.components.len(),
        tools: lock.tools.len(),
        prompts: lock.prompts.len(),
        files: lock.files.len(),
        settings: lock.settings.len(),
        env: lock.env.len(),
        ..Audit::default()
    };
    for c in &lock.components {
        if c.resolved.is_empty() {
            a.unresolved_components
                .push(format!("{} ({})", c.name, c.id));
        }
        if c.kind == crate::rules::Kind::Guardrail {
            a.guardrails.push(c.name.clone());
        }
    }
    for m in &lock.models {
        let label = format!("{} {}", m.provider, m.id);
        match m.status {
            ModelStatus::Pinned => a.pinned_models.push(label),
            ModelStatus::Alias => a.alias_models.push(label),
            ModelStatus::Dynamic => a.dynamic_models.push(label),
        }
    }
    for g in &lock.guardrails {
        let mut s = g.name.clone();
        if let Some(i) = &g.identifier {
            let _ = write!(s, " {i}");
        }
        if let Some(v) = &g.version {
            let _ = write!(s, " version {v}");
        }
        a.guardrails.push(s);
    }
    for m in &lock.mcp {
        let label = format!("{} ({})", m.name, m.file);
        match (&m.package, &m.version, &m.url) {
            (Some(_), Some(v), _) if v != "latest" => a.pinned_mcp.push(label),
            (None, _, Some(_)) => a.remote_mcp.push(label),
            _ => a.unpinned_mcp.push(label),
        }
    }
    a
}

/// Checks the requirements; one message per failure.
#[must_use]
pub fn check(lock: &Lock, required: &[Requirement]) -> Vec<String> {
    let a = audit(lock);
    let mut out = Vec::new();
    for r in required {
        match r {
            Requirement::PinnedModels => {
                for m in a.alias_models.iter().chain(&a.dynamic_models) {
                    out.push(format!("model not pinned: {m}"));
                }
            }
            Requirement::PinnedMcp => {
                for m in &a.unpinned_mcp {
                    out.push(format!("MCP server without pinned version: {m}"));
                }
            }
            Requirement::ResolvedVersions => {
                for c in &a.unresolved_components {
                    out.push(format!("component without a version in any lockfile: {c}"));
                }
            }
            Requirement::Guardrails => {
                if a.guardrails.is_empty() {
                    out.push("no guardrail detected".to_owned());
                }
            }
        }
    }
    out
}

/// Renders the audit for the terminal.
#[must_use]
pub fn render(a: &Audit) -> String {
    let mut s = String::new();
    let list = |s: &mut String, title: &str, items: &[String]| {
        let _ = writeln!(s, "{title}: {}", items.len());
        for i in items {
            let _ = writeln!(s, "  {i}");
        }
    };
    let _ = writeln!(
        s,
        "Components: {} ({} without a locked version)",
        a.components,
        a.unresolved_components.len()
    );
    for c in &a.unresolved_components {
        let _ = writeln!(s, "  no locked version: {c}");
    }
    list(&mut s, "Pinned models", &a.pinned_models);
    list(
        &mut s,
        "Alias models (the provider can change what they serve)",
        &a.alias_models,
    );
    list(
        &mut s,
        "Models chosen at runtime (not captured)",
        &a.dynamic_models,
    );
    list(&mut s, "Guardrails", &a.guardrails);
    list(&mut s, "MCP servers with pinned version", &a.pinned_mcp);
    list(
        &mut s,
        "MCP servers without pinned version",
        &a.unpinned_mcp,
    );
    list(
        &mut s,
        "Remote MCP servers (URL recorded, served tools not verified)",
        &a.remote_mcp,
    );
    let _ = writeln!(
        s,
        "Tools: {}, inline prompts: {}, AI files: {}, settings: {}, provider env vars: {}",
        a.tools, a.prompts, a.files, a.settings, a.env
    );
    s.push_str(
        "\nThe lock records what the code shows. A model id does not prove which weights serve it, \
a declared guardrail does not prove it runs, and values chosen at runtime are not captured.\n",
    );
    s
}
