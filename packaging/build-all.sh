#!/usr/bin/env bash
# Cross-compiles every target from this Mac and builds wheels + npm packages
# into packaging/dist/. Needs: rustup targets, zig, cargo-zigbuild, cargo-xwin,
# maturin (uv tool install maturin). Does not publish anything.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
DIST="$ROOT/packaging/dist"
rm -rf "$DIST"; mkdir -p "$DIST/wheels"

# triple|builder (native | zig | xwin | zigwheel = wheel only, manylinux2014 for pip on glibc Linux)
TARGETS="aarch64-apple-darwin|native
x86_64-apple-darwin|native
x86_64-unknown-linux-musl|zig
aarch64-unknown-linux-musl|zig
x86_64-pc-windows-msvc|xwin
x86_64-unknown-linux-gnu|zigwheel
aarch64-unknown-linux-gnu|zigwheel"

while IFS='|' read -r triple how; do
  echo "== $triple ($how)"
  case $how in
    native) cargo build --release --target "$triple"
            (cd packaging/pypi && maturin build --release --target "$triple" -o "$DIST/wheels") ;;
    zig)    cargo zigbuild --release --target "$triple"
            (cd packaging/pypi && maturin build --release --target "$triple" --zig -o "$DIST/wheels") ;;
    zigwheel) (cd packaging/pypi && maturin build --release --target "$triple" --zig --compatibility manylinux2014 -o "$DIST/wheels") ;;
    xwin)   cargo xwin build --release --target "$triple"
            (cd packaging/pypi && maturin build --release --target "$triple" -o "$DIST/wheels") ;;
  esac
done <<< "$TARGETS"

(cd packaging/pypi && maturin sdist -o "$DIST/wheels") || echo "sdist skipped"
packaging/npm/build.sh
echo "done: $DIST"
