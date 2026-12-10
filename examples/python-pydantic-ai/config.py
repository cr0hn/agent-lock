"""Single source of truth for the "soporte" agent configuration.

Both agent.py (to build the agent) and export_manifest.py (to describe it) read
this object. Paths are relative to the example directory.
"""

from dataclasses import dataclass, field


@dataclass(frozen=True)
class ModelConfig:
    provider: str
    model_id: str
    options: dict[str, float | int | str | bool]

    @property
    def name(self) -> str:
        return f"{self.provider}:{self.model_id}"


@dataclass(frozen=True)
class DeclaredConfig:
    id: str
    version: str | None = None
    source: str | None = None
    config: dict[str, bool | int | str] | None = None


@dataclass(frozen=True)
class McpConfig:
    id: str
    transport: str
    server: str
    catalog_path: str | None = None


@dataclass(frozen=True)
class AgentConfig:
    id: str
    model: ModelConfig
    prompt_path: str
    skill_dir: str
    guardrails: tuple[DeclaredConfig, ...] = field(default_factory=tuple)
    permissions: tuple[DeclaredConfig, ...] = field(default_factory=tuple)
    mcp: tuple[McpConfig, ...] = field(default_factory=tuple)


CONFIG = AgentConfig(
    id="soporte",
    model=ModelConfig("openai", "gpt-4o-2024-08-06", {"temperature": 0}),
    prompt_path="prompts/system.md",
    skill_dir="skills/triage",
    guardrails=(
        DeclaredConfig("aprobacion_escrituras", version="v2", config={"requires_human": True}),
    ),
    permissions=(DeclaredConfig("tickets.write", source="policy:support-writes"),),
    mcp=(
        McpConfig("tickets", "streamable-http", "https://mcp.example.com/tickets"),
        McpConfig(
            "docs", "stdio", "npx -y @acme/docs-mcp@1.4.2", catalog_path="mcp/docs.catalog.json"
        ),
    ),
)
