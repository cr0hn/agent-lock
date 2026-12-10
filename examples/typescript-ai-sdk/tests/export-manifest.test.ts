import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { buildManifest } from "../src/export-manifest.ts";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const bin = process.env["AGENT_LOCK"] ?? join(root, "../../target/debug/agent-lock");

test("unit: manifest shape, optional prioridad, guardrail v2", async () => {
  const m = await buildManifest();
  assert.equal(m.manifest_version, 1);
  const agent = m.agents[0];
  assert.ok(agent);
  const t = agent.tools[0];
  assert.ok(t);
  assert.equal(t.id, "crear_ticket");
  const schema = t.input_schema as { required?: string[]; properties: Record<string, unknown> };
  assert.deepEqual(schema.required, ["titulo", "descripcion"]);
  assert.ok("prioridad" in schema.properties);
  assert.equal(agent.guardrails[0]?.version, "v2");
  assert.equal(agent.mcp.find((x) => x.id === "tickets")?.transport, "streamable-http");
});

test("integration: real exporter subprocess leaks no secret and verifies against the lock", () => {
  const secret = "sk-test-SECRET-should-not-leak";
  const r = spawnSync("npx", ["tsx", "src/export-manifest.ts"], {
    cwd: root,
    encoding: "utf8",
    env: { ...process.env, OPENAI_API_KEY: secret },
  });
  assert.equal(r.status, 0, r.stderr);
  assert.ok(!r.stdout.includes(secret) && !r.stderr.includes(secret));
  JSON.parse(r.stdout);
  assert.ok(existsSync(bin), "agent-lock binary not built: run `cargo build` at the repo root or set AGENT_LOCK");
  const v = spawnSync(bin, ["verify", "-m", "-", "--root", ".", "-l", "agent.lock.json"], {
    cwd: root,
    encoding: "utf8",
    input: r.stdout,
  });
  assert.equal(v.status, 0, v.stdout + v.stderr);
});
