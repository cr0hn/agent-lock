# Formats: manifest v1 and lockfile v1

`agent-lock` reads **manifests** (what your exporter prints) and writes a **lockfile**
(`agent.lock.json`, committed to Git). Both are JSON. Machine-readable JSON Schemas:
[`schemas/manifest.v1.schema.json`](../schemas/manifest.v1.schema.json) and
[`schemas/lock.v1.schema.json`](../schemas/lock.v1.schema.json)
(also printed by `agent-lock schema manifest|lock`). This page is the normative description.

## Manifest v1

```json
{
  "manifest_version": 1,
  "agents": [
    {
      "id": "soporte",
      "model": {"provider": "openai", "id": "gpt-4o-2024-08-06", "mutable": false, "options": {"temperature": 0}},
      "prompts": [{"id": "system", "path": "prompts/system.md"}],
      "skills": [{"id": "triage", "path": "skills/triage"}],
      "tools": [{"id": "crear_ticket", "description": "...", "input_schema": {"type": "object"}}],
      "mcp": [{"id": "tickets", "transport": "streamable-http", "server": "https://mcp.example.com/tickets"}],
      "guardrails": [{"id": "aprobacion_escrituras", "version": "v2", "config": {"requires_human": true}}],
      "permissions": [{"id": "tickets.write", "source": "policy:support-writes"}],
      "unresolved": {}
    }
  ]
}
```

General rules:

- Unknown fields are rejected everywhere except inside MCP catalog snapshots,
  free-form `options`/`config` objects and JSON Schemas.
- Ids are non-empty strings without control characters. Agent ids are unique across all
  manifests of one run; item ids are unique inside their component.
- Relative paths (`path`, `catalog_path`) resolve against `--root` (default: the current
  directory). Absolute paths and `..` segments are rejected. Paths are normalized before
  being stored: `\` becomes `/`, and `.` segments, repeated and trailing slashes are dropped
  (`./prompts//a.md` is stored as `prompts/a.md`).
- **Absent is not empty.** A component that is missing from the agent is recorded as
  unresolved with the reason `not provided by the exporter`. `[]` means "captured, and
  there are none". To say why something cannot be captured, put it in
  `unresolved: {"<component>": "<reason>"}` instead of giving the component.
- Items of `prompts`, `skills`, `tools`, `guardrails` and `permissions` may carry
  `"unresolved": "<reason>"` instead of evidence (e.g. a tool registered by a plugin at runtime).
- Keys in `model.options` and in `config` objects (at any depth) that look like credentials
  are rejected: `api_key`, `apikey`, `password`, `passwd`, `secret`, `token`, `access_token`,
  `refresh_token`, `auth_token`, `bearer_token`, `client_secret`, `authorization`, `cookie`,
  `private_key`, `headers`, `env`, and any key ending in `_` plus one of them
  (compared lowercase, `-` read as `_`), including inside arrays. In an MCP `server`
  reference, `user:pass@` in a URL, credential-like query parameters (`?api_key=`) and
  command-line flags (`--token x`, `--api-key=x`) are rejected with the same key list.
  This is a guard against accidents, not a secret scanner: values are not inspected.

Components:

| Component | Fields | Evidence kept in the lock |
|---|---|---|
| `model` | `provider`, `id`, `mutable` (alias that can move, default `false`), `options` (explicit inference options) | The reference as given |
| `prompts` | `id` + exactly one of `path`, `text`, `sha256`, `unresolved`; `template` (bool) | `sha256` of the exact bytes (UTF-8 for `text`); `path` if given. `text` is never stored |
| `skills` | `id` + `path` or `sha256` (not both), optional `source`; or `unresolved` | Fingerprint and per-file digests (see below), `source` |
| `tools` | `id`, `description`, `input_schema` (required unless `unresolved`), `output_schema` | Canonical schemas |
| `mcp` | `id`, `transport`, `server`, optional `catalog` (inline) or `catalog_path` (file) | `connection` and, if given, the catalog snapshot |
| `guardrails`, `permissions` | `id`, any of `version`, `source`, `config`, one of `path`/`text`/`sha256`; or `unresolved` | All given fields; content hashed |

Prompts: hash the template, never a prompt already filled with user data. Set
`"template": true` for templates.

MCP catalog snapshots use the shape of an MCP `tools/list` result:
`{"tools": [{"name", "title", "description", "inputSchema", "outputSchema", "annotations"}]}`.
Other fields (`nextCursor`, `_meta`, ...) are ignored. Snake-case `input_schema`/`output_schema`
are accepted too.

## Lockfile v1

```json
{
  "agents": {
    "<agent id>": {
      "model": {"provider": "...", "id": "...", "mutable": true, "options": {}},
      "prompts": [{"id": "...", "path": "...", "sha256": "...", "template": true}],
      "skills": [{"id": "...", "source": "...", "path": "...", "sha256": "...", "files": {"SKILL.md": "<sha256>"}}],
      "tools": [{"id": "...", "description": "...", "input_schema": {}, "output_schema": {}}],
      "mcp": [{"id": "...", "connection": {"transport": "...", "server": "..."},
               "catalog": {"tools": [{"id": "<name>", "title": "...", "description": "...",
                                      "input_schema": {}, "output_schema": {}, "annotations": {}}]}}],
      "guardrails": [{"id": "...", "version": "...", "source": "...", "config": {}, "path": "...", "sha256": "..."}],
      "permissions": [ "same shape as guardrails" ],
      "unresolved": {"<component>": "<reason>"}
    }
  },
  "lock_version": 1
}
```

- Fields that are absent, `false` (`mutable`, `template`) or empty (`options`, `unresolved`)
  are omitted. An item that is unresolved has only `id` and `unresolved`.
- A component is either present (possibly `[]`) or listed in `unresolved`, never both.
- An MCP entry without `catalog` means no snapshot was supplied.
- Guardrails and permissions are always **declared** evidence.

### Canonical serialization

The same semantic input always produces the same bytes:

1. Object keys sorted by byte order, at every level (including inside schemas and configs).
2. Two-space indentation, `": "` separator, one trailing newline (serde_json pretty printer).
3. Collections whose order is meaningless are sorted by `id`: `skills`, `tools`, `mcp`,
   `permissions`, MCP catalog tools, agents (object keys).
4. Collections whose order is configuration keep the input order: `prompts`, `guardrails`.
5. JSON Schemas: `required` and `type` arrays are sorted and deduplicated, except inside
   data keywords (`default`, `const`, `enum`, `examples`, `example`). Nothing else
   (e.g. `enum` order) is touched.
6. Numbers in schemas, `options`, `config` and MCP annotations: a float with no fractional
   part is written as an integer (`0.0` becomes `0`). Other numbers are kept as given.
7. No timestamps, tool version, absolute paths, hostnames or environment data.

### Skill fingerprint

For a skill `path`:

- A file is hashed alone and listed under its own file name.
- A directory is walked recursively. Entries whose name starts with `.` (e.g. `.git`,
  `.DS_Store`), `__pycache__` and `node_modules` are skipped, with their contents.
- Other special files (FIFOs, sockets, devices) are an error: they are never read.
- Symbolic links are **never followed**. A link is recorded as
  `symlink:<sha256 of the link target text>`, so retargeting it is a change but its target's
  content is not read (and cannot escape the root).
- `files` maps `/`-separated paths relative to the skill path to the lowercase hex SHA-256
  of each file's bytes.
- `sha256` is the SHA-256 of the concatenation, in byte order of the keys, of
  `<path> 0x00 <value> 0x0A` for every entry.

## Versioning

`manifest_version` and `lock_version` change only on incompatible changes. A newer
`agent-lock` must keep reading older versions or fail with exit code 2 and a clear message.
