//! Reads package manifests and lockfiles of Python and npm projects.
//! TOML and JSON go through their parsers; `pnpm-lock.yaml`, `yarn.lock` and `bun.lock`
//! are read line by line because only name and version are needed.

use serde_json::Value;

use crate::rules::Ecosystem;

/// One package mention.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageRef {
    /// Ecosystem.
    pub ecosystem: Ecosystem,
    /// Package name as written.
    pub name: String,
    /// Declared requirement (`>=1.2`, `^1.2.0`), from manifests.
    pub declared: Option<String>,
    /// Resolved exact version, from lockfiles (or `==` pins).
    pub resolved: Option<String>,
}

/// Whether `file_name` is a manifest or lockfile this module reads.
#[must_use]
pub fn is_package_file(file_name: &str) -> bool {
    matches!(
        file_name,
        "pyproject.toml"
            | "uv.lock"
            | "poetry.lock"
            | "pdm.lock"
            | "Pipfile.lock"
            | "package.json"
            | "package-lock.json"
            | "npm-shrinkwrap.json"
            | "pnpm-lock.yaml"
            | "yarn.lock"
            | "bun.lock"
    ) || file_name.starts_with("requirements") && file_name.ends_with(".txt")
}

/// Parses a package file. Unparseable content yields nothing (the scan goes on).
#[must_use]
pub fn parse(file_name: &str, text: &str) -> Vec<PackageRef> {
    match file_name {
        "pyproject.toml" => pyproject(text),
        "uv.lock" | "poetry.lock" | "pdm.lock" => toml_lock(text),
        "Pipfile.lock" => pipfile_lock(text),
        "package.json" => package_json(text),
        "package-lock.json" | "npm-shrinkwrap.json" => package_lock(text),
        "pnpm-lock.yaml" => pnpm_lock(text),
        "yarn.lock" => yarn_lock(text),
        "bun.lock" => bun_lock(text),
        _ => requirements(text),
    }
}

fn pypi(name: &str, declared: Option<String>, resolved: Option<String>) -> PackageRef {
    PackageRef {
        ecosystem: Ecosystem::Pypi,
        name: name.to_owned(),
        declared: declared.map(|v| strip_url_secrets(&v)),
        resolved: resolved.map(|v| strip_url_secrets(&v)),
    }
}

fn npm(name: &str, declared: Option<String>, resolved: Option<String>) -> PackageRef {
    PackageRef {
        ecosystem: Ecosystem::Npm,
        name: name.to_owned(),
        declared: declared.map(|v| strip_url_secrets(&v)),
        resolved: resolved.map(|v| strip_url_secrets(&v)),
    }
}

/// Splits a PEP 508 requirement into name and specifier (markers and extras dropped).
fn pep508(req: &str) -> Option<(String, Option<String>)> {
    let req = req.split(';').next()?.trim();
    let end = req
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(req.len());
    let name = &req[..end];
    if name.is_empty() {
        return None;
    }
    let mut rest = req[end..].trim();
    if rest.starts_with('[') {
        rest = rest.split_once(']').map_or("", |(_, r)| r).trim();
    }
    let spec = rest.trim_start_matches('(').trim_end_matches(')').trim();
    Some((
        name.to_owned(),
        (!spec.is_empty()).then(|| strip_url_secrets(spec).replace(' ', "")),
    ))
}

/// Drops userinfo, query and fragment from every URL word of a spec, so credentials
/// in direct references (`git+https://TOKEN@host/r`, `pkg @ https://u:pw@host/a.whl`) never reach the lock.
fn strip_url_secrets(spec: &str) -> String {
    spec.split(' ')
        .map(|word| {
            let Some((scheme, rest)) = word.split_once("://") else {
                return word.to_owned();
            };
            // Userinfo first: a password may contain `#` or `?`.
            let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            let host = authority.rsplit('@').next().unwrap_or(authority);
            let tail = format!("{host}{path}");
            let clean = tail.split(['?', '#']).next().unwrap_or_default();
            format!("{scheme}://{clean}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn pinned_version(spec: Option<&String>) -> Option<String> {
    spec.and_then(|s| s.strip_prefix("=="))
        .filter(|v| !v.contains([',', '*']))
        .map(str::to_owned)
}

fn requirements(text: &str) -> Vec<PackageRef> {
    // Join `\` continuations (pip-compile `--hash` lines), then drop options and comments.
    let mut lines: Vec<String> = Vec::new();
    let mut open = false;
    for raw in text.lines() {
        let cont = raw.trim_end().strip_suffix('\\');
        let piece = cont.unwrap_or(raw);
        match lines.last_mut() {
            Some(last) if open => {
                last.push(' ');
                last.push_str(piece);
            }
            _ => lines.push(piece.to_owned()),
        }
        open = cont.is_some();
    }
    lines
        .iter()
        .map(|l| {
            let l = l.split(" #").next().unwrap_or_default();
            l.split(" --").next().unwrap_or_default().trim()
        })
        .filter(|l| !l.is_empty() && !l.starts_with(['#', '-']))
        .filter_map(pep508)
        .map(|(name, spec)| {
            let resolved = pinned_version(spec.as_ref());
            pypi(&name, spec, resolved)
        })
        .collect()
}

fn pyproject(text: &str) -> Vec<PackageRef> {
    let Ok(doc) = toml::from_str::<toml::Value>(text) else {
        return vec![];
    };
    let mut out = Vec::new();
    let mut pep = |v: Option<&toml::Value>| {
        for req in v.and_then(toml::Value::as_array).into_iter().flatten() {
            if let Some((name, spec)) = req.as_str().and_then(pep508) {
                out.push(pypi(&name, spec, None));
            }
        }
    };
    let project = doc.get("project");
    pep(project.and_then(|p| p.get("dependencies")));
    for table in [
        project.and_then(|p| p.get("optional-dependencies")),
        doc.get("dependency-groups"),
    ] {
        for group in table
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(|t| t.values())
        {
            pep(Some(group));
        }
    }
    let poetry = doc.get("tool").and_then(|t| t.get("poetry"));
    let mut tables = vec![poetry.and_then(|p| p.get("dependencies"))];
    if let Some(groups) = poetry
        .and_then(|p| p.get("group"))
        .and_then(toml::Value::as_table)
    {
        tables.extend(groups.values().map(|g| g.get("dependencies")));
    }
    for t in tables
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
    {
        for (name, spec) in t {
            if name == "python" {
                continue;
            }
            let spec = spec
                .as_str()
                .or_else(|| spec.get("version").and_then(toml::Value::as_str))
                .map(str::to_owned);
            out.push(pypi(name, spec, None));
        }
    }
    out
}

fn toml_lock(text: &str) -> Vec<PackageRef> {
    let Ok(doc) = toml::from_str::<toml::Value>(text) else {
        return vec![];
    };
    doc.get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let name = p.get("name")?.as_str()?;
            let version = p.get("version")?.as_str()?;
            Some(pypi(name, None, Some(version.to_owned())))
        })
        .collect()
}

fn pipfile_lock(text: &str) -> Vec<PackageRef> {
    let Ok(doc) = serde_json::from_str::<Value>(text) else {
        return vec![];
    };
    ["default", "develop"]
        .iter()
        .filter_map(|k| doc.get(*k)?.as_object())
        .flatten()
        .filter_map(|(name, v)| {
            let version = v.get("version")?.as_str()?.trim_start_matches("==");
            Some(pypi(name, None, Some(version.to_owned())))
        })
        .collect()
}

fn package_json(text: &str) -> Vec<PackageRef> {
    let Ok(doc) = serde_json::from_str::<Value>(text) else {
        return vec![];
    };
    [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ]
    .iter()
    .filter_map(|k| doc.get(*k)?.as_object())
    .flatten()
    .filter_map(|(name, spec)| Some(npm(name, Some(strip_url_secrets(spec.as_str()?)), None)))
    .collect()
}

fn package_lock(text: &str) -> Vec<PackageRef> {
    let Ok(doc) = serde_json::from_str::<Value>(text) else {
        return vec![];
    };
    let mut out = Vec::new();
    // lockfileVersion 2 and 3.
    for (path, v) in doc
        .get("packages")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let Some((_, name)) = path.rsplit_once("node_modules/") else {
            continue;
        };
        if let Some(version) = v.get("version").and_then(Value::as_str) {
            out.push(npm(name, None, Some(version.to_owned())));
        }
    }
    // lockfileVersion 1.
    if out.is_empty() {
        for (name, v) in doc
            .get("dependencies")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            if let Some(version) = v.get("version").and_then(Value::as_str) {
                out.push(npm(name, None, Some(version.to_owned())));
            }
        }
    }
    out
}

/// Splits `name@version` where the name may be scoped (`@scope/name@1.0.0`).
fn split_at_version(s: &str) -> Option<(&str, &str)> {
    let at = s[1..].find('@')? + 1;
    Some((&s[..at], &s[at + 1..]))
}

fn pnpm_lock(text: &str) -> Vec<PackageRef> {
    let mut out = Vec::new();
    let mut in_packages = false;
    for line in text.lines() {
        if !line.starts_with(' ') && !line.is_empty() {
            in_packages = line.trim_end() == "packages:";
            continue;
        }
        let Some(entry) = line.strip_prefix("  ") else {
            continue;
        };
        if !in_packages || entry.starts_with(' ') {
            continue;
        }
        let key = entry
            .trim_end()
            .trim_end_matches(':')
            .trim_matches(['\'', '"']);
        let key = key.strip_prefix('/').unwrap_or(key);
        if let Some((name, version)) = split_at_version(key) {
            let version = version.split('(').next().unwrap_or(version);
            out.push(npm(name, None, Some(version.to_owned())));
        }
    }
    out
}

fn yarn_lock(text: &str) -> Vec<PackageRef> {
    let mut out = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for line in text.lines() {
        if !line.starts_with(' ') && line.ends_with(':') && !line.starts_with('#') {
            names = line
                .trim_end_matches(':')
                .split(", ")
                .filter_map(|spec| {
                    let spec = spec.trim_matches('"');
                    split_at_version(spec).map(|(n, _)| n.to_owned())
                })
                .collect();
            names.dedup();
            continue;
        }
        let t = line.trim();
        let version = t
            .strip_prefix("version ")
            .or_else(|| t.strip_prefix("version: "))
            .map(|v| v.trim_matches('"'));
        if let Some(v) = version {
            for n in names.drain(..) {
                out.push(npm(&n, None, Some(v.to_owned())));
            }
        }
    }
    out
}

fn bun_lock(text: &str) -> Vec<PackageRef> {
    // Entries look like: "name": ["name@1.2.3", ...]
    let re =
        regex::Regex::new(r#""((?:@[^"/]+/)?[^"@]+)":\s*\[\s*"((?:@[^"/]+/)?[^"@]+)@([^"]+)""#)
            .expect("valid regex");
    re.captures_iter(text)
        .filter(|c| c[1] == c[2])
        .map(|c| npm(&c[2], None, Some(c[3].to_owned())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(file: &str, text: &str, name: &str) -> PackageRef {
        parse(file, text)
            .into_iter()
            .find(|p| p.name == name)
            .unwrap_or_else(|| panic!("{name} not found in {file}"))
    }

    #[test]
    fn python_formats() {
        let r = one(
            "requirements.txt",
            "# c\nanthropic==0.42.0 # pinned\nopenai[voice] >= 1.0 ; python_version>'3'\n-r other.txt\n",
            "anthropic",
        );
        assert_eq!(r.resolved.as_deref(), Some("0.42.0"));
        let r = one(
            "requirements-dev.txt",
            "openai[voice] >= 1.0 ; python_version>'3'\n",
            "openai",
        );
        assert_eq!(r.declared.as_deref(), Some(">=1.0"));
        assert_eq!(r.resolved, None);
        let py = "[project]\ndependencies = [\"pydantic-ai-slim[openai]==2.80.0\"]\n[tool.poetry.dependencies]\npython = \"^3.12\"\nlangchain = {version = \"^1.0\"}\n";
        assert_eq!(
            one("pyproject.toml", py, "pydantic-ai-slim")
                .declared
                .as_deref(),
            Some("==2.80.0")
        );
        assert_eq!(
            one("pyproject.toml", py, "langchain").declared.as_deref(),
            Some("^1.0")
        );
        let uv = "version = 1\n[[package]]\nname = \"anthropic\"\nversion = \"0.42.0\"\n";
        assert_eq!(
            one("uv.lock", uv, "anthropic").resolved.as_deref(),
            Some("0.42.0")
        );
        let pip = r#"{"default": {"openai": {"version": "==1.2.3"}}, "develop": {}}"#;
        assert_eq!(
            one("Pipfile.lock", pip, "openai").resolved.as_deref(),
            Some("1.2.3")
        );
    }

    #[test]
    fn requirements_hashes_and_options() {
        let txt = "--index-url https://u:SECRET@pypi.example/simple\n-r base.txt\n-c c.txt\n-e .\n\
openai==1.2.3 \\\n    --hash=sha256:aa \\\n    --hash=sha256:bb\n\
httpx==0.27.0 ; python_version > '3' # why\nrequests>=2\n";
        let pk = parse("requirements.txt", txt);
        let names: Vec<_> = pk.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["openai", "httpx", "requests"]);
        assert_eq!(pk[0].declared.as_deref(), Some("==1.2.3"));
        assert_eq!(pk[0].resolved.as_deref(), Some("1.2.3"));
        assert_eq!(pk[1].resolved.as_deref(), Some("0.27.0"));
        assert_eq!(pk[2].resolved, None);
    }

    #[test]
    fn url_credentials_are_stripped() {
        let r = one(
            "requirements.txt",
            "anthropic @ https://user:SECRET@host.io/a.whl?token=Q#sha256=ab\n",
            "anthropic",
        );
        assert_eq!(r.declared.as_deref(), Some("@https://host.io/a.whl"));
        let r = one(
            "requirements.txt",
            "pkg @ git+ssh://git@github.com/o/r.git@v1\n",
            "pkg",
        );
        assert_eq!(
            r.declared.as_deref(),
            Some("@git+ssh://github.com/o/r.git@v1")
        );
        let pj = r#"{"dependencies": {"x": "git+https://TOKEN@github.com/o/r#semver:^1", "y": "^1.0.0"}}"#;
        assert_eq!(
            one("package.json", pj, "x").declared.as_deref(),
            Some("git+https://github.com/o/r")
        );
        assert_eq!(
            one("package.json", pj, "y").declared.as_deref(),
            Some("^1.0.0")
        );
    }

    #[test]
    fn npm_formats() {
        let pj =
            r#"{"dependencies": {"ai": "^7.1.4"}, "devDependencies": {"@ai-sdk/openai": "4.0.1"}}"#;
        assert_eq!(
            one("package.json", pj, "ai").declared.as_deref(),
            Some("^7.1.4")
        );
        let pl = r#"{"lockfileVersion": 3, "packages": {"": {}, "node_modules/@ai-sdk/openai": {"version": "4.0.133"}, "node_modules/x/node_modules/ai": {"version": "7.1.4"}}}"#;
        assert_eq!(
            one("package-lock.json", pl, "@ai-sdk/openai")
                .resolved
                .as_deref(),
            Some("4.0.133")
        );
        assert_eq!(
            one("package-lock.json", pl, "ai").resolved.as_deref(),
            Some("7.1.4")
        );
        let pnpm = "lockfileVersion: '9.0'\n\npackages:\n\n  '@ai-sdk/openai@4.0.133':\n    resolution: {integrity: x}\n\n  ai@7.1.4(zod@4.6.7):\n    resolution: {}\n\nsnapshots:\n  zod@1.0.0: {}\n";
        assert_eq!(
            one("pnpm-lock.yaml", pnpm, "@ai-sdk/openai")
                .resolved
                .as_deref(),
            Some("4.0.133")
        );
        assert_eq!(
            one("pnpm-lock.yaml", pnpm, "ai").resolved.as_deref(),
            Some("7.1.4")
        );
        assert!(
            parse("pnpm-lock.yaml", pnpm)
                .iter()
                .all(|p| p.name != "zod")
        );
        let yarn1 = "# yarn\n\"@anthropic-ai/sdk@^1.0.0\", \"@anthropic-ai/sdk@^1.1.0\":\n  version \"1.19.0\"\n  resolved \"x\"\n";
        assert_eq!(
            one("yarn.lock", yarn1, "@anthropic-ai/sdk")
                .resolved
                .as_deref(),
            Some("1.19.0")
        );
        let berry = "\"openai@npm:^7.0.0\":\n  version: 7.72.0\n";
        assert_eq!(
            one("yarn.lock", berry, "openai").resolved.as_deref(),
            Some("7.72.0")
        );
        let bun = r#"{"packages": {"openai": ["openai@7.72.0", "", {}, "sha"], "@google/genai": ["@google/genai@3.9.0", ""]}}"#;
        assert_eq!(
            one("bun.lock", bun, "@google/genai").resolved.as_deref(),
            Some("3.9.0")
        );
    }

    #[test]
    fn password_with_hash_or_question_mark_is_stripped() {
        let r = one(
            "requirements.txt",
            "openai @ https://user:pa#ss@host.io/a.whl\n",
            "openai",
        );
        assert_eq!(r.declared.as_deref(), Some("@https://host.io/a.whl"));
        assert_eq!(
            strip_url_secrets("https://u:p?q@host.io/a"),
            "https://host.io/a"
        );
    }

    #[test]
    fn lockfile_versions_are_stripped() {
        let bun =
            r#"{"packages": {"openai": ["openai@git+https://ghp_TOKEN123@github.com/o/r", {}]}}"#;
        assert_eq!(
            one("bun.lock", bun, "openai").resolved.as_deref(),
            Some("git+https://github.com/o/r")
        );
        let v1 = r#"{"dependencies": {"openai": {"version": "git+https://tok:sekret@github.com/o/openai.git#abc"}}}"#;
        assert_eq!(
            one("package-lock.json", v1, "openai").resolved.as_deref(),
            Some("git+https://github.com/o/openai.git")
        );
        let v3 = r#"{"packages": {"node_modules/openai": {"version": "https://u:pw@host/x.tgz"}}}"#;
        assert_eq!(
            one("package-lock.json", v3, "openai").resolved.as_deref(),
            Some("https://host/x.tgz")
        );
        let pnpm = "packages:\n  openai@https://u:pw@host/x.tgz:\n    resolution: {}\n";
        assert_eq!(
            one("pnpm-lock.yaml", pnpm, "openai").resolved.as_deref(),
            Some("https://host/x.tgz")
        );
        let yarn = "\"openai@https://u:pw@host/x.tgz\":\n  version \"https://u:pw@host/x.tgz\"\n";
        assert_eq!(
            one("yarn.lock", yarn, "openai").resolved.as_deref(),
            Some("https://host/x.tgz")
        );
        let uv = "[[package]]\nname = \"openai\"\nversion = \"https://u:pw@host/x.whl\"\n";
        assert_eq!(
            one("uv.lock", uv, "openai").resolved.as_deref(),
            Some("https://host/x.whl")
        );
        let pip = r#"{"default": {"openai": {"version": "==https://u:pw@host/x.whl"}}}"#;
        assert_eq!(
            one("Pipfile.lock", pip, "openai").resolved.as_deref(),
            Some("https://host/x.whl")
        );
    }
}
