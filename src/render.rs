//! Human readable terminal output.

use std::fmt::Write as _;

use crate::audit::{Coverage, Entry};
use crate::diff::{Note, Report};

/// Renders a diff report grouped by agent and item.
#[must_use]
pub fn report(r: &Report) -> String {
    let mut s = String::new();
    let mut agent = None;
    let mut group = None;
    for c in &r.changes {
        if agent != Some(&c.agent) {
            let _ = writeln!(s, "Agent: {}", c.agent);
            agent = Some(&c.agent);
            group = None;
        }
        let Some(component) = c.component else {
            let _ = writeln!(s, "  {}", c.message);
            continue;
        };
        let key = (component, c.item.as_deref());
        match c.item.as_deref() {
            None => {
                let _ = writeln!(s, "  {}: {}", component.label(), c.message);
                group = None;
            }
            Some(item) => {
                if group != Some(key) {
                    let _ = writeln!(s, "  {}: {item}", component.label());
                    group = Some(key);
                }
                let _ = writeln!(s, "    {}", c.message);
            }
        }
    }
    s.push_str(&notes(&r.notes));
    s
}

/// Renders notes.
#[must_use]
pub fn notes(notes: &[Note]) -> String {
    let mut s = String::new();
    if !notes.is_empty() {
        s.push_str("Notes:\n");
        for n in notes {
            let _ = writeln!(
                s,
                "  Agent {}, {} {}: {}",
                n.agent,
                n.component.label(),
                n.item,
                n.message
            );
        }
    }
    s
}

/// Renders the audit table and its summary.
#[must_use]
pub fn audit(entries: &[Entry]) -> String {
    let mut s = String::new();
    let mut agent = None;
    for e in entries {
        if agent != Some(&e.agent) {
            let _ = writeln!(s, "Agent: {}", e.agent);
            agent = Some(&e.agent);
        }
        let cov = match e.coverage {
            Coverage::Content => "content",
            Coverage::Reference => "reference",
            Coverage::Unresolved => "unresolved",
        };
        let what = match &e.item {
            Some(i) => format!("{} {i}", e.component.label()),
            None => e.component.label().to_owned(),
        };
        let _ = writeln!(s, "  {cov:<10}  {what:<32}  {}", e.detail);
    }
    let count = |c| entries.iter().filter(|e| e.coverage == c).count();
    let _ = writeln!(
        s,
        "\n{} pinned by content, {} recorded by reference, {} unresolved",
        count(Coverage::Content),
        count(Coverage::Reference),
        count(Coverage::Unresolved)
    );
    s.push_str(
        "This report covers captured evidence only. It does not show known vulnerabilities, \
signatures, served model weights, live MCP behaviour or effective permissions.\n",
    );
    s
}
