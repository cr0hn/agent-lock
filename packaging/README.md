# Packaging (PyPI and npm, no Rust needed for users)

Status: 0.1.0 is on PyPI. On npm the five packages were uploaded and wait for approval (staged publishing); `ai-lockfile-win32-x64` was rejected by npm's spam filter and is not published.

Package name on both registries: `ai-lockfile`. The installed command is the
`[[bin]] name` of the root `Cargo.toml`; scripts read it, nothing is hardcoded.

## Build

Needs: rustup targets (`aarch64-apple-darwin x86_64-apple-darwin
x86_64-unknown-linux-musl aarch64-unknown-linux-musl x86_64-unknown-linux-gnu
aarch64-unknown-linux-gnu x86_64-pc-windows-msvc`), `zig`, `cargo-zigbuild`,
`cargo-xwin`, `maturin` (`uv tool install maturin`), Node/npm.

```sh
packaging/build-all.sh     # about 5 min; output in packaging/dist/ (gitignored)
```

- `dist/wheels/`: macOS arm64 and x86_64, manylinux2014 and musllinux (x86_64,
  aarch64), Windows x86_64, plus the sdist.
- `dist/npm/`: `ai-lockfile` (launcher) and `ai-lockfile-{darwin-arm64,
  darwin-x64,linux-x64,linux-arm64,win32-x64}` (static musl on Linux), as
  folders and as `.tgz` from `npm pack`. Unscoped names on purpose: scoped
  `@ai-lockfile/*` would need an npm org.

Bump the version only in the root `Cargo.toml`; both builds read it.

## Check (before any upload)

```sh
twine check packaging/dist/wheels/*
python3 -m venv /tmp/v && /tmp/v/bin/pip install packaging/dist/wheels/<macos wheel>
/tmp/v/bin/ai-lockfile --version
unzip -l packaging/dist/wheels/<wheel>      # one binary under *.data/scripts/
cd $(mktemp -d) && npm init -y && npm i /abs/path/dist/npm/ai-lockfile-darwin-arm64-*.tgz /abs/path/dist/npm/ai-lockfile-0.*.tgz && npx ai-lockfile --version
```

## Release (only with the owner's OK; needs PyPI and npm tokens)

PyPI:

```sh
twine upload packaging/dist/wheels/*     # or: maturin upload packaging/dist/wheels/*
```

npm: platform packages first, the main package last (it depends on them).

```sh
cd packaging/dist/npm
for p in ai-lockfile-darwin-arm64 ai-lockfile-darwin-x64 ai-lockfile-linux-x64 \
         ai-lockfile-linux-arm64 ai-lockfile-win32-x64; do npm publish "$p" --access public; done
npm publish ai-lockfile --access public
```

Then tag the release in git.

## Known limits

- Wheels carry no LICENSE files (maturin only adds them to the sdist); the
  license is in the metadata (`License-Expression`).
- Linux and Windows binaries are cross-compiled and only inspected, never run
  on their OS.
- No code signing or notarization of the macOS binaries.
