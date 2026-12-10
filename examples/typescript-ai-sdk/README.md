# agent-lock example: TypeScript, Vercel AI SDK

A support agent ("soporte") built with the Vercel AI SDK (`ai` 7.1.4, `@ai-sdk/openai`, `zod`),
pinned with `agent-lock`. No API key and no network are needed: building the agent only
constructs objects, and the OpenAI provider reads its key lazily on the first request.

Layout:

- `src/config.ts`: one config object (model, prompt, skill, guardrail, permission, MCP connections).
- `src/agent.ts`: builds a `ToolLoopAgent` from that config, with the `crear_ticket` tool.
- `src/export-manifest.ts`: prints the agent-lock manifest (v1) as JSON on stdout. Tool names,
  descriptions and JSON schemas come from the agent's own tools via `asSchema(tool.inputSchema).jsonSchema`.
- `agent.lock.json`: the committed lock, generated from this example.
- `change.patch`: makes `prioridad` required and bumps the guardrail to `v3`.

## Run it

Build the CLI once (`cargo build` at the repo root), then:

```sh
npm ci
npm run export                       # manifest JSON on stdout
npm run typecheck
npm test
npm run demo                         # generate, verify, patch, verify (exit 1), diff, regenerate
```

Manual flow, from this directory:

```sh
AL=../../target/debug/agent-lock
npm run -s export | $AL generate -m - --root . -l agent.lock.json
npm run -s export | $AL verify   -m - --root . -l agent.lock.json   # exit 0
patch -p1 < change.patch
npm run -s export | $AL verify   -m - --root . -l agent.lock.json   # exit 1
npm run -s export | $AL diff     -m - --root . -l agent.lock.json
```

Set `AGENT_LOCK` to use another binary. The MCP connection `tickets` has no catalog snapshot, so
`agent-lock` notes that its remote catalog is not verified; `docs` is pinned by `mcp/docs.catalog.json`.

## Plain JavaScript

The contract is just JSON on stdout, so no SDK is required. The same idea in `export-manifest.mjs`:

```js
import { config } from "./config.mjs"; // the object your agent is built from

const manifest = {
  manifest_version: 1,
  agents: [{
    id: config.id,
    model: config.model,
    prompts: [config.prompt],
    tools: config.tools, // { id, description, input_schema } taken from your tool definitions
    guardrails: [config.guardrail],
  }],
};
process.stdout.write(JSON.stringify(manifest, null, 2) + "\n");
```

Components left out (here `skills`, `mcp`, `permissions`) are recorded as unresolved, not as empty; give `[]` when there are none.

Then `node export-manifest.mjs | agent-lock generate -m - --root . -l agent.lock.json`.
