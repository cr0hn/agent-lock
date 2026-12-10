import { pathToFileURL } from "node:url";
import { asSchema } from "ai";
import { buildAgent } from "./agent.ts";
import { config } from "./config.ts";

export async function buildManifest() {
  const { tools } = buildAgent();
  const toolEntries = await Promise.all(
    Object.entries(tools).map(async ([id, t]) => ({
      id,
      ...(t.description === undefined ? {} : { description: t.description }),
      input_schema: await asSchema(t.inputSchema).jsonSchema,
    })),
  );
  return {
    manifest_version: 1,
    agents: [
      {
        id: config.id,
        model: config.model,
        prompts: [config.prompt],
        skills: [{ id: config.skill.id, path: config.skill.dir }],
        tools: toolEntries,
        mcp: config.mcp,
        guardrails: [config.guardrail],
        permissions: [config.permission],
      },
    ],
  };
}

// Run as a script only (not when imported by the tests).
if (process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href) {
  process.stdout.write(JSON.stringify(await buildManifest(), null, 2) + "\n");
}
