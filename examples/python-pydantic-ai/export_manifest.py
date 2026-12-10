"""Prints the agent-lock manifest (v1) for the agent built in agent.py.

Reads the shared config and the built agent's toolset only: no model call, no
tool execution, no network, no environment variables.
"""

import json

from pydantic_ai.toolsets import FunctionToolset

from agent import build_agent
from config import CONFIG, AgentConfig, DeclaredConfig


def _declared(items: tuple[DeclaredConfig, ...]) -> list[dict[str, object]]:
    out: list[dict[str, object]] = []
    for d in items:
        entry: dict[str, object] = {"id": d.id}
        if d.version is not None:
            entry["version"] = d.version
        if d.source is not None:
            entry["source"] = d.source
        if d.config is not None:
            entry["config"] = d.config
        out.append(entry)
    return out


def build_manifest(config: AgentConfig = CONFIG) -> dict[str, object]:
    agent = build_agent(config)
    tools: list[dict[str, object]] = []
    for toolset in agent.toolsets:
        if isinstance(toolset, FunctionToolset):
            for tool in toolset.tools.values():
                td = tool.tool_def
                tools.append(
                    {
                        "id": td.name,
                        "description": td.description,
                        "input_schema": td.parameters_json_schema,
                    }
                )
    mcp: list[dict[str, object]] = []
    for m in config.mcp:
        item: dict[str, object] = {"id": m.id, "transport": m.transport, "server": m.server}
        if m.catalog_path is not None:
            item["catalog_path"] = m.catalog_path
        mcp.append(item)
    agent_entry: dict[str, object] = {
        "id": config.id,
        "model": {
            "provider": config.model.provider,
            "id": config.model.model_id,
            "options": config.model.options,
        },
        "prompts": [{"id": "system", "path": config.prompt_path}],
        "skills": [{"id": config.skill_dir.rsplit("/", 1)[-1], "path": config.skill_dir}],
        "tools": tools,
        "mcp": mcp,
        "guardrails": _declared(config.guardrails),
        "permissions": _declared(config.permissions),
    }
    return {"manifest_version": 1, "agents": [agent_entry]}


if __name__ == "__main__":
    print(json.dumps(build_manifest(), indent=2))
