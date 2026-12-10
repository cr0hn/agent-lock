#!/usr/bin/env bash
# Pin, change, detect, re-pin: the agent-lock loop on a copy of this example.
set -euo pipefail

SRC="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BIN="${AGENT_LOCK:-$SRC/../../target/debug/agent-lock}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

cp -R "$SRC/." "$WORK/"
rm -rf "$WORK/.venv" "$WORK/agent.lock.json"
cd "$WORK"

export_manifest() { env -u OPENAI_API_KEY uv run --frozen python export_manifest.py; }

expect() { # expect <code> <command...>
  local want="$1" got=0
  shift
  "$@" || got=$?
  if [ "$got" -ne "$want" ]; then
    echo "FAIL: expected exit $want, got $got: $*" >&2
    exit 1
  fi
}

step() { echo; echo "== $*"; }

step "generate lock"
export_manifest | "$BIN" generate -m - --root . -l agent.lock.json

step "verify (expect 0)"
export_manifest | expect 0 "$BIN" verify -m - --root . -l agent.lock.json

step "apply change.patch"
patch -p1 < change.patch

step "verify (expect 1)"
export_manifest | expect 1 "$BIN" verify -m - --root . -l agent.lock.json

step "diff"
export_manifest | "$BIN" diff -m - --root . -l agent.lock.json || true

step "generate again"
export_manifest | "$BIN" generate -m - --root . -l agent.lock.json

step "verify (expect 0)"
export_manifest | expect 0 "$BIN" verify -m - --root . -l agent.lock.json

echo; echo "demo OK"
