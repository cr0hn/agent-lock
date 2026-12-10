#!/usr/bin/env bash
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
bin="${AGENT_LOCK:-$here/../../target/debug/agent-lock}"
[[ "$bin" = /* ]] || bin="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")"
unset OPENAI_API_KEY

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
for f in src prompts skills mcp tests package.json tsconfig.json change.patch; do cp -R "$here/$f" "$work/"; done
ln -s "$here/node_modules" "$work/node_modules"
cd "$work"

export_manifest() { npx tsx src/export-manifest.ts; }
expect() { # expect <code> <cmd...>
  local want="$1"; shift; local got=0
  "$@" || got=$?
  [[ "$got" -eq "$want" ]] || { echo "FAIL: expected exit $want, got $got: $*" >&2; exit 1; }
  echo "ok: exit $got <- $*"
}
verify() { export_manifest | "$bin" verify -m - --root . -l agent.lock.json; }

export_manifest | "$bin" generate -m - --root . -l agent.lock.json
expect 0 verify
cp agent.lock.json old.lock.json
patch -p1 < change.patch
expect 1 verify
diff_out="$(export_manifest | "$bin" diff -m - --root . -l agent.lock.json || true)"
echo "$diff_out"
grep -q prioridad <<<"$diff_out" || { echo "FAIL: diff lacks prioridad" >&2; exit 1; }
grep -q v3 <<<"$diff_out" || { echo "FAIL: diff lacks guardrail v3" >&2; exit 1; }
export_manifest | "$bin" generate -m - --root . -l agent.lock.json
expect 0 verify
echo "demo ok"
