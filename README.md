# agent-lock

`ai.lock` for your AI code: a lockfile of everything AI and agents in a Python or
TypeScript project, checked in the build like `uv.lock` or `package-lock.json`.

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

## If you are an LLM, start here

Read [`llms.txt`](llms.txt): commands, exit codes, the lock format and how to add rules, in one page.

## Install

```sh
cargo install --locked --git https://github.com/OWNER/agent-lock agent-lock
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
agent-lock diff old.lock new.lock   # two lockfiles, e.g. base branch vs pull request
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
2. Add `agent-lock verify` to your build or pre-commit hook.
3. When you change the AI side on purpose (a model, a prompt, a tool, a dependency),
   `verify` fails and prints the change. Review it, run `agent-lock generate`, commit the new
   `ai.lock` with the change. Reviewers see the `ai.lock` diff in the pull request, and
   `agent-lock diff base.lock head.lock` explains it item by item.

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
