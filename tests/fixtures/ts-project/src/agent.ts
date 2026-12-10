import Anthropic from "@anthropic-ai/sdk";
import { tool } from "ai";
import { z } from "zod";

// const legacy = "gpt-3.5-turbo";
const client = new Anthropic();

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

export async function answer(text: string) {
  return client.messages.create({
    model: "claude-sonnet-4-5-20250929",
    max_tokens: 1024,
    temperature: 0.2,
    system: "You are the support agent.",
    messages: [{ role: "user", content: text }],
  });
}

export const fallback = process.env.ANTHROPIC_MODEL;
export const model = process.env.MODEL_ID;

import { StdioClientTransport } from "@modelcontextprotocol/sdk/client/stdio.js";
export const transport = new StdioClientTransport({ command: "npx", args: ["-y", "@acme/docs-mcp@1.4.2"] });
