"""Builds the Pydantic AI agent from the shared configuration."""

from pathlib import Path
from typing import Literal

from pydantic_ai import Agent
from pydantic_ai.settings import ModelSettings

from config import CONFIG, AgentConfig

ROOT = Path(__file__).resolve().parent


def crear_ticket(
    titulo: str, descripcion: str, prioridad: Literal["baja", "media", "alta"] | None = None
) -> str:
    """Create a support ticket."""
    return "TCK-0001"


def build_agent(config: AgentConfig = CONFIG) -> Agent[None, str]:
    prompt = (ROOT / config.prompt_path).read_text(encoding="utf-8")
    skill = (ROOT / config.skill_dir / "SKILL.md").read_text(encoding="utf-8")
    settings = ModelSettings(temperature=float(config.model.options["temperature"]))
    return Agent(
        config.model.name,
        instructions=[prompt, skill],
        model_settings=settings,
        tools=[crear_ticket],
        defer_model_check=True,  # no API key or network needed to build
    )
