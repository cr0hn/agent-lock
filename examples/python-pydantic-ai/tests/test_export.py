import json
import os
import subprocess
import sys
from pathlib import Path


from export_manifest import build_manifest

ROOT = Path(__file__).resolve().parent.parent
SECRET = "sk-test-SECRET-should-not-leak"


def _agent() -> dict[str, object]:
    return build_manifest()["agents"][0]


def test_manifest_shape() -> None:
    m = build_manifest()
    assert m["manifest_version"] == 1
    agent = m["agents"][0]
    assert agent["id"] == "soporte"
    assert agent["model"] == {
        "provider": "openai",
        "id": "gpt-4o-2024-08-06",
        "options": {"temperature": 0},
    }
    assert [x["id"] for x in agent["mcp"]] == ["tickets", "docs"]
    assert "catalog_path" not in agent["mcp"][0]
    assert agent["mcp"][1]["catalog_path"] == "mcp/docs.catalog.json"
    assert agent["permissions"] == [{"id": "tickets.write", "source": "policy:support-writes"}]


def test_tool_schema_prioridad_optional() -> None:
    tool = _agent()["tools"][0]
    assert tool["id"] == "crear_ticket"
    schema = tool["input_schema"]
    assert set(schema["required"]) == {"titulo", "descripcion"}
    assert "prioridad" in schema["properties"]


def test_guardrail_v2() -> None:
    assert _agent()["guardrails"] == [
        {"id": "aprobacion_escrituras", "version": "v2", "config": {"requires_human": True}}
    ]


def _run_exporter() -> subprocess.CompletedProcess[str]:
    env = {**os.environ, "OPENAI_API_KEY": SECRET}
    return subprocess.run(
        [sys.executable, "export_manifest.py"],
        cwd=ROOT,
        env=env,
        capture_output=True,
        text=True,
        check=True,
    )


def test_exporter_does_not_leak_env() -> None:
    out = _run_exporter()
    assert SECRET not in out.stdout + out.stderr
    assert json.loads(out.stdout)["manifest_version"] == 1


def test_verify_against_committed_lock() -> None:
    binary = Path(os.environ.get("AGENT_LOCK", ROOT / "../../target/debug/agent-lock"))
    assert binary.exists(), (
        "agent-lock binary not built: run `cargo build` at the repo root or set AGENT_LOCK"
    )
    res = subprocess.run(
        [str(binary), "verify", "-m", "-", "--root", ".", "-l", "agent.lock.json"],
        cwd=ROOT,
        input=_run_exporter().stdout,
        capture_output=True,
        text=True,
    )
    assert res.returncode == 0, res.stdout + res.stderr
