//! `agent-lock` pins and verifies the observable configuration of AI agents.
//!
//! The pipeline is: manifest JSON ([`manifest`]) -> normalized lock ([`lock`]) ->
//! semantic comparison ([`diff`]) or coverage report ([`audit`]) -> terminal output ([`render`]).
//! See `docs/format.md` for the manifest and lockfile contracts.

pub mod audit;
pub mod diff;
pub mod error;
pub mod hash;
pub mod lock;
pub mod manifest;
pub mod render;
pub mod schema;

use std::io::Read as _;
use std::path::Path;

pub use error::{Error, Result};
pub use lock::Lock;
pub use manifest::{Component, Manifest};

/// Reads manifests from files; `-` reads standard input (at most once).
pub fn read_manifests(sources: &[impl AsRef<Path>]) -> Result<Vec<(String, Manifest)>> {
    let mut stdin_used = false;
    let mut out = Vec::with_capacity(sources.len());
    for src in sources {
        let src = src.as_ref();
        let (origin, bytes) = if src == Path::new("-") {
            if stdin_used {
                return Err(Error::invalid(
                    "<stdin>",
                    "standard input can be given only once",
                ));
            }
            stdin_used = true;
            let mut buf = Vec::new();
            std::io::stdin()
                .read_to_end(&mut buf)
                .map_err(|e| Error::io("<stdin>", e))?;
            ("<stdin>".to_owned(), buf)
        } else {
            let bytes = std::fs::read(src).map_err(|e| Error::io(src, e))?;
            (src.display().to_string(), bytes)
        };
        let manifest = Manifest::from_slice(&bytes, &origin)?;
        out.push((origin, manifest));
    }
    Ok(out)
}

/// JSON Schema of the manifest format.
#[must_use]
pub fn manifest_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Manifest)).expect("schema serializes")
}

/// JSON Schema of the lockfile format.
#[must_use]
pub fn lock_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Lock)).expect("schema serializes")
}
