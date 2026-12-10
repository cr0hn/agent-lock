# Pydantic AI example: pin an agent with agent-lock

A small Pydantic AI agent ("soporte") whose observable configuration (model, prompt,
skill, tool schema, MCP connections, guardrail, permission) is pinned in `agent.lock.json`.

- `config.py`: the single config object.
- `agent.py`: builds the `Agent` from it (no API key or network needed).
- `export_manifest.py`: prints the manifest JSON, reading the config and the built agent's toolset.
- `change.patch`: makes `prioridad` required and bumps the guardrail to `v3`.

Requires `uv` and a built `agent-lock` (`cargo build` at the repo root).

```sh
cd examples/python-pydantic-ai
uv sync --frozen

# Export the manifest
uv run --frozen python export_manifest.py

# Generate the lock, then verify (exit 0 match, 1 changed, 2 error)
AL=../../target/debug/agent-lock
uv run --frozen python export_manifest.py | $AL generate -m - --root . -l agent.lock.json
uv run --frozen python export_manifest.py | $AL verify -m - --root . -l agent.lock.json

# Full loop on a temp copy: generate, verify, patch, verify fails, diff, regenerate, verify
./demo.sh            # set AGENT_LOCK to use another binary

# Tests and checks
uv run --frozen pytest
uv run --frozen mypy
uv run --frozen ruff check .
```

The integration test in `tests/` runs the real exporter with a fake `OPENAI_API_KEY`, checks
it does not leak, and verifies the output against the committed lock if the binary exists.
