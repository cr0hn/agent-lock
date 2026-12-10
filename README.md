# agent-lock

A lockfile and CI check for the observable configuration of AI agents.

Your agents depend on more than packages: the model id and its options, system prompts,
skills, tool schemas, MCP servers and their catalogs, declared permissions and guardrails.
A change in any of them changes what the agent can do, and a normal pull request only
shows edited lines. `agent-lock` records that configuration in `agent.lock.json`, fails CI
when the code drifts from it, and shows each change from the point of view of the agent:

```text
Agent: soporte
  Tool: crear_ticket
    input: `prioridad` changed from optional to required
  Guardrail: aprobacion_escrituras
    version: "v2" -> "v3"
Notes:
  Agent soporte, MCP tickets: no catalog snapshot supplied; the remote catalog was not verified in this run
```

One Rust binary, any agent framework, any model provider. Python, TypeScript and
JavaScript projects use the same JSON contract.

> Working name. Other projects already use similar names; it may change before 1.0.

## If you are an LLM, start here

Read [`llms.txt`](llms.txt): what the tool does, the manifest contract, the commands and
their exit codes, in one page.

## What the check proves, and what it does not

`agent-lock` pins and compares **the evidence your exporter supplies**. Nothing more.

| The lock records | It does not prove |
|---|---|
| A model provider and identifier | Which weights serve that identifier. A mutable alias (`gpt-4o`, `latest`) can move; mark it `"mutable": true`. |
| SHA-256 of prompt files, templates and skill files | That the prompt filled at runtime is safe, or anything about user data (never export filled prompts). |
| Tool names, descriptions and JSON Schemas | How the tool behaves. |
| An MCP connection, and a catalog snapshot **if you supply one** | How the live server behaves, or that it still serves that catalog. `verify` compares the snapshot; it never connects. |
| Declared permissions and guardrails | The effective authorization in an external system. |
| Components marked unresolved | Anything: dynamic parts (per-user flags, plugins) are verified only up to what was captured. |

`audit` lists every entry as pinned by **content**, recorded by **reference**, or
**unresolved**. It is a coverage report, not a vulnerability scan or a signature check.

## Install

From source (Rust 1.88 or newer):

```sh
cargo install --locked --git https://github.com/OWNER/agent-lock agent-lock
# or, from a checkout:
cargo install --locked --path .
```

## Quick start

1. **Export.** Write a small script in your project that builds the agent configuration the
   same way your application does and prints a manifest ([format](docs/format.md)). It must
   not call the model, run tools, open network connections or read secrets. See the
   [Python](examples/python-pydantic-ai) and [TypeScript](examples/typescript-ai-sdk) examples.
2. **Generate** the lock and commit it:
   ```sh
   python export_manifest.py | agent-lock generate -m -
   git add agent.lock.json
   ```
3. **Verify** in CI as a required check:
   ```sh
   python export_manifest.py | agent-lock verify -m -
   ```
4. **Change something on purpose**, look at the diff, regenerate, and commit the new lock
   with the change. Reviewers read the lock diff in the pull request.
   ```sh
   python export_manifest.py | agent-lock diff -m -
   python export_manifest.py | agent-lock generate -m -
   ```

## Commands

| Command | What it does | Exit codes |
|---|---|---|
| `agent-lock generate -m FILE...` | Validates the manifests, then writes the lock atomically (temp file + rename, keeping the file's permissions). Leaves the file untouched if nothing changed. | 0 ok, 2 error |
| `agent-lock verify -m FILE...` | Compares the manifests with the lock. **Never writes.** Prints the diff on mismatch. | 0 match, 1 differences, 2 invalid input/lock or missing required evidence |
| `agent-lock diff -m FILE...` | Lock vs current manifests. | 0, 2 on error |
| `agent-lock diff OLD NEW` | Two lockfiles (base branch vs pull request). Reads only the two files: no SDK, no manifests. | 0, 2 on error |
| `agent-lock audit` | Coverage of the lock: content / reference / unresolved, per agent and item. | 0, 2 on error or missing required evidence |
| `agent-lock schema manifest\|lock` | Prints the JSON Schema of a format. | 0 |

Common options:

- `-m, --manifest FILE` repeatable; `-` reads standard input. Agent ids must be unique across all of them.
- `-l, --lock FILE` default `agent.lock.json`.
- `--root DIR` base for relative paths in manifests (default: current directory).
- `--format text|json` for `verify`, `diff` and `audit`.
- `--require-complete COMPONENTS` for `verify` and `audit` (comma separated: `model`,
  `prompts`, `skills`, `tools`, `mcp`, `guardrails`, `permissions`, `all`). Fails with exit 2
  when a selected component has unresolved parts, the model is a mutable alias, a skill has
  no fingerprint, or an MCP connection has no catalog snapshot.

## In CI: two steps, two questions

1. **`verify`: does the code match the committed lock?** If a pull request changes the agent
   and regenerates the lock, `verify` passes. If someone changes a prompt, a tool or a shared
   file and forgets the lock, it fails with exit 1.
2. **`diff base.lock head.lock`: what does this pull request change?** This is the evidence a
   reviewer approves, per agent, component and field.

A ready-to-copy GitHub Actions workflow with both steps:
[`docs/ci/agent-lock.yml`](docs/ci/agent-lock.yml).

## MCP

The lock separates the **connection** (transport and server reference, always recorded) from
the **catalog snapshot** (tools, descriptions, schemas and annotations), which you supply as
the JSON of an MCP `tools/list` result, inline or in a file. `verify` compares the snapshot you
supply; it does not connect to the server. A connection without a snapshot is shown as a note
in `verify` and `diff`, and as "connection only" in `audit`; `--require-complete mcp` turns it
into a failure. A command to fetch the live catalog explicitly can be added later without
changing the lock format.

## Secrets

The manifest has explicit fields only and rejects unknown ones, so headers, environment maps
and SDK objects cannot be serialized by accident. Keys that look like credentials inside
`options` and `config` are rejected, and so are credentials in MCP server references
(URL userinfo, `?api_key=`, `--token`). These checks look at key names, not values: they stop
accidents, they are not a secret scanner. Prompt `text`
is hashed and never stored. The CLI never reads environment variables. Tests cover all of this.

## Examples

Both examples build the same `soporte` agent with a `crear_ticket` tool, export the manifest
from the same configuration the agent is built from, and run offline without credentials.
Each has a `demo.sh` that generates the lock, verifies it (exit 0), applies a change
(`prioridad` becomes required, the guardrail goes from v2 to v3), verifies again (exit 1, with
the diff), regenerates and verifies (exit 0).

- [`examples/python-pydantic-ai`](examples/python-pydantic-ai): Pydantic AI; tool schemas read from the agent's toolset.
- [`examples/typescript-ai-sdk`](examples/typescript-ai-sdk): Vercel AI SDK; tool schemas through the SDK's `asSchema`. Its README shows the same exporter in plain JavaScript.

From a clean checkout:

```sh
cargo build
(cd examples/python-pydantic-ai && uv sync --frozen && uv run --frozen pytest -q && ./demo.sh)
(cd examples/typescript-ai-sdk && npm ci && npm test && ./demo.sh)
```

## Determinism

The same semantic input produces the same bytes: sorted keys, no timestamps, no absolute
paths, no machine data. Collections whose order is meaningless are sorted; prompt and
guardrail order is preserved. Line endings are part of a file's hash: keep prompt and skill
files with LF endings (`* text=auto eol=lf` in `.gitattributes`) if you develop on Windows.
Details in [`docs/format.md`](docs/format.md).

## Related work

Microsoft APM pins dependencies and artifacts for coding assistants. `mcp-pin`, ToolPin and
others pin or verify MCP catalogs, some at call time. AgentSpec has a lockfile for a resolved
agent plan. AgentCapDiff compares agent capabilities in pull requests. `agent-lock` is narrower:
a local CLI that takes the configuration your own application builds, stores it in one format
for Python and JS/TS, and applies the same CI check regardless of model provider.

## Development

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Code layout: `manifest` (input contract), `lock` (normalization, canonical bytes, atomic
write), `hash` (SHA-256, skill fingerprint), `schema` (JSON Schema canonical form and diff),
`diff` (semantic comparison), `audit` (coverage), `render` (terminal output), `main` (CLI).
If you change a format type, regenerate the published schemas:
`cargo run -q -- schema manifest > schemas/manifest.v1.schema.json` (same for `lock`).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. Unless you explicitly state otherwise, any
contribution intentionally submitted for inclusion in this project shall be dual licensed as
above, without any additional terms or conditions.
