// The single source of truth: the agent is built from this object and the
// manifest is exported from it. Paths are relative to the example directory.
export const config = {
  id: "soporte",
  model: {
    provider: "openai",
    id: "gpt-4o-2024-08-06",
    options: { temperature: 0 },
  },
  prompt: { id: "system", path: "prompts/system.md" },
  skill: { id: "triage", dir: "skills/triage" },
  guardrail: {
    id: "aprobacion_escrituras",
    version: "v2",
    config: { requires_human: true },
  },
  permission: { id: "tickets.write", source: "policy:support-writes" },
  mcp: [
    {
      id: "tickets",
      transport: "streamable-http",
      server: "https://mcp.example.com/tickets",
    },
    {
      id: "docs",
      transport: "stdio",
      server: "npx -y @acme/docs-mcp@1.4.2",
      catalog_path: "mcp/docs.catalog.json",
    },
  ],
} as const;
