import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { openai } from "@ai-sdk/openai";
import { ToolLoopAgent, tool } from "ai";
import { z } from "zod";
import { config } from "./config.ts";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (p: string): string => readFileSync(join(root, p), "utf8");

export const tools = {
  crear_ticket: tool({
    description: "Create a support ticket.",
    inputSchema: z.object({
      titulo: z.string(),
      descripcion: z.string(),
      prioridad: z.enum(["baja", "media", "alta"]).optional(),
    }),
    execute: async ({ titulo }) => ({ id: "T-1", titulo }),
  }),
};

// MCP stays as config only: creating an MCP client would open connections.
// The provider reads OPENAI_API_KEY lazily, on the first request, so building
// the agent needs no key and no network.
export function buildAgent() {
  return new ToolLoopAgent({
    id: config.id,
    model: openai(config.model.id),
    temperature: config.model.options.temperature,
    instructions: `${read(config.prompt.path)}\n\n${read(`${config.skill.dir}/SKILL.md`)}`,
    tools,
  });
}
