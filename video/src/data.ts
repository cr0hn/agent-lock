// Real output captured with the release build (`cargo build --release`), run on a copy of
// tests/fixtures/py-project. Lines are verbatim; the `verify` detail lines of the model
// entries are kept, nothing else is trimmed. `ai-lockfile verify` exited 1, then 0.
export const GENERATE = 'wrote ./ai.lock: 4 components, 6 models, 1 guardrails, 3 MCP servers, 1 tools';

// Edit made with sed on src/agents.py (lines taken from `git diff --no-index`).
export const DIFF: {sign: '-' | '+'; text: string}[] = [
  {sign: '-', text: 'FAST = "claude-3-5-haiku-latest"'},
  {sign: '+', text: 'FAST = "claude-3-5-haiku-20241022"'},
  {sign: '-', text: '"guardrailVersion": "2"'},
  {sign: '+', text: '"guardrailVersion": "3"'},
];

export const VERIFY_FAIL: string[] = [
  '+ model anthropic claude-3-5-haiku-20241022  files=src/agents.py status=pinned version=20241022',
  '- model anthropic claude-3-5-haiku-latest  files=src/agents.py status=alias',
  '~ guardrail bedrock-guardrails gr-support',
  '    version: "2" -> "3"',
];
export const MISMATCH = './ai.lock does not match the project. Review the changes, run `ai-lockfile generate` and commit ai.lock.';
export const MATCH = './ai.lock matches the project';
