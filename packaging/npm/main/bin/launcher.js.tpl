#!/usr/bin/env node
// Resolves the platform package that holds the prebuilt binary and runs it.
const { spawnSync } = require("child_process");
const path = require("path");

const PLATFORMS = __PLATFORMS__;
const key = `${process.platform}-${process.arch}`;
const pkg = PLATFORMS[key];
if (!pkg) {
  console.error(`__BIN__: unsupported platform ${key}`);
  process.exit(1);
}
const exe = process.platform === "win32" ? "__BIN__.exe" : "__BIN__";
let bin;
try {
  bin = path.join(path.dirname(require.resolve(`${pkg}/package.json`)), "bin", exe);
} catch {
  console.error(`__BIN__: package ${pkg} is missing (installed with --no-optional?). Reinstall ai-lockfile.`);
  process.exit(1);
}
const r = spawnSync(bin, process.argv.slice(2), { stdio: "inherit" });
if (r.error) {
  console.error(r.error.message);
  process.exit(1);
}
// Forward the child's exit code; a signal death becomes 128+signal-ish 1.
process.exit(r.status ?? 1);
