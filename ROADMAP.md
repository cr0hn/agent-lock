# Roadmap

Where `ai-lockfile` is going. Items move to the README when they ship.

## In progress

- **Known AI configuration files.** Read models, parameters, endpoints and MCP servers from
  well-known config formats (LiteLLM proxy, CrewAI `agents.yaml`, promptfoo, Continue, Aider,
  AutoGen `OAI_CONFIG_LIST`, Claude Code settings and similar), not only from source code.
  Secret values are never stored.
- **Install without Rust.** Publish the binary as a Python package (`uvx ai-lockfile`,
  `pipx install ai-lockfile`) and as an npm package (`npx ai-lockfile`), one prebuilt binary per
  platform, the way Ruff, uv, esbuild and Biome are distributed.

## Next

- **Enforce the lock at runtime.** Today `ai.lock` is checked in the build; nothing reads it
  while the application runs. A small runtime library for Python and TypeScript would let the
  application check, when it starts or before a model call, that the model, guardrail or MCP
  server it is about to use is the one recorded in `ai.lock`, and fail or warn otherwise. This
  moves the project from detecting a change to guaranteeing it, the way a package installer
  only installs what the lockfile says.
- **Accept one change at a time.** `generate --only model` (or a section or item) to update
  part of the lock, like `uv lock --upgrade-package`.
- **Pre-commit hook and CI integration.** A `.pre-commit-hooks.yaml` and a ready-made CI step.

## Later

- **Monorepos.** One view of several `ai.lock` files in a workspace.
- **More languages.** Go and Java agent frameworks and SDKs.
