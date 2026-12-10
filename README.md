# agent-lock

`ai.lock` for your AI code: a lockfile of everything AI and agents in a Python or
TypeScript project, checked in the build like `uv.lock` or `package-lock.json`.

## Why this exists

Every ecosystem has a lockfile. `uv.lock`, `poetry.lock`, `package-lock.json` or
`Cargo.lock` record the exact version of each dependency, and the build fails when the
project no longer matches it. Nothing changes without someone regenerating the lock on
purpose.

The AI side of a project has no lockfile, and it is the part that changes most silently. Its
behaviour depends on more than package versions: which models it calls and whether they are
fixed snapshots or aliases the provider can repoint, which guardrails are on and at which
version, the temperature and token limits, which tools the agent can call and with which
parameters, which MCP servers it launches, and the prompts and instruction files it reads.
Any of these can change in a commit that looks unrelated, and nothing stops the build.

`ai.lock` is that missing lockfile. It versions the AI and agent configuration of the
project the same way a package lockfile versions its dependencies, whatever the language:

- `agent-lock generate` writes it; you commit it.
- `agent-lock verify` runs in every build. If the code or the dependencies no longer match
  `ai.lock`, it fails and prints what changed.
- To accept a change, run `agent-lock generate` again and commit the new `ai.lock` with it.
  The change is then explicit and versioned in git, like a dependency upgrade.

It does not replace `uv.lock` or `package-lock.json`: it sits next to them. Your package
manager still installs and pins the packages; `ai.lock` reads their resolved versions and adds
everything a package lockfile cannot see (models, guardrails, settings, tools, MCP servers,
prompts). Together they describe the whole AI side of the project at a given commit.

## What it records

`agent-lock` reads your repository (it never runs it) and records:

- **Frameworks and provider SDKs** with the exact versions your lockfiles resolve
  (Pydantic AI, LangChain, CrewAI, OpenAI Agents, Vercel AI SDK, Mastra... and the OpenAI,
  Anthropic, Bedrock, Google, Mistral... SDKs).
- **Models** per provider, and whether each one is **pinned** (a dated snapshot), an
  **alias** the provider can repoint (`gpt-4o`, `claude-3-5-haiku-latest`), or **chosen at
  runtime** (`model=os.environ["MODEL"]`).
- **Guardrails** (Bedrock Guardrails id and version, OpenAI moderation, Agents SDK guardrails,
  Guardrails AI, NeMo Guardrails...).
- **Settings**: temperature, max tokens, reasoning effort, endpoints and regions, API
  versions, beta headers; and the **names** of provider environment variables.
- **Tools** with their parameters (required or optional), **MCP servers** with the package
  version they launch, **inline prompts**, **prompt files**, **skills**, `AGENTS.md`,
  `CLAUDE.md`, Cursor and Copilot rules (hashes only).

Then `agent-lock verify` fails the build when the code no longer matches `ai.lock`, and shows
what changed:

```text
- model anthropic claude-3-5-haiku-latest  status=alias files=src/agents.py
+ model anthropic claude-3-5-haiku-20241022  status=pinned files=src/agents.py
~ component pypi anthropic-sdk-python
    resolved: -anthropic==0.42.0 +anthropic==0.43.0
~ guardrail bedrock-guardrails gr-support
    version: "2" -> "3"
~ tool src/agents.py crear_ticket
    `prioridad` changed from optional to required
```

One binary for macOS, Linux and Windows. No network, no account, no LLM.

## What an ai.lock looks like

A short excerpt (TOML, sorted and deterministic; prompt and file contents are stored as hashes):

```toml
version = 1
rules = "2833a598..."

[[component]]
id = "anthropic-sdk-python"
kind = "provider-sdk"
ecosystem = "pypi"
provider = "anthropic"
resolved = ["anthropic==0.42.0"]
declared = ["anthropic>=0.40"]
manifests = ["pyproject.toml", "uv.lock"]
used-in = ["src/agents.py"]

[[model]]
provider = "anthropic"
id = "claude-sonnet-4-5-20250929"
status = "pinned"
files = ["src/agents.py"]

[[guardrail]]
id = "bedrock-guardrails"
identifier = "gr-support"
version = "2"
files = ["src/agents.py"]

[[setting]]
kind = "parameter"
name = "temperature"
value = "0"
files = ["src/agents.py"]

[[tool]]
file = "src/agents.py"
name = "crear_ticket"
params = ["titulo", "descripcion", "prioridad?"]
sha256 = "5aab706d..."

[[mcp]]
file = ".mcp.json"
name = "github"
package = "@modelcontextprotocol/server-github"
version = "2025.4.8"
```

## A day with ai.lock

1. The project adopts it: `agent-lock generate`, commit `ai.lock`, and add
   `agent-lock verify --require resolved-versions` to the build.
2. Someone upgrades the Anthropic SDK and changes `claude-3-5-haiku-latest` to a dated
   snapshot, without touching `ai.lock`.
3. The build fails: `verify` exits 1 and prints both changes (the `-`/`+` lines above).
4. They run `agent-lock generate` and commit the new `ai.lock` together with the code. The
   build passes, and git history now shows when the model and the SDK changed and in which
   commit, the same way it shows a dependency upgrade.
5. Months later, `agent-lock diff old.lock ai.lock` between any two versions of the file
   tells what changed on the AI side between two releases.

## If you are an LLM, start here

Read [`llms.txt`](llms.txt): commands, exit codes, the lock format and how to add rules, in one page.

## Install

```sh
cargo install --locked --git https://github.com/cr0hn/agent-lock agent-lock
# or from a checkout
cargo install --locked --path .
```

Windows: `cargo install` works the same. To build a Windows executable from macOS or Linux:
`cargo xwin build --release --target x86_64-pc-windows-msvc` (needs
[`cargo-xwin`](https://github.com/rust-cross/cargo-xwin)); the result is
`target/x86_64-pc-windows-msvc/release/agent-lock.exe`.

## Use

```sh
agent-lock generate                 # scan the project, write ai.lock, commit it
agent-lock verify                   # in the build: 0 = matches, 1 = changed, 2 = error
agent-lock diff                     # ai.lock vs the project
agent-lock diff old.lock new.lock   # two versions of the lock
agent-lock audit                    # what is pinned, what is an alias, what is not captured
agent-lock export -o bom.json       # CycloneDX 1.6 BOM
agent-lock rules                    # what this build detects
```

Common options: `--root DIR` (project to scan, default `.`), `-l FILE` (lockfile, default
`ai.lock` in the root), `--format text|json` (`verify`, `diff`, `audit`), `--include-tests` /
`--exclude-tests` (`generate` only: also scan test code, skipped by default; recorded in `ai.lock` as
`include-tests = true`, kept by later `generate` runs, read by `verify` and `diff`).

Policies for the build, with `--require` on `verify` and `audit` (exit 2 when they fail):

| Policy | Fails when |
|---|---|
| `pinned-models` | a model is an alias or chosen at runtime |
| `pinned-mcp` | an MCP server is launched from a package without a fixed version |
| `resolved-versions` | a framework or SDK has no exact version in any lockfile |
| `guardrails` | no guardrail is detected |

## The workflow

1. `agent-lock generate` and commit `ai.lock`.
2. Add `agent-lock verify` to your build, CI or pre-commit hook, like `uv lock --check` or
   `npm ci`. Recommended: `agent-lock verify --require resolved-versions`, so every framework
   and SDK must have an exact version in a lockfile.
3. When the AI side changes on purpose (a model, a prompt, a tool, a dependency), `verify`
   fails and prints the change. Run `agent-lock generate` and commit the new `ai.lock` with
   the change. `agent-lock diff old.lock new.lock` explains the difference between any two
   versions of the lock.
4. Pin the `agent-lock` version in the build and upgrade it on purpose: a release with new
   detection rules makes `verify` report "Detection rules changed" until you regenerate.

Versions come from the project's own lockfiles. Without one, `ai.lock` records only the
declared range, and an upgrade inside that range is not seen: use `--require
resolved-versions` to fail in that case.

## What it proves, and what it does not

`agent-lock` records what the code and lockfiles show.

- A model id does not prove which weights the provider serves. An alias can change without
  any change in your code: that is why `audit` and `--require pinned-models` exist.
- A guardrail found in code does not prove it runs on every path, or what the remote
  guardrail policy contains. Its id and version are what can be pinned.
- An MCP server's package version is pinned; the tools a remote MCP URL serves are not.
- Values chosen at runtime (environment variables, config files, user input) are recorded as
  `dynamic`, not resolved.
- Detection is by rules (regular expressions over the source, with comments removed). It can
  miss unusual code and does not follow values across files. `agent-lock rules` shows the
  coverage; `docs/rules.md` explains how to add rules.

## Privacy and secrets

- Files named `.env` or `.env.<name>` are never opened; only example env files
  (`.env.example`...) are read, and only variable names are kept.
- Prompt and instruction text is hashed, never stored.
- URLs lose credentials and query strings; MCP headers are ignored; credential-like command
  arguments are replaced by `<redacted>`.
- The lock contains no absolute paths, timestamps or machine data.

## Formats and rules

- [`docs/format.md`](docs/format.md): every field of `ai.lock`, determinism, what is scanned.
- [`docs/rules.md`](docs/rules.md): rule files and how to add one.

## Related work

surface.lock (Python, regex) locks models, prompts, tools and MCP; it does not cover SDK and
framework versions, model parameters, endpoints or guardrails. Cisco AI BOM, Snyk AI-BOM and
Trusera ai-bom produce inventories or risk reports rather than a lockfile checked in the
build. mcp-pin and skill lockfiles pin one piece each. `agent-lock` combines them in one
deterministic file with a build check, in a single Rust binary.

## Development

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Layout: `rules` (rule loading and self-check), `lexer` (comments and literals), `packages`
(manifests and lockfiles), `scan` (walks and applies rules), `lock` (format, atomic write),
`diff`, `audit`, `cyclonedx`, `main` (CLI).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. Unless you explicitly state otherwise, any
contribution intentionally submitted for inclusion in this project shall be dual licensed as
above, without any additional terms or conditions.
