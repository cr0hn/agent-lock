//! Walks a project, applies the rules and builds the [`Lock`]. Reads files only; never
//! runs code, never reads `.env` files with values, never touches the network.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use regex::Regex;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::hash::{fingerprint, sha256_text};
use crate::lexer::{Lexed, Literal, lex};
use crate::lock::{
    AiFile, Component, EnvVar, Guardrail, LOCK_VERSION, Lock, Mcp, Model, ModelStatus, Prompt,
    Setting, Tool,
};
use crate::packages::{self, PackageRef};
use crate::rules::{Ecosystem, Language, RuleSet};

/// Directories never entered, even when not ignored by `.gitignore`.
const SKIPPED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    ".venv",
    "venv",
    "__pycache__",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    ".tox",
    ".nox",
    "site-packages",
    "target",
    ".next",
    ".nuxt",
    ".turbo",
    ".cache",
];

/// Source files larger than this are skipped (minified bundles, generated code).
const MAX_SOURCE_BYTES: u64 = 2 * 1024 * 1024;
/// Lockfiles can be large.
const MAX_PACKAGE_FILE_BYTES: u64 = 64 * 1024 * 1024;

type Files = BTreeSet<String>;
/// (provider, id, status, version, via)
type ModelKey = (String, String, ModelStatus, Option<String>, Option<String>);

#[derive(Default)]
struct Acc {
    usage: BTreeMap<String, Files>,
    packages: Vec<(String, PackageRef)>,
    models: BTreeMap<ModelKey, Files>,
    guardrails: BTreeMap<(String, String, Option<String>, Option<String>), Files>,
    settings: BTreeMap<(String, String, String, Option<String>), Files>,
    env: BTreeMap<(String, String), Files>,
    tools: Vec<Tool>,
    mcp: Vec<Mcp>,
    prompts: Vec<Prompt>,
    files: BTreeMap<String, AiFile>,
}

/// Scans `root` with `rules`.
pub fn scan(root: &Path, rules: &RuleSet) -> Result<Lock> {
    if !root.is_dir() {
        return Err(Error::invalid(
            root.display().to_string(),
            "not a directory",
        ));
    }
    let mut paths = Vec::new();
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|e| {
            !(e.file_type().is_some_and(|t| t.is_dir())
                && e.file_name()
                    .to_str()
                    .is_some_and(|n| SKIPPED_DIRS.contains(&n)))
        })
        .build();
    for entry in walker {
        let entry = entry.map_err(|e| Error::invalid(root.display().to_string(), e.to_string()))?;
        if entry.file_type().is_some_and(|t| t.is_file()) {
            paths.push(entry.into_path());
        }
    }
    paths.sort();

    let mut acc = Acc::default();
    for path in &paths {
        let Some(rel) = relative(root, path) else {
            continue;
        };
        file(&mut acc, rules, root, path, &rel)?;
    }
    Ok(assemble(acc, rules))
}

fn relative(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
    Some(parts?.join("/"))
}

fn read_text(path: &Path, limit: u64) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > limit {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    String::from_utf8(bytes).ok()
}

fn is_env_file(name: &str) -> Option<bool> {
    // Some(true): example env file (names only). Some(false): real env file, never read.
    if name == ".env" || name.starts_with(".env.") || name.ends_with(".env") {
        let example = ["example", "sample", "template", "dist", "defaults"]
            .iter()
            .any(|k| name.contains(k));
        return Some(example);
    }
    None
}

fn file(acc: &mut Acc, rules: &RuleSet, root: &Path, path: &Path, rel: &str) -> Result<()> {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if let Some(example) = is_env_file(name) {
        if example && let Some(text) = read_text(path, MAX_SOURCE_BYTES) {
            env_names_in_env_file(acc, rules, rel, &text);
        }
        return Ok(());
    }
    if packages::is_package_file(name)
        && let Some(text) = read_text(path, MAX_PACKAGE_FILE_BYTES)
    {
        for p in packages::parse(name, &text) {
            acc.packages.push((rel.to_owned(), p));
        }
    }
    let matches = rules.file_globs.matches(rel);
    if let Some(&i) = matches.first() {
        let rule = &rules.files[i];
        if rule.directory {
            let dir_rel = rel.rsplit_once('/').map_or("", |(d, _)| d);
            if !acc.files.contains_key(dir_rel) {
                let (digest, _) = fingerprint(&root.join(dir_rel))?;
                acc.files.insert(
                    dir_rel.to_owned(),
                    AiFile {
                        path: if dir_rel.is_empty() {
                            ".".to_owned()
                        } else {
                            dir_rel.to_owned()
                        },
                        kind: rule.kind.clone(),
                        sha256: digest,
                    },
                );
            }
        } else if let Ok(bytes) = fs::read(path) {
            acc.files.insert(
                rel.to_owned(),
                AiFile {
                    path: rel.to_owned(),
                    kind: rule.kind.clone(),
                    sha256: sha256_text(&bytes),
                },
            );
            if rule.kind == "mcp-config"
                && let Ok(text) = String::from_utf8(bytes)
            {
                mcp_config(acc, rel, &text);
            }
        }
    }
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    let lang = match ext {
        "py" | "pyi" | "ipynb" => Some(Language::Python),
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts"
            if !name.ends_with(".min.js") && !name.ends_with(".d.ts") =>
        {
            Some(Language::Typescript)
        }
        _ => None,
    };
    if let Some(lang) = lang {
        if let Some(text) = read_text(path, MAX_SOURCE_BYTES) {
            let text = if ext == "ipynb" {
                notebook_code(&text)
            } else {
                text
            };
            source(acc, rules, rel, &text, lang);
        }
    } else if (name.starts_with("docker-compose")
        || name.starts_with("compose.")
        || name == "Dockerfile")
        && let Some(text) = read_text(path, MAX_SOURCE_BYTES)
    {
        env_names_in_text(acc, rules, rel, &text);
    }
    Ok(())
}

fn notebook_code(text: &str) -> String {
    let Ok(doc) = serde_json::from_str::<Value>(text) else {
        return String::new();
    };
    let mut out = String::new();
    for cell in doc
        .get("cells")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if cell.get("cell_type").and_then(Value::as_str) != Some("code") {
            continue;
        }
        match cell.get("source") {
            Some(Value::String(s)) => out.push_str(s),
            Some(Value::Array(lines)) => lines
                .iter()
                .filter_map(Value::as_str)
                .for_each(|l| out.push_str(l)),
            _ => {}
        }
        out.push('\n');
    }
    out
}

fn insert<K: Ord>(map: &mut BTreeMap<K, Files>, key: K, rel: &str) {
    map.entry(key).or_default().insert(rel.to_owned());
}

fn env_names_in_env_file(acc: &mut Acc, rules: &RuleSet, rel: &str, text: &str) {
    for line in text.lines() {
        let line = line.trim_start().trim_start_matches("export ").trim_start();
        let Some((name, _value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if let Some(provider) = rules.env_provider(name) {
            insert(&mut acc.env, (name.to_owned(), provider.to_owned()), rel);
        }
    }
}

fn env_names_in_text(acc: &mut Acc, rules: &RuleSet, rel: &str, text: &str) {
    let re = Regex::new(r"\b[A-Z][A-Z0-9_]{2,}\b").expect("valid regex");
    for m in re.find_iter(text) {
        if let Some(provider) = rules.env_provider(m.as_str()) {
            insert(
                &mut acc.env,
                (m.as_str().to_owned(), provider.to_owned()),
                rel,
            );
        }
    }
}

fn eco_of(lang: Language) -> Ecosystem {
    if lang == Language::Python {
        Ecosystem::Pypi
    } else {
        Ecosystem::Npm
    }
}

fn source(acc: &mut Acc, rules: &RuleSet, rel: &str, text: &str, lang: Language) {
    // Windows line endings would break `$` anchors and change declaration hashes.
    let text = text.replace("\r\n", "\n");
    let lexed = lex(&text, lang);
    let code = &lexed.code;
    let mut ai = false;
    for r in rules
        .packages
        .iter()
        .filter(|r| r.ecosystem == eco_of(lang))
    {
        if r.imports.iter().any(|re| re.is_match(code)) {
            insert(&mut acc.usage, r.id.clone(), rel);
            ai = true;
        }
    }
    for lit in lexed
        .literals
        .iter()
        .filter(|l| !l.template && l.text.len() < 200)
    {
        if let Some(m) = rules.model(&lit.text) {
            let status = if m.pinned {
                ModelStatus::Pinned
            } else {
                ModelStatus::Alias
            };
            insert(
                &mut acc.models,
                (m.provider, m.id, status, m.version, m.via),
                rel,
            );
            ai = true;
        }
    }
    for r in rules
        .dynamic_models
        .iter()
        .filter(|r| r.language.applies_to(lang))
    {
        for c in r.pattern.captures_iter(code) {
            let source = c.name("source").map_or("runtime", |m| m.as_str());
            let key = (
                "unknown".to_owned(),
                format!("env:{source}"),
                ModelStatus::Dynamic,
                None,
                None,
            );
            insert(&mut acc.models, key, rel);
            ai = true;
        }
    }
    for g in rules
        .guardrails
        .iter()
        .filter(|g| g.language.applies_to(lang))
    {
        for re in &g.patterns {
            for c in re.captures_iter(code) {
                let group = |n: &str| {
                    c.name(n)
                        .map(|m| m.as_str().trim_matches(['"', '\'']).to_owned())
                };
                let key = (
                    g.id.clone(),
                    g.name.clone(),
                    group("identifier"),
                    group("version"),
                );
                insert(&mut acc.guardrails, key, rel);
                ai = true;
            }
        }
    }
    env_in_code(acc, rules, rel, code);
    if ai {
        settings(acc, rules, rel, code, lang);
    }
    for t in rules.tools.iter().filter(|t| t.language.applies_to(lang)) {
        for c in t.pattern.captures_iter(code) {
            let whole = c.get(0).expect("group 0");
            let named = c.name("name").map(|m| m.as_str().to_owned());
            let tool = if lang == Language::Python {
                python_tool(&lexed, whole.start(), whole.end(), named)
            } else {
                ts_tool(&lexed, whole.start(), whole.end(), named)
            };
            if let Some((name, params, sha256)) = tool {
                acc.tools.push(Tool {
                    file: rel.to_owned(),
                    name,
                    rule: t.id.clone(),
                    params,
                    sha256,
                });
            }
        }
    }
    for r in rules
        .mcp_code
        .iter()
        .filter(|r| r.language.applies_to(lang))
    {
        for c in r.pattern.captures_iter(code) {
            let url = c.name("url").map(|m| sanitize_url(m.as_str()));
            let command = c
                .name("command")
                .map(|m| with_args(&lexed, m.as_str(), c.get(0).expect("group 0").end()));
            let (package, version) = command.as_deref().map(launch_package).unwrap_or_default();
            acc.mcp.push(Mcp {
                file: rel.to_owned(),
                name: r.id.clone(),
                transport: c.name("transport").map(|m| m.as_str().to_lowercase()),
                command: command.map(|cmd| redact_args(&cmd)),
                url,
                package,
                version,
                env: vec![],
            });
        }
    }
    for r in rules.prompts.iter().filter(|r| r.language.applies_to(lang)) {
        for m in r.pattern.find_iter(code) {
            if let Some(lit) = lexed.literal_at(m.end()) {
                acc.prompts.push(Prompt {
                    file: rel.to_owned(),
                    rule: r.id.clone(),
                    sha256: sha256_text(lit.text.as_bytes()),
                    template: lit.template,
                });
            }
        }
    }
}

fn env_in_code(acc: &mut Acc, rules: &RuleSet, rel: &str, code: &str) {
    let re = Regex::new(
        r#"(?:os\.environ(?:\.get)?\s*[\[(]\s*|os\.getenv\(\s*|getenv\(\s*|process\.env\[\s*|Deno\.env\.get\(\s*|import\.meta\.env\[\s*)["']([A-Za-z_][A-Za-z0-9_]*)["']|(?:process\.env|import\.meta\.env)\.([A-Za-z_][A-Za-z0-9_]*)"#,
    )
    .expect("valid regex");
    for c in re.captures_iter(code) {
        let name = c
            .get(1)
            .or_else(|| c.get(2))
            .expect("one group matches")
            .as_str();
        if let Some(provider) = rules.env_provider(name) {
            insert(&mut acc.env, (name.to_owned(), provider.to_owned()), rel);
        }
    }
}

fn settings(acc: &mut Acc, rules: &RuleSet, rel: &str, code: &str, lang: Language) {
    for s in rules
        .settings
        .iter()
        .filter(|s| s.language.applies_to(lang))
    {
        for c in s.pattern.captures_iter(code) {
            let Some(v) = c.name("value") else { continue };
            let raw = v.as_str().trim().trim_matches(['"', '\'', '`']);
            if raw.is_empty() || raw.contains("${") || raw.contains('{') && s.kind == "endpoint" {
                continue;
            }
            let (value, provider) = if s.kind == "endpoint" {
                let url = sanitize_url(raw);
                let host = url
                    .split("://")
                    .nth(1)
                    .unwrap_or(&url)
                    .split(['/', ':'])
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                let provider = rules.host_provider(&host).map(str::to_owned);
                (url, provider)
            } else {
                (raw.to_owned(), None)
            };
            insert(
                &mut acc.settings,
                (s.kind.clone(), s.name.clone(), value, provider),
                rel,
            );
        }
    }
}

/// Removes user info, query string and fragment from a URL.
#[must_use]
pub fn sanitize_url(url: &str) -> String {
    let url = url.split(['?', '#']).next().unwrap_or(url);
    match url.split_once("://") {
        Some((scheme, rest)) => {
            let (authority, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
            let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
            if path.is_empty() {
                format!("{scheme}://{host}")
            } else {
                format!("{scheme}://{host}/{path}")
            }
        }
        None => url.to_owned(),
    }
}

fn is_secretish_flag(flag: &str) -> bool {
    let f = flag
        .trim_start_matches('-')
        .to_lowercase()
        .replace('-', "_");
    [
        "token",
        "key",
        "secret",
        "password",
        "passwd",
        "auth",
        "authorization",
        "cookie",
        "bearer",
    ]
    .iter()
    .any(|k| f == *k || f.ends_with(&format!("_{k}")) || f.starts_with(&format!("{k}_")))
}

fn looks_like_secret(arg: &str) -> bool {
    [
        "sk-",
        "sk_",
        "ghp_",
        "gho_",
        "github_pat_",
        "xox",
        "AKIA",
        "AIza",
        "hf_",
        "glpat-",
    ]
    .iter()
    .any(|p| arg.starts_with(p))
}

/// Replaces values of credential-like flags and secret-looking arguments with `<redacted>`.
#[must_use]
pub fn redact_args(cmd: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut redact_next = false;
    for arg in cmd.split_whitespace() {
        if redact_next {
            out.push("<redacted>".to_owned());
            redact_next = false;
            continue;
        }
        if arg.starts_with('-') {
            if let Some((flag, _)) = arg.split_once('=') {
                if is_secretish_flag(flag) {
                    out.push(format!("{flag}=<redacted>"));
                    continue;
                }
            } else if is_secretish_flag(arg) {
                redact_next = true;
            }
        } else if looks_like_secret(arg) {
            out.push("<redacted>".to_owned());
            continue;
        }
        out.push(arg.to_owned());
    }
    out.join(" ")
}

/// Package and version launched by an MCP command (`npx -y pkg@1.2.3`, `uvx pkg==1.0`, `docker run img:tag`).
#[must_use]
pub fn launch_package(cmd: &str) -> (Option<String>, Option<String>) {
    let mut words = cmd.split_whitespace();
    let Some(first) = words.next() else {
        return (None, None);
    };
    let launcher = first
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(first)
        .trim_end_matches(".cmd")
        .trim_end_matches(".exe");
    let rest: Vec<&str> = words.collect();
    let skip = |w: &&str| w.starts_with('-') || matches!(*w, "dlx" | "run" | "exec" | "x" | "tool");
    let pick = || rest.iter().find(|w| !skip(w)).copied();
    match launcher {
        "npx" | "bunx" | "pnpm" | "yarn" | "bun" | "pnpx" => {
            let Some(spec) = pick() else {
                return (None, None);
            };
            match spec.get(1..).and_then(|s| s.find('@')).map(|i| i + 1) {
                Some(at) => (Some(spec[..at].to_owned()), Some(spec[at + 1..].to_owned())),
                None => (Some(spec.to_owned()), None),
            }
        }
        "uvx" | "pipx" | "uv" => {
            let Some(spec) = pick() else {
                return (None, None);
            };
            for sep in ["==", "@"] {
                if let Some((n, v)) = spec.split_once(sep) {
                    return (Some(n.to_owned()), Some(v.to_owned()));
                }
            }
            (Some(spec.to_owned()), None)
        }
        "docker" | "podman" => {
            let image = rest
                .iter()
                .rev()
                .find(|w| !w.starts_with('-') && w.contains(['/', ':', '@']))
                .copied();
            match image {
                Some(img) => match img
                    .split_once('@')
                    .or_else(|| img.rsplit_once(':').filter(|(_, t)| !t.contains('/')))
                {
                    Some((n, v)) => (Some(n.to_owned()), Some(v.to_owned())),
                    None => (Some(img.to_owned()), None),
                },
                None => (None, None),
            }
        }
        _ => (None, None),
    }
}

fn mcp_config(acc: &mut Acc, rel: &str, text: &str) {
    // JSONC: blank comments with the TypeScript lexer first.
    let code = lex(text, Language::Typescript).code;
    let Ok(doc) = serde_json::from_str::<Value>(&code) else {
        return;
    };
    let servers = ["mcpServers", "servers", "context_servers"]
        .iter()
        .find_map(|k| {
            doc.get(*k)
                .or_else(|| doc.get("mcp").and_then(|m| m.get(*k)))
        })
        .and_then(Value::as_object);
    for (name, s) in servers.into_iter().flatten() {
        let str_of = |k: &str| s.get(k).and_then(Value::as_str);
        let command = str_of("command").map(|c| {
            let args: Vec<&str> = s
                .get("args")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            std::iter::once(c).chain(args).collect::<Vec<_>>().join(" ")
        });
        let url = str_of("url")
            .or_else(|| str_of("serverUrl"))
            .or_else(|| str_of("httpUrl"))
            .map(sanitize_url);
        let transport = str_of("type")
            .or_else(|| str_of("transport"))
            .map(str::to_owned)
            .or_else(|| {
                if command.is_some() {
                    Some("stdio".to_owned())
                } else {
                    url.as_ref().map(|_| "http".to_owned())
                }
            });
        let (package, version) = command.as_deref().map(launch_package).unwrap_or_default();
        let mut env: Vec<String> = s
            .get("env")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(k, _)| k.clone())
            .collect();
        env.sort();
        acc.mcp.push(Mcp {
            file: rel.to_owned(),
            name: name.clone(),
            transport,
            command: command.map(|c| redact_args(&c)),
            url,
            package,
            version,
            env,
        });
    }
}

/// Appends the literal items of an `args: [...]` / `args=[...]` list that follows a captured
/// command within the same call, so `command: "npx", args: ["-y", "pkg@1"]` becomes one command.
fn with_args(lexed: &Lexed, command: &str, from: usize) -> String {
    let window_end = (from + 400).min(lexed.code.len());
    let Some(window) = lexed.code.get(from..window_end) else {
        return command.to_owned();
    };
    let re = Regex::new(r#"\bargs["']?\s*[:=]\s*\["#).expect("valid regex");
    let Some(m) = re.find(window) else {
        return command.to_owned();
    };
    let open = from + m.end() - 1;
    let Some(close) = closing(lexed, open) else {
        return command.to_owned();
    };
    let args: Vec<&str> = lexed
        .literals
        .iter()
        .filter(|l| l.start > open && l.end <= close && !l.template)
        .map(|l| l.text.as_str())
        .collect();
    std::iter::once(command)
        .chain(args)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Index of the bracket that closes the one at `open`, skipping literals.
fn closing(lexed: &Lexed, open: usize) -> Option<usize> {
    let b = lexed.code.as_bytes();
    let mut depth = 0i32;
    let mut lits = lexed
        .literals
        .iter()
        .skip_while(|l| l.end <= open)
        .peekable();
    let mut i = open;
    while i < b.len() {
        if let Some(l) = lits.peek()
            && i >= l.start
        {
            i = l.end.max(i + 1);
            lits.next();
            continue;
        }
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Splits `s` (the inside of a bracket) at top-level commas.
fn split_top(lexed: &Lexed, from: usize, to: usize) -> Vec<(usize, usize)> {
    let b = lexed.code.as_bytes();
    let mut parts = Vec::new();
    let mut start = from;
    let mut i = from;
    while i < to {
        if let Some(l) = lexed.literals.iter().find(|l| l.start == i) {
            i = l.end;
            continue;
        }
        match b[i] {
            b'(' | b'[' | b'{' => {
                i = closing(lexed, i).map_or(to, |c| c + 1);
                continue;
            }
            b',' => {
                parts.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if lexed.code[start..to].trim().is_empty() {
        parts
    } else {
        parts.push((start, to));
        parts
    }
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn python_tool(
    lexed: &Lexed,
    start: usize,
    end: usize,
    named: Option<String>,
) -> Option<(String, Vec<String>, String)> {
    let def = Regex::new(r"\b(?:async\s+)?def\s+([A-Za-z_]\w*)\s*\(").expect("valid regex");
    let c = def.captures(&lexed.code[end..])?;
    let open = end + c.get(0)?.end() - 1;
    let close = closing(lexed, open)?;
    let colon = lexed.code[close..].find(':')? + close;
    let mut params = Vec::new();
    for (i, (a, b)) in split_top(lexed, open + 1, close).into_iter().enumerate() {
        let p = lexed.code[a..b].trim();
        let name = p.split([':', '=']).next().unwrap_or("").trim();
        let annotation = p.split_once(':').map_or("", |(_, t)| t);
        if name.is_empty()
            || name.starts_with('*')
            || name == "/"
            || name == "self"
            || name == "cls"
        {
            continue;
        }
        if i == 0
            && (annotation.contains("Context") || matches!(name, "ctx" | "context" | "run_context"))
        {
            continue;
        }
        let optional = split_default(p);
        params.push(if optional {
            format!("{name}?")
        } else {
            name.to_owned()
        });
    }
    let doc = lexed
        .literal_at(colon + 1)
        .map(|l: &Literal| l.text.as_str())
        .unwrap_or_default();
    let decl = format!("{}\n{}", normalize_ws(&lexed.code[start..=colon]), doc);
    Some((
        named.unwrap_or_else(|| c[1].to_owned()),
        params,
        sha256_text(decl.as_bytes()),
    ))
}

/// Whether a Python parameter has a default value (`=` outside brackets).
fn split_default(p: &str) -> bool {
    let mut depth = 0;
    for ch in p.chars() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '=' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

fn ts_tool(
    lexed: &Lexed,
    start: usize,
    end: usize,
    named: Option<String>,
) -> Option<(String, Vec<String>, String)> {
    let open = lexed.code[start..end].rfind('(').map(|i| i + start)?;
    let close = closing(lexed, open)?;
    let block = &lexed.code[open..=close];
    let field = |key: &str| -> Option<&Literal> {
        let re = Regex::new(&format!(r"\b{key}\s*:\s*")).expect("valid regex");
        re.find(block)
            .and_then(|m| lexed.literal_at(open + m.end()))
    };
    // A declared `name`/`id` is what the model sees; the variable name is the fallback.
    let name = field("name")
        .or_else(|| field("id"))
        .map(|l| l.text.clone())
        .or(named)?;
    let description = field("description")
        .map(|l| l.text.clone())
        .unwrap_or_default();
    let schema_re = Regex::new(r"\b(?:inputSchema|parameters|schema)\s*:\s*z\s*\.\s*object\s*\(")
        .expect("valid regex");
    let mut params = Vec::new();
    let mut schema_text = String::new();
    if let Some(m) = schema_re.find(block) {
        let zopen = open + m.end() - 1;
        if let Some(zclose) = closing(lexed, zopen) {
            schema_text = normalize_ws(&lexed.code[zopen..=zclose]);
            if let Some(brace) = lexed.code[zopen..zclose].find('{').map(|i| i + zopen)
                && let Some(bclose) = closing(lexed, brace)
            {
                for (a, b) in split_top(lexed, brace + 1, bclose) {
                    let entry = &lexed.code[a..b];
                    let Some((key, expr)) = entry.split_once(':') else {
                        continue;
                    };
                    let key_lit = lexed.literal_at(a).filter(|l| l.end <= b);
                    let key = key_lit.map_or_else(|| key.trim().to_owned(), |l| l.text.clone());
                    let optional = [".optional()", ".nullish()", ".default("]
                        .iter()
                        .any(|o| expr.contains(o));
                    params.push(if optional { format!("{key}?") } else { key });
                }
            }
        }
    }
    let decl = format!("{description}\n{schema_text}");
    Some((name, params, sha256_text(decl.as_bytes())))
}

fn assemble(acc: Acc, rules: &RuleSet) -> Lock {
    let mut lock = Lock {
        version: LOCK_VERSION,
        rules: rules.digest.clone(),
        ..Lock::default()
    };
    for r in &rules.packages {
        let used_in: Vec<String> = acc
            .usage
            .get(&r.id)
            .map(|f| f.iter().cloned().collect())
            .unwrap_or_default();
        let mut resolved = BTreeSet::new();
        let mut declared = BTreeSet::new();
        let mut manifests = BTreeSet::new();
        for (file, p) in &acc.packages {
            if p.ecosystem != r.ecosystem
                || !rules
                    .package_rules(p.ecosystem, &p.name)
                    .any(|x| x.id == r.id)
            {
                continue;
            }
            manifests.insert(file.clone());
            let sep = if r.ecosystem == Ecosystem::Pypi {
                "=="
            } else {
                "@"
            };
            if let Some(v) = &p.resolved {
                resolved.insert(format!("{}{sep}{v}", p.name));
            }
            if let Some(d) = &p.declared {
                let joiner = if r.ecosystem == Ecosystem::Npm {
                    "@"
                } else {
                    ""
                };
                declared.insert(format!("{}{joiner}{d}", p.name));
            }
        }
        if used_in.is_empty() && (manifests.is_empty() || r.usage_required) {
            continue;
        }
        lock.components.push(Component {
            id: r.id.clone(),
            name: r.name.clone(),
            kind: r.kind,
            ecosystem: r.ecosystem,
            provider: r.provider.clone(),
            resolved: resolved.into_iter().collect(),
            declared: declared.into_iter().collect(),
            manifests: manifests.into_iter().collect(),
            used_in,
        });
    }
    let files = |f: Files| f.into_iter().collect::<Vec<_>>();
    lock.models = acc
        .models
        .into_iter()
        .map(|((provider, id, status, version, via), f)| Model {
            provider,
            id,
            status,
            version,
            via,
            files: files(f),
        })
        .collect();
    lock.guardrails = acc
        .guardrails
        .into_iter()
        .map(|((id, name, identifier, version), f)| Guardrail {
            id,
            name,
            identifier,
            version,
            files: files(f),
        })
        .collect();
    lock.settings = acc
        .settings
        .into_iter()
        .map(|((kind, name, value, provider), f)| Setting {
            kind,
            name,
            value,
            provider,
            files: files(f),
        })
        .collect();
    lock.env = acc
        .env
        .into_iter()
        .map(|((name, provider), f)| EnvVar {
            name,
            provider,
            files: files(f),
        })
        .collect();
    lock.tools = acc.tools;
    lock.mcp = acc.mcp;
    lock.prompts = acc.prompts;
    lock.files = acc.files.into_values().collect();
    lock.normalize();
    lock
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_lose_credentials_and_query() {
        assert_eq!(
            sanitize_url("https://u:p@api.example.com/v1?key=x#f"),
            "https://api.example.com/v1"
        );
        assert_eq!(
            sanitize_url("http://localhost:11434"),
            "http://localhost:11434"
        );
    }

    #[test]
    fn mcp_launch_commands() {
        assert_eq!(
            launch_package("npx -y @modelcontextprotocol/server-github@2025.4.8"),
            (
                Some("@modelcontextprotocol/server-github".into()),
                Some("2025.4.8".into())
            )
        );
        assert_eq!(
            launch_package("npx -y mcp-server-x"),
            (Some("mcp-server-x".into()), None)
        );
        assert_eq!(
            launch_package("uvx mcp-server-fetch==2025.1.0"),
            (Some("mcp-server-fetch".into()), Some("2025.1.0".into()))
        );
        assert_eq!(
            launch_package("docker run -i --rm ghcr.io/github/github-mcp-server:v1.2"),
            (
                Some("ghcr.io/github/github-mcp-server".into()),
                Some("v1.2".into())
            )
        );
        assert_eq!(
            launch_package("C:\\tools\\npx.cmd -y pkg@1"),
            (Some("pkg".into()), Some("1".into()))
        );
    }

    #[test]
    fn secrets_in_commands_are_redacted() {
        assert_eq!(
            redact_args("srv --token abc --api-key=sk-1 ghp_123 --verbose"),
            "srv --token <redacted> --api-key=<redacted> <redacted> --verbose"
        );
    }
}
