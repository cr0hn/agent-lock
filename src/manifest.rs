//! Input contract: the manifest an exporter writes for `agent-lock` to read.
//!
//! The manifest is plain JSON so any language can produce it. Every field is
//! explicit and unknown fields are rejected, so a whole SDK object, an
//! environment dump or a header map cannot slip in by accident.

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{Error, Result};

/// Manifest format version understood by this build.
pub const MANIFEST_VERSION: u32 = 1;

/// A component of an agent's configuration.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Component {
    /// Model provider, identifier and inference options.
    Model,
    /// System prompts and prompt templates.
    Prompts,
    /// Skills: directories or files of instructions and resources.
    Skills,
    /// Local tools (functions the application exposes to the model).
    Tools,
    /// MCP server connections and their observed catalogs.
    Mcp,
    /// Declared guardrails.
    Guardrails,
    /// Declared permissions.
    Permissions,
}

impl Component {
    /// Every component, in the order used for output.
    pub const ALL: [Self; 7] = [
        Self::Model,
        Self::Prompts,
        Self::Skills,
        Self::Tools,
        Self::Mcp,
        Self::Guardrails,
        Self::Permissions,
    ];

    /// Lowercase name, as used in JSON keys and on the command line.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Prompts => "prompts",
            Self::Skills => "skills",
            Self::Tools => "tools",
            Self::Mcp => "mcp",
            Self::Guardrails => "guardrails",
            Self::Permissions => "permissions",
        }
    }

    /// Singular label for human output.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Model => "Model",
            Self::Prompts => "Prompt",
            Self::Skills => "Skill",
            Self::Tools => "Tool",
            Self::Mcp => "MCP",
            Self::Guardrails => "Guardrail",
            Self::Permissions => "Permission",
        }
    }

    /// Whether the order of items in this collection is part of the configuration.
    #[must_use]
    pub fn is_ordered(self) -> bool {
        matches!(self, Self::Prompts | Self::Guardrails)
    }
}

impl fmt::Display for Component {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Top-level manifest document.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Must be `1`.
    pub manifest_version: u32,
    /// Agents built by the application.
    pub agents: Vec<AgentInput>,
}

/// One agent. A component that is absent is treated as "not captured",
/// which is different from an empty list.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentInput {
    /// Stable identifier, unique across all manifests passed in one run.
    pub id: String,
    /// Model the agent is built with.
    pub model: Option<ModelInput>,
    /// Prompts, in the order the agent uses them.
    pub prompts: Option<Vec<PromptInput>>,
    /// Skills available to the agent.
    pub skills: Option<Vec<SkillInput>>,
    /// Local tools.
    pub tools: Option<Vec<ToolInput>>,
    /// MCP connections.
    pub mcp: Option<Vec<McpInput>>,
    /// Declared guardrails, in the order they run.
    pub guardrails: Option<Vec<DeclaredInput>>,
    /// Declared permissions.
    pub permissions: Option<Vec<DeclaredInput>>,
    /// Components known to depend on runtime data, with the reason.
    #[serde(default)]
    pub unresolved: BTreeMap<Component, String>,
}

/// Model reference.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelInput {
    /// Provider name, e.g. `openai`, `anthropic`, `ollama`.
    pub provider: String,
    /// Model identifier as sent to the provider.
    pub id: String,
    /// `true` when the identifier is an alias that can point to different models over time.
    #[serde(default)]
    pub mutable: bool,
    /// Explicit inference options that are part of the configuration (temperature, max tokens...).
    #[serde(default)]
    pub options: Map<String, Value>,
}

/// Prompt or prompt template. Give exactly one of `path`, `text`, `sha256` or `unresolved`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PromptInput {
    /// Stable identifier.
    pub id: String,
    /// File relative to the root; `agent-lock` hashes its bytes.
    pub path: Option<String>,
    /// Exact text; `agent-lock` hashes it and does not store it.
    pub text: Option<String>,
    /// Precomputed SHA-256 (64 hex characters) of the exact content.
    pub sha256: Option<String>,
    /// `true` when the content is a template filled at runtime (hash the template, never the filled text).
    #[serde(default)]
    pub template: bool,
    /// Reason the prompt cannot be captured.
    pub unresolved: Option<String>,
}

/// Skill. Give at least one of `path`, `sha256`, `source`, or give `unresolved`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillInput {
    /// Stable identifier.
    pub id: String,
    /// File or directory relative to the root; `agent-lock` fingerprints it.
    pub path: Option<String>,
    /// Origin reference, e.g. `github:org/repo@<commit>/skills/x`.
    pub source: Option<String>,
    /// Precomputed fingerprint when the files are not available locally.
    pub sha256: Option<String>,
    /// Reason the skill cannot be captured.
    pub unresolved: Option<String>,
}

/// Local tool. `input_schema` is required unless `unresolved` is given.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolInput {
    /// Name the model sees.
    pub id: String,
    /// Description the model sees.
    pub description: Option<String>,
    /// JSON Schema of the arguments.
    pub input_schema: Option<Value>,
    /// JSON Schema of the result, when the framework exposes one.
    pub output_schema: Option<Value>,
    /// Reason the tool cannot be captured.
    pub unresolved: Option<String>,
}

/// MCP connection. Never put headers, tokens or environment variables here.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct McpInput {
    /// Stable identifier of the connection.
    pub id: String,
    /// Transport, e.g. `stdio`, `streamable-http`, `sse`.
    pub transport: String,
    /// Server reference: URL, package with version, image digest or command.
    pub server: String,
    /// Catalog snapshot inline, in the shape of an MCP `tools/list` result.
    pub catalog: Option<McpCatalogInput>,
    /// Catalog snapshot in a file relative to the root, same shape as `catalog`.
    pub catalog_path: Option<String>,
}

/// Snapshot of an MCP `tools/list` result. Extra fields (`nextCursor`, `_meta`) are ignored.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct McpCatalogInput {
    /// Tools observed in the server catalog.
    pub tools: Vec<McpToolInput>,
}

/// One tool of an MCP catalog, using MCP field names.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct McpToolInput {
    /// Tool name.
    pub name: String,
    /// Display title.
    pub title: Option<String>,
    /// Description.
    pub description: Option<String>,
    /// JSON Schema of the arguments.
    #[serde(rename = "inputSchema", alias = "input_schema")]
    pub input_schema: Value,
    /// JSON Schema of the structured result.
    #[serde(rename = "outputSchema", alias = "output_schema")]
    pub output_schema: Option<Value>,
    /// Tool annotations (`readOnlyHint`, `destructiveHint`...).
    pub annotations: Option<Map<String, Value>>,
}

/// Declared guardrail or permission. Give at least one evidence field or `unresolved`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeclaredInput {
    /// Stable identifier.
    pub id: String,
    /// Declared version.
    pub version: Option<String>,
    /// Reference to where it is defined (policy id, package, URL).
    pub source: Option<String>,
    /// Public configuration. Keys that look like credentials are rejected.
    pub config: Option<Map<String, Value>>,
    /// File relative to the root with its definition; hashed.
    pub path: Option<String>,
    /// Definition text; hashed and not stored.
    pub text: Option<String>,
    /// Precomputed SHA-256 of the definition.
    pub sha256: Option<String>,
    /// Reason it cannot be captured.
    pub unresolved: Option<String>,
}

impl Manifest {
    /// Parses a manifest, reporting the JSON path of the first error.
    pub fn from_slice(bytes: &[u8], origin: &str) -> Result<Self> {
        let de = &mut serde_json::Deserializer::from_slice(bytes);
        let manifest: Self = serde_path_to_error::deserialize(de).map_err(|e| Error::Parse {
            origin: origin.to_owned(),
            message: format!("{} (at `{}`)", e.inner(), e.path()),
        })?;
        if manifest.manifest_version != MANIFEST_VERSION {
            return Err(Error::invalid(
                origin,
                format!(
                    "unsupported manifest_version {} (this build reads {MANIFEST_VERSION})",
                    manifest.manifest_version
                ),
            ));
        }
        Ok(manifest)
    }
}
