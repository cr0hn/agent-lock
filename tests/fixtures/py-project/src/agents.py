"""Support agents: three providers, several models."""
import os

import anthropic
import boto3
from openai import OpenAI
from pydantic_ai import Agent

# model = "gpt-3.5-turbo"  (commented out: must not be detected)
SMART = "claude-sonnet-4-5-20250929"
FAST = "claude-3-5-haiku-latest"

claude = anthropic.Anthropic(default_headers={"anthropic-beta": "prompt-caching-2024-07-31"})
oai = OpenAI(base_url="https://api.openai.com/v1")
deepseek = OpenAI(base_url="https://user:pass@api.deepseek.com/v1?key=abc")
bedrock = boto3.client("bedrock-runtime", region_name="eu-west-1")

agent = Agent("openai:gpt-4o-2024-08-06", system_prompt="You are the support agent. Be brief.")


@agent.tool_plain
def crear_ticket(titulo: str, descripcion: str, prioridad: str | None = None) -> str:
    """Create a support ticket."""
    return "T-1"


def answer(question: str) -> str:
    claude.messages.create(model=SMART, max_tokens=1024, temperature=0, messages=[])
    claude.messages.create(model=FAST, max_tokens=256, messages=[])
    oai.chat.completions.create(model="gpt-4o-mini", messages=[])
    oai.chat.completions.create(model=os.environ["OPENAI_FALLBACK_MODEL"], messages=[])
    bedrock.converse(
        modelId="anthropic.claude-3-5-sonnet-20240620-v1:0",
        messages=[],
        guardrailConfig={"guardrailIdentifier": "gr-support", "guardrailVersion": "2"},
    )
    return os.getenv("ANTHROPIC_API_KEY", "")
