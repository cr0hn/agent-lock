//! Lockfile format and its construction from manifests.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Component as PathComponent, Path};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{Error, Result};
use crate::hash::{fingerprint, is_sha256_hex, sha256_hex};
use crate::manifest::{
    AgentInput, Component, DeclaredInput, Manifest, McpCatalogInput, McpInput, PromptInput,
    SkillInput, ToolInput,
};
use crate::schema;

/// Lock format version written by this build.
pub const LOCK_VERSION: u32 = 1;

/// Default lockfile name.
pub const DEFAULT_LOCK_PATH: &str = "agent.lock.json";

/// Lockfile document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    /// Must be `1`.
    pub lock_version: u32,
    /// Agents by identifier.
    pub agents: BTreeMap<String, AgentLock>,
}

/// Locked evidence for one agent. A component missing here is listed in `unresolved`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentLock {
    /// Model reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelLock>,
    /// Prompts, in configuration order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompts: Option<Vec<PromptLock>>,
    /// Skills, sorted by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<SkillLock>>,
    /// Local tools, sorted by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<ToolLock>>,
    /// MCP connections, sorted by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp: Option<Vec<McpLock>>,
    /// Declared guardrails, in configuration order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guardrails: Option<Vec<DeclaredLock>>,
    /// Declared permissions, sorted by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<Vec<DeclaredLock>>,
    /// Components not captured, with the reason.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unresolved: BTreeMap<Component, String>,
}

/// Locked model reference.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelLock {
    /// Provider name.
    pub provider: String,
    /// Model identifier.
    pub id: String,
    /// The identifier is an alias that can move.
    #[serde(default, skip_serializing_if = "is_false")]
    pub mutable: bool,
    /// Explicit inference options.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub options: Map<String, Value>,
}

/// Locked prompt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PromptLock {
    /// Identifier.
    pub id: String,
    /// Relative path of the source file, when it came from a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// SHA-256 of the exact content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// The content is a template.
    #[serde(default, skip_serializing_if = "is_false")]
    pub template: bool,
    /// Why it was not captured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved: Option<String>,
}

/// Locked skill.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillLock {
    /// Identifier.
    pub id: String,
    /// Origin reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Relative path that was fingerprinted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Aggregate fingerprint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Per-file digests, relative to `path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<BTreeMap<String, String>>,
    /// Why it was not captured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved: Option<String>,
}

/// Locked local tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolLock {
    /// Name.
    pub id: String,
    /// Description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Canonical input schema.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_schema: Option<Value>,
    /// Canonical output schema.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    /// Why it was not captured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved: Option<String>,
}

/// Locked MCP connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct McpLock {
    /// Identifier.
    pub id: String,
    /// Connection configuration (by reference).
    pub connection: McpConnectionLock,
    /// Catalog snapshot supplied by the project. Absent when none was supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog: Option<McpCatalogLock>,
}

/// MCP connection configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct McpConnectionLock {
    /// Transport.
    pub transport: String,
    /// Server reference.
    pub server: String,
}

/// MCP catalog snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct McpCatalogLock {
    /// Tools, sorted by name.
    pub tools: Vec<McpToolLock>,
}

/// One tool of an MCP catalog snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct McpToolLock {
    /// Tool name.
    pub id: String,
    /// Title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Canonical input schema.
    pub input_schema: Value,
    /// Canonical output schema.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_schema: Option<Value>,
    /// Annotations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotations: Option<Map<String, Value>>,
}

/// Locked guardrail or permission. Always declared evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeclaredLock {
    /// Identifier.
    pub id: String,
    /// Declared version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Reference to the definition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Public configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<Map<String, Value>>,
    /// Relative path of the definition file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// SHA-256 of the definition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Why it was not captured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved: Option<String>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes a reference
fn is_false(b: &bool) -> bool {
    !*b
}

/// Reason recorded for a component the manifest does not mention at all.
pub const NOT_PROVIDED: &str = "not provided by the exporter";

impl Lock {
    /// Builds the lock from parsed manifests. Relative paths resolve against `root`.
    pub fn build(manifests: &[(String, Manifest)], root: &Path) -> Result<Self> {
        let mut agents = BTreeMap::new();
        for (origin, manifest) in manifests {
            for agent in &manifest.agents {
                let ctx = Ctx {
                    origin,
                    root,
                    agent: &agent.id,
                };
                check_id(&ctx, "agent", &agent.id)?;
                let locked = build_agent(&ctx, agent)?;
                if agents.insert(agent.id.clone(), locked).is_some() {
                    return Err(Error::invalid(
                        origin.as_str(),
                        format!("duplicate agent id `{}`", agent.id),
                    ));
                }
            }
        }
        Ok(Self {
            lock_version: LOCK_VERSION,
            agents,
        })
    }

    /// Canonical bytes: sorted keys, two-space indent, trailing newline.
    #[must_use]
    pub fn to_canonical_bytes(&self) -> Vec<u8> {
        // Going through `Value` sorts every object key (serde_json `Map` is a BTreeMap).
        let value = serde_json::to_value(self).expect("lock types always serialize");
        let mut out = serde_json::to_vec_pretty(&value).expect("values always serialize");
        out.push(b'\n');
        out
    }

    /// Parses and validates a lockfile.
    pub fn from_slice(bytes: &[u8], origin: &str) -> Result<Self> {
        let de = &mut serde_json::Deserializer::from_slice(bytes);
        let lock: Self = serde_path_to_error::deserialize(de).map_err(|e| Error::Parse {
            origin: origin.to_owned(),
            message: format!("{} (at `{}`)", e.inner(), e.path()),
        })?;
        if lock.lock_version != LOCK_VERSION {
            return Err(Error::invalid(
                origin,
                format!(
                    "unsupported lock_version {} (this build reads {LOCK_VERSION})",
                    lock.lock_version
                ),
            ));
        }
        Ok(lock)
    }

    /// Reads and validates a lockfile from disk.
    pub fn read(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).map_err(|e| Error::io(path, e))?;
        Self::from_slice(&bytes, &path.display().to_string())
    }

    /// Writes the lock atomically (temp file in the same directory, then rename).
    /// Returns `false` and leaves the file untouched when its bytes are already identical.
    /// A symlinked lock path is resolved and its target replaced; existing permissions are kept.
    pub fn write(&self, path: &Path) -> Result<bool> {
        let bytes = self.to_canonical_bytes();
        if fs::read(path).is_ok_and(|current| current == bytes) {
            return Ok(false);
        }
        let resolved;
        let path = if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
            resolved = fs::canonicalize(path).map_err(|e| Error::io(path, e))?;
            resolved.as_path()
        } else {
            path
        };
        let dir = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| Error::io(dir, e))?;
        let perms = match fs::metadata(path) {
            Ok(m) => Some(m.permissions()),
            Err(_) => default_permissions(),
        };
        if let Some(perms) = perms {
            tmp.as_file()
                .set_permissions(perms)
                .map_err(|e| Error::io(tmp.path(), e))?;
        }
        tmp.write_all(&bytes)
            .and_then(|()| tmp.as_file().sync_all())
            .map_err(|e| Error::io(tmp.path(), e))?;
        tmp.persist(path).map_err(|e| Error::io(path, e.error))?;
        // Make the rename durable; not supported on every platform, so best effort.
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(true)
    }
}

/// A committed file must be readable by other users (CI runners); temp files start at 0600.
#[cfg(unix)]
#[allow(clippy::unnecessary_wraps)] // same signature as the non-unix variant
fn default_permissions() -> Option<fs::Permissions> {
    use std::os::unix::fs::PermissionsExt as _;
    Some(fs::Permissions::from_mode(0o644))
}

#[cfg(not(unix))]
fn default_permissions() -> Option<fs::Permissions> {
    None
}

struct Ctx<'a> {
    origin: &'a str,
    root: &'a Path,
    agent: &'a str,
}

impl Ctx<'_> {
    fn err(&self, what: &str, message: impl AsRef<str>) -> Error {
        Error::invalid(
            self.origin,
            format!("agent `{}`, {what}: {}", self.agent, message.as_ref()),
        )
    }

    /// Reads a file under the root. Rejects absolute paths.
    fn read(&self, what: &str, rel: &str) -> Result<(String, Vec<u8>)> {
        let rel = self.rel_path(what, rel)?;
        let full = self.root.join(&rel);
        let bytes =
            fs::read(&full).map_err(|e| self.err(what, format!("cannot read `{rel}`: {e}")))?;
        Ok((rel, bytes))
    }

    fn rel_path(&self, what: &str, rel: &str) -> Result<String> {
        let slashed = rel.replace('\\', "/");
        let mut parts = Vec::new();
        for c in Path::new(&slashed).components() {
            match c {
                PathComponent::Normal(s) => parts.push(s.to_str().unwrap_or_default()),
                PathComponent::CurDir => {}
                PathComponent::ParentDir | PathComponent::RootDir | PathComponent::Prefix(_) => {
                    return Err(self.err(
                        what,
                        format!("path `{rel}` must be relative to the root and stay inside it"),
                    ));
                }
            }
        }
        if parts.is_empty() {
            return Err(self.err(what, format!("path `{rel}` is empty")));
        }
        Ok(parts.join("/"))
    }
}

fn check_id(ctx: &Ctx<'_>, what: &str, id: &str) -> Result<()> {
    if id.trim().is_empty() || id.chars().any(char::is_control) {
        return Err(ctx.err(what, format!("invalid id {id:?}")));
    }
    Ok(())
}

/// Keys whose value is a credential, compared after lowercasing and replacing `-` with `_`.
const CREDENTIAL_KEYS: &[&str] = &[
    "api_key",
    "apikey",
    "password",
    "passwd",
    "secret",
    "token",
    "access_token",
    "refresh_token",
    "auth_token",
    "bearer_token",
    "client_secret",
    "authorization",
    "cookie",
    "private_key",
    "headers",
    "env",
];

fn is_credential_key(k: &str) -> bool {
    let key = k.trim_start_matches('-').to_lowercase().replace('-', "_");
    CREDENTIAL_KEYS
        .iter()
        .any(|c| key == *c || key.ends_with(&format!("_{c}")))
}

fn reject_credentials(ctx: &Ctx<'_>, what: &str, map: &Map<String, Value>) -> Result<()> {
    for (k, v) in map {
        if is_credential_key(k) {
            return Err(ctx.err(
                what,
                format!("key `{k}` looks like a credential or a header/env map; export only public configuration"),
            ));
        }
        reject_credentials_in(ctx, what, v)?;
    }
    Ok(())
}

fn reject_credentials_in(ctx: &Ctx<'_>, what: &str, v: &Value) -> Result<()> {
    match v {
        Value::Object(inner) => reject_credentials(ctx, what, inner),
        Value::Array(items) => items
            .iter()
            .try_for_each(|i| reject_credentials_in(ctx, what, i)),
        _ => Ok(()),
    }
}

/// Rejects credentials in a server reference: URL userinfo, credential-like query
/// parameters and command-line flags (`--token x`, `--api-key=x`).
fn reject_server_credentials(ctx: &Ctx<'_>, what: &str, server: &str) -> Result<()> {
    if let Some((_, rest)) = server.split_once("://") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        if authority.contains('@') {
            return Err(ctx.err(what, "server URL must not embed credentials"));
        }
    }
    let query = server.split_once('?').map(|(_, q)| q).unwrap_or_default();
    let keys = query
        .split(['&', '#'])
        .chain(server.split_whitespace().filter(|t| t.starts_with('-')))
        .map(|t| t.split('=').next().unwrap_or_default());
    for key in keys {
        if !key.is_empty() && is_credential_key(key) {
            return Err(ctx.err(
                what,
                format!("server reference contains `{key}`, which looks like a credential; pass secrets at runtime, not in the manifest"),
            ));
        }
    }
    Ok(())
}

fn check_unique<'a>(
    ctx: &Ctx<'_>,
    component: Component,
    ids: impl Iterator<Item = &'a str>,
) -> Result<()> {
    let mut seen = BTreeSet::new();
    for id in ids {
        check_id(ctx, component.as_str(), id)?;
        if !seen.insert(id) {
            return Err(ctx.err(component.as_str(), format!("duplicate id `{id}`")));
        }
    }
    Ok(())
}

fn sha_field(ctx: &Ctx<'_>, what: &str, s: &str) -> Result<String> {
    let s = s.to_ascii_lowercase();
    if is_sha256_hex(&s) {
        Ok(s)
    } else {
        Err(ctx.err(what, "sha256 must be 64 hexadecimal characters"))
    }
}

/// Resolves `path` / `text` / `sha256` to `(path, sha256)`; at most one may be set.
fn content(
    ctx: &Ctx<'_>,
    what: &str,
    path: Option<&String>,
    text: Option<&String>,
    sha: Option<&String>,
) -> Result<(Option<String>, Option<String>)> {
    match (path, text, sha) {
        (None, None, None) => Ok((None, None)),
        (Some(p), None, None) => {
            let (rel, bytes) = ctx.read(what, p)?;
            Ok((Some(rel), Some(sha256_hex(&bytes))))
        }
        (None, Some(t), None) => Ok((None, Some(sha256_hex(t.as_bytes())))),
        (None, None, Some(s)) => Ok((None, Some(sha_field(ctx, what, s)?))),
        _ => Err(ctx.err(what, "give only one of `path`, `text` or `sha256`")),
    }
}

fn unresolved_reason(
    ctx: &Ctx<'_>,
    what: &str,
    reason: Option<&String>,
    has_evidence: bool,
) -> Result<Option<String>> {
    match reason {
        Some(r) if has_evidence => Err(ctx.err(
            what,
            format!("`unresolved` ({r:?}) cannot be combined with evidence fields"),
        )),
        Some(r) if r.trim().is_empty() => Err(ctx.err(what, "`unresolved` needs a reason")),
        Some(r) => Ok(Some(r.clone())),
        None if has_evidence => Ok(None),
        None => Err(ctx.err(
            what,
            "no evidence given; add evidence fields or `unresolved` with a reason",
        )),
    }
}

fn build_agent(ctx: &Ctx<'_>, a: &AgentInput) -> Result<AgentLock> {
    let mut lock = AgentLock::default();
    let present = |c: Component| match c {
        Component::Model => a.model.is_some(),
        Component::Prompts => a.prompts.is_some(),
        Component::Skills => a.skills.is_some(),
        Component::Tools => a.tools.is_some(),
        Component::Mcp => a.mcp.is_some(),
        Component::Guardrails => a.guardrails.is_some(),
        Component::Permissions => a.permissions.is_some(),
    };
    for c in Component::ALL {
        match (present(c), a.unresolved.get(&c)) {
            (true, Some(_)) => {
                return Err(ctx.err(c.as_str(), "is both given and listed in `unresolved`"));
            }
            (false, Some(r)) if r.trim().is_empty() => {
                return Err(ctx.err(c.as_str(), "`unresolved` needs a reason"));
            }
            (false, Some(r)) => {
                lock.unresolved.insert(c, r.clone());
            }
            (false, None) => {
                lock.unresolved.insert(c, NOT_PROVIDED.to_owned());
            }
            (true, None) => {}
        }
    }

    if let Some(m) = &a.model {
        if m.provider.trim().is_empty() || m.id.trim().is_empty() {
            return Err(ctx.err("model", "`provider` and `id` must not be empty"));
        }
        reject_credentials(ctx, "model.options", &m.options)?;
        lock.model = Some(ModelLock {
            provider: m.provider.clone(),
            id: m.id.clone(),
            mutable: m.mutable,
            options: schema::normalize_map(m.options.clone()),
        });
    }
    if let Some(items) = &a.prompts {
        check_unique(ctx, Component::Prompts, items.iter().map(|i| i.id.as_str()))?;
        lock.prompts = Some(
            items
                .iter()
                .map(|i| prompt(ctx, i))
                .collect::<Result<_>>()?,
        );
    }
    if let Some(items) = &a.skills {
        check_unique(ctx, Component::Skills, items.iter().map(|i| i.id.as_str()))?;
        lock.skills = Some(sorted(
            items.iter().map(|i| skill(ctx, i)).collect::<Result<_>>()?,
            |s: &SkillLock| s.id.clone(),
        ));
    }
    if let Some(items) = &a.tools {
        check_unique(ctx, Component::Tools, items.iter().map(|i| i.id.as_str()))?;
        lock.tools = Some(sorted(
            items.iter().map(|i| tool(ctx, i)).collect::<Result<_>>()?,
            |t: &ToolLock| t.id.clone(),
        ));
    }
    if let Some(items) = &a.mcp {
        check_unique(ctx, Component::Mcp, items.iter().map(|i| i.id.as_str()))?;
        lock.mcp = Some(sorted(
            items.iter().map(|i| mcp(ctx, i)).collect::<Result<_>>()?,
            |m: &McpLock| m.id.clone(),
        ));
    }
    if let Some(items) = &a.guardrails {
        check_unique(
            ctx,
            Component::Guardrails,
            items.iter().map(|i| i.id.as_str()),
        )?;
        lock.guardrails = Some(
            items
                .iter()
                .map(|i| declared(ctx, "guardrail", i))
                .collect::<Result<_>>()?,
        );
    }
    if let Some(items) = &a.permissions {
        check_unique(
            ctx,
            Component::Permissions,
            items.iter().map(|i| i.id.as_str()),
        )?;
        lock.permissions = Some(sorted(
            items
                .iter()
                .map(|i| declared(ctx, "permission", i))
                .collect::<Result<_>>()?,
            |d: &DeclaredLock| d.id.clone(),
        ));
    }
    Ok(lock)
}

fn sorted<T>(mut v: Vec<T>, key: impl Fn(&T) -> String) -> Vec<T> {
    v.sort_by_key(key);
    v
}

fn prompt(ctx: &Ctx<'_>, p: &PromptInput) -> Result<PromptLock> {
    let what = format!("prompt `{}`", p.id);
    let (path, sha256) = content(
        ctx,
        &what,
        p.path.as_ref(),
        p.text.as_ref(),
        p.sha256.as_ref(),
    )?;
    let unresolved = unresolved_reason(ctx, &what, p.unresolved.as_ref(), sha256.is_some())?;
    Ok(PromptLock {
        id: p.id.clone(),
        path,
        sha256,
        template: p.template,
        unresolved,
    })
}

fn skill(ctx: &Ctx<'_>, s: &SkillInput) -> Result<SkillLock> {
    let what = format!("skill `{}`", s.id);
    let (path, sha256, files) = match (&s.path, &s.sha256) {
        (Some(_), Some(_)) => return Err(ctx.err(&what, "give `path` or `sha256`, not both")),
        (Some(p), None) => {
            let rel = ctx.rel_path(&what, p)?;
            let (digest, files) =
                fingerprint(&ctx.root.join(&rel)).map_err(|e| ctx.err(&what, e.to_string()))?;
            (Some(rel), Some(digest), Some(files))
        }
        (None, Some(h)) => (None, Some(sha_field(ctx, &what, h)?), None),
        (None, None) => (None, None, None),
    };
    let has_evidence = sha256.is_some() || s.source.is_some();
    let unresolved = unresolved_reason(ctx, &what, s.unresolved.as_ref(), has_evidence)?;
    Ok(SkillLock {
        id: s.id.clone(),
        source: s.source.clone(),
        path,
        sha256,
        files,
        unresolved,
    })
}

fn check_schema(ctx: &Ctx<'_>, what: &str, v: &Value) -> Result<Value> {
    if v.is_object() || v.is_boolean() {
        Ok(schema::canonicalize(v.clone()))
    } else {
        Err(ctx.err(what, "a JSON Schema must be an object or a boolean"))
    }
}

fn tool(ctx: &Ctx<'_>, t: &ToolInput) -> Result<ToolLock> {
    let what = format!("tool `{}`", t.id);
    let input_schema = t
        .input_schema
        .as_ref()
        .map(|s| check_schema(ctx, &what, s))
        .transpose()?;
    let output_schema = t
        .output_schema
        .as_ref()
        .map(|s| check_schema(ctx, &what, s))
        .transpose()?;
    let unresolved = unresolved_reason(ctx, &what, t.unresolved.as_ref(), input_schema.is_some())?;
    if unresolved.is_some() && (t.description.is_some() || output_schema.is_some()) {
        return Err(ctx.err(
            &what,
            "`unresolved` cannot be combined with evidence fields",
        ));
    }
    Ok(ToolLock {
        id: t.id.clone(),
        description: t.description.clone(),
        input_schema,
        output_schema,
        unresolved,
    })
}

fn mcp(ctx: &Ctx<'_>, m: &McpInput) -> Result<McpLock> {
    let what = format!("mcp `{}`", m.id);
    if m.transport.trim().is_empty() || m.server.trim().is_empty() {
        return Err(ctx.err(&what, "`transport` and `server` must not be empty"));
    }
    reject_server_credentials(ctx, &what, &m.server)?;
    let catalog = match (&m.catalog, &m.catalog_path) {
        (Some(_), Some(_)) => {
            return Err(ctx.err(&what, "give `catalog` or `catalog_path`, not both"));
        }
        (Some(c), None) => Some(catalog(ctx, &what, c)?),
        (None, Some(p)) => {
            let (rel, bytes) = ctx.read(&what, p)?;
            let de = &mut serde_json::Deserializer::from_slice(&bytes);
            let c: McpCatalogInput = serde_path_to_error::deserialize(de)
                .map_err(|e| ctx.err(&what, format!("{rel}: {} (at `{}`)", e.inner(), e.path())))?;
            Some(catalog(ctx, &what, &c)?)
        }
        (None, None) => None,
    };
    Ok(McpLock {
        id: m.id.clone(),
        connection: McpConnectionLock {
            transport: m.transport.clone(),
            server: m.server.clone(),
        },
        catalog,
    })
}

fn catalog(ctx: &Ctx<'_>, what: &str, c: &McpCatalogInput) -> Result<McpCatalogLock> {
    let mut seen = BTreeSet::new();
    let mut tools = Vec::with_capacity(c.tools.len());
    for t in &c.tools {
        let twhat = format!("{what} catalog tool `{}`", t.name);
        check_id(ctx, &twhat, &t.name)?;
        if !seen.insert(t.name.as_str()) {
            return Err(ctx.err(what, format!("duplicate catalog tool `{}`", t.name)));
        }
        tools.push(McpToolLock {
            id: t.name.clone(),
            title: t.title.clone(),
            description: t.description.clone(),
            input_schema: check_schema(ctx, &twhat, &t.input_schema)?,
            output_schema: t
                .output_schema
                .as_ref()
                .map(|s| check_schema(ctx, &twhat, s))
                .transpose()?,
            annotations: t.annotations.clone().map(schema::normalize_map),
        });
    }
    Ok(McpCatalogLock {
        tools: sorted(tools, |t| t.id.clone()),
    })
}

fn declared(ctx: &Ctx<'_>, kind: &str, d: &DeclaredInput) -> Result<DeclaredLock> {
    let what = format!("{kind} `{}`", d.id);
    if let Some(cfg) = &d.config {
        reject_credentials(ctx, &what, cfg)?;
    }
    let (path, sha256) = content(
        ctx,
        &what,
        d.path.as_ref(),
        d.text.as_ref(),
        d.sha256.as_ref(),
    )?;
    let has_evidence =
        d.version.is_some() || d.source.is_some() || d.config.is_some() || sha256.is_some();
    let unresolved = unresolved_reason(ctx, &what, d.unresolved.as_ref(), has_evidence)?;
    Ok(DeclaredLock {
        id: d.id.clone(),
        version: d.version.clone(),
        source: d.source.clone(),
        config: d.config.clone().map(schema::normalize_map),
        path,
        sha256,
        unresolved,
    })
}
