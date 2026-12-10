//! End-to-end tests of the `agent-lock` binary.

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use predicates::prelude::PredicateBooleanExt as _;
use predicates::str::contains;
use serde_json::{Value, json};
use tempfile::TempDir;

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/soporte");

/// Copy of the fixture project in a temp dir, removed on drop.
struct Project {
    dir: TempDir,
}

impl Project {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        copy_dir(Path::new(FIXTURE), dir.path());
        Self { dir }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn cmd(&self) -> Command {
        let mut c = Command::cargo_bin("agent-lock").unwrap();
        c.current_dir(self.dir.path());
        c
    }

    fn write_manifest(&self, name: &str, v: &Value) {
        fs::write(self.path(name), serde_json::to_vec_pretty(v).unwrap()).unwrap();
    }

    fn manifest(&self) -> Value {
        serde_json::from_slice(&fs::read(self.path("manifest.json")).unwrap()).unwrap()
    }

    fn generate(&self, manifest: &str) {
        self.cmd()
            .args(["generate", "-m", manifest])
            .assert()
            .success();
    }

    fn lock_bytes(&self) -> Vec<u8> {
        fs::read(self.path("agent.lock.json")).unwrap()
    }
}

fn copy_dir(from: &Path, to: &Path) {
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            fs::create_dir_all(&dest).unwrap();
            copy_dir(&e.path(), &dest);
        } else {
            fs::copy(e.path(), dest).unwrap();
        }
    }
}

type Mutation = Box<dyn Fn(&mut Value)>;

fn agent(manifest: &mut Value) -> &mut Value {
    &mut manifest["agents"][0]
}

#[test]
fn full_review_cycle_generate_verify_change_regenerate() {
    let p = Project::new();
    p.generate("manifest.json");
    p.cmd()
        .args(["verify", "-m", "manifest.json"])
        .assert()
        .code(0)
        .stdout(contains("matches the current configuration"));

    let before = p.lock_bytes();
    let mtime = fs::metadata(p.path("agent.lock.json"))
        .unwrap()
        .modified()
        .unwrap();
    p.cmd()
        .args(["verify", "-m", "manifest.changed.json"])
        .assert()
        .code(1)
        .stdout(contains("Agent: soporte"))
        .stdout(contains("Tool: crear_ticket"))
        .stdout(contains(
            "input: `prioridad` changed from optional to required",
        ))
        .stdout(contains("Guardrail: aprobacion_escrituras"))
        .stdout(contains("version: \"v2\" -> \"v3\""))
        .stdout(contains("MCP tickets: no catalog snapshot supplied"));
    assert_eq!(p.lock_bytes(), before, "verify must never modify the lock");
    assert_eq!(
        fs::metadata(p.path("agent.lock.json"))
            .unwrap()
            .modified()
            .unwrap(),
        mtime
    );

    p.generate("manifest.changed.json");
    p.cmd()
        .args(["verify", "-m", "manifest.changed.json"])
        .assert()
        .code(0);
}

#[test]
fn diff_between_two_locks_needs_no_manifest() {
    let p = Project::new();
    p.cmd()
        .args(["generate", "-m", "manifest.json", "-l", "base.lock.json"])
        .assert()
        .success();
    p.cmd()
        .args([
            "generate",
            "-m",
            "manifest.changed.json",
            "-l",
            "head.lock.json",
        ])
        .assert()
        .success();
    // Remove every input file: comparing locks must only read the two locks.
    for f in [
        "manifest.json",
        "manifest.changed.json",
        "prompts",
        "skills",
        "mcp",
    ] {
        let path = p.path(f);
        if path.is_dir() {
            fs::remove_dir_all(path).unwrap();
        } else {
            fs::remove_file(path).unwrap();
        }
    }
    let out = p
        .cmd()
        .args([
            "diff",
            "base.lock.json",
            "head.lock.json",
            "--format",
            "json",
        ])
        .assert()
        .code(0)
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&out).unwrap();
    let changes = report["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0]["component"], "tools");
    assert_eq!(changes[0]["item"], "crear_ticket");
    assert_eq!(changes[0]["field"], "input_schema");
    assert_eq!(changes[1]["component"], "guardrails");
    assert_eq!(report["notes"][0]["item"], "tickets");
}

#[test]
fn output_is_deterministic_regardless_of_input_order() {
    let p = Project::new();
    p.generate("manifest.json");
    let first = p.lock_bytes();

    let mut m = p.manifest();
    let a = agent(&mut m);
    a["tools"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "a_tool", "input_schema": {"type": "object"}}));
    a["mcp"].as_array_mut().unwrap().reverse();
    a["tools"].as_array_mut().unwrap().reverse();
    p.write_manifest("shuffled.json", &m);
    p.cmd()
        .args(["generate", "-m", "shuffled.json", "-l", "x.lock.json"])
        .assert()
        .success();
    m = p.manifest();
    agent(&mut m)["tools"]
        .as_array_mut()
        .unwrap()
        .push(json!({"input_schema": {"type": "object"}, "id": "a_tool"}));
    p.write_manifest("ordered.json", &m);
    p.cmd()
        .args(["generate", "-m", "ordered.json", "-l", "y.lock.json"])
        .assert()
        .success();
    assert_eq!(
        fs::read(p.path("x.lock.json")).unwrap(),
        fs::read(p.path("y.lock.json")).unwrap()
    );

    p.cmd()
        .args(["generate", "-m", "manifest.json"])
        .assert()
        .stdout(contains("unchanged"));
    assert_eq!(p.lock_bytes(), first);
    let text = String::from_utf8(first).unwrap();
    assert!(text.ends_with("}\n"));
    assert!(
        !text.contains(p.dir.path().to_str().unwrap()),
        "no absolute paths in the lock"
    );
}

#[test]
fn ordered_collections_keep_their_order() {
    let p = Project::new();
    let mut m = p.manifest();
    agent(&mut m)["guardrails"] =
        json!([{"id": "z_first", "version": "1"}, {"id": "a_second", "version": "1"}]);
    p.write_manifest("m.json", &m);
    p.generate("m.json");
    let lock: Value = serde_json::from_slice(&p.lock_bytes()).unwrap();
    assert_eq!(lock["agents"]["soporte"]["guardrails"][0]["id"], "z_first");

    agent(&mut m)["guardrails"] =
        json!([{"id": "a_second", "version": "1"}, {"id": "z_first", "version": "1"}]);
    p.write_manifest("m.json", &m);
    p.cmd()
        .args(["verify", "-m", "m.json"])
        .assert()
        .code(1)
        .stdout(contains(
            "order changed: [z_first, a_second] -> [a_second, z_first]",
        ));
}

#[test]
fn multiple_agents_from_multiple_manifests_and_stdin() {
    let p = Project::new();
    p.write_manifest(
        "other.json",
        &json!({"manifest_version": 1, "agents": [
            {"id": "ventas", "model": {"provider": "anthropic", "id": "claude-sonnet-5-5", "mutable": true},
             "prompts": [], "skills": [], "tools": [], "mcp": [], "guardrails": [], "permissions": []}
        ]}),
    );
    let other = fs::read(p.path("other.json")).unwrap();
    p.cmd()
        .args(["generate", "-m", "manifest.json", "-m", "-"])
        .write_stdin(other)
        .assert()
        .success()
        .stdout(contains("2 agent(s)"));
    p.cmd()
        .args(["verify", "-m", "other.json", "-m", "manifest.json"])
        .assert()
        .code(0);
    p.cmd()
        .args(["verify", "-m", "manifest.json"])
        .assert()
        .code(1)
        .stdout(contains("Agent: ventas"))
        .stdout(contains("agent removed"));
    p.cmd()
        .args(["verify", "-m", "other.json", "-m", "other.json"])
        .assert()
        .code(2)
        .stderr(contains("duplicate agent id `ventas`"));
}

#[test]
#[allow(clippy::too_many_lines)] // one table of cases
fn invalid_inputs_exit_2_with_a_useful_message() {
    let p = Project::new();
    p.generate("manifest.json");
    let base = p.manifest();
    let cases: Vec<(Mutation, &str)> = vec![
        (
            Box::new(|m| m["manifest_version"] = json!(2)),
            "unsupported manifest_version 2",
        ),
        (
            Box::new(|m| agent(m)["mcp"][1]["headers"] = json!({"Authorization": "x"})),
            "unknown field `headers`",
        ),
        (
            Box::new(|m| {
                agent(m)["tools"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id": "crear_ticket", "input_schema": {}}));
            }),
            "duplicate id `crear_ticket`",
        ),
        (
            Box::new(|m| agent(m)["prompts"][0]["path"] = json!("/etc/passwd")),
            "must be relative",
        ),
        (
            Box::new(|m| agent(m)["model"]["options"]["api_key"] = json!("sk-x")),
            "looks like a credential",
        ),
        (
            Box::new(|m| {
                agent(m)["guardrails"][0]["config"]["nested"] = json!({"client-secret": "x"});
            }),
            "looks like a credential",
        ),
        (
            Box::new(|m| agent(m)["mcp"][1]["server"] = json!("https://user:pw@host/mcp")),
            "must not embed credentials",
        ),
        (
            Box::new(|m| agent(m)["tools"][0]["input_schema"] = json!("string")),
            "must be an object or a boolean",
        ),
        (
            Box::new(|m| agent(m)["tools"][0]["unresolved"] = json!("plugins")),
            "cannot be combined",
        ),
        (
            Box::new(|m| agent(m)["prompts"][0]["sha256"] = json!("abc")),
            "give only one of",
        ),
        (
            Box::new(|m| agent(m)["unresolved"] = json!({"tools": "x"})),
            "both given and listed",
        ),
        (
            Box::new(|m| agent(m)["skills"][0]["path"] = json!("missing-dir")),
            "skill `triage`",
        ),
        (
            Box::new(|m| {
                agent(m)["guardrails"][0]["config"]["servers"] = json!([{"token": "sk-abc"}]);
            }),
            "looks like a credential",
        ),
        (
            Box::new(|m| agent(m)["mcp"][1]["server"] = json!("https://h/mcp?api_key=sk-live-1")),
            "looks like a credential",
        ),
        (
            Box::new(|m| agent(m)["mcp"][0]["server"] = json!("npx srv --token sk-live-2")),
            "looks like a credential",
        ),
        (
            Box::new(|m| agent(m)["prompts"][0]["path"] = json!("../outside.txt")),
            "stay inside it",
        ),
    ];
    for (i, (mutate, expected)) in cases.iter().enumerate() {
        let mut m = base.clone();
        mutate(&mut m);
        let name = format!("bad{i}.json");
        p.write_manifest(&name, &m);
        p.cmd()
            .args(["verify", "-m", &name])
            .assert()
            .code(2)
            .stderr(contains(*expected));
        p.cmd()
            .args(["generate", "-m", &name, "-l", "never.json"])
            .assert()
            .code(2);
        assert!(
            !p.path("never.json").exists(),
            "generate must validate before writing"
        );
    }
    fs::write(p.path("broken.json"), "{not json").unwrap();
    p.cmd()
        .args(["verify", "-m", "broken.json"])
        .assert()
        .code(2);
    p.cmd()
        .args(["verify", "-m", "manifest.json", "-l", "missing.lock.json"])
        .assert()
        .code(2);
    fs::write(
        p.path("bad.lock.json"),
        r#"{"lock_version": 1, "agents": {}, "extra": 1}"#,
    )
    .unwrap();
    p.cmd()
        .args(["verify", "-m", "manifest.json", "-l", "bad.lock.json"])
        .assert()
        .code(2);
    p.cmd().args(["diff"]).assert().code(2);
}

#[test]
fn unresolved_is_distinct_from_empty() {
    let p = Project::new();
    let mut m = p.manifest();
    let a = agent(&mut m);
    a.as_object_mut().unwrap().remove("permissions");
    a["unresolved"] = json!({"skills": "loaded per tenant at runtime"});
    a.as_object_mut().unwrap().remove("skills");
    a["tools"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "plugin_tool", "unresolved": "registered by a plugin"}));
    p.write_manifest("m.json", &m);
    p.generate("m.json");
    p.cmd()
        .args(["audit"])
        .assert()
        .code(0)
        .stdout(contains("unresolved  Permission"))
        .stdout(contains("not provided by the exporter"))
        .stdout(contains("loaded per tenant at runtime"))
        .stdout(contains("registered by a plugin"));
    p.cmd()
        .args(["audit", "--require-complete", "tools"])
        .assert()
        .code(2)
        .stderr(contains("plugin_tool"));

    agent(&mut m)["permissions"] = json!([]);
    p.write_manifest("m2.json", &m);
    p.cmd()
        .args(["verify", "-m", "m2.json"])
        .assert()
        .code(1)
        .stdout(contains(
            "Permission: now captured (was unresolved: not provided by the exporter)",
        ));
}

#[test]
fn mcp_snapshot_changes_and_missing_snapshots() {
    let p = Project::new();
    p.generate("manifest.json");
    p.cmd()
        .args(["audit"])
        .assert()
        .stdout(contains("connection only, no catalog snapshot"))
        .stdout(contains("catalog snapshot with 1 tool(s)"));
    p.cmd()
        .args(["verify", "-m", "manifest.json", "--require-complete", "mcp"])
        .assert()
        .code(2);
    p.cmd()
        .args([
            "verify",
            "-m",
            "manifest.json",
            "--require-complete",
            "tools,prompts,skills",
        ])
        .assert()
        .code(0);

    let path = p.path("mcp/docs.catalog.json");
    let mut cat: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    cat["tools"][0]["description"] = json!("Search docs and changelogs.");
    cat["tools"][0]["inputSchema"]["properties"]["limit"] = json!({"type": "integer"});
    cat["tools"][0]["annotations"]["readOnlyHint"] = json!(false);
    fs::write(&path, serde_json::to_vec(&cat).unwrap()).unwrap();
    p.cmd()
        .args(["verify", "-m", "manifest.json"])
        .assert()
        .code(1)
        .stdout(contains("MCP: docs"))
        .stdout(contains("catalog tool `search_docs` description: \"Search the product documentation.\" -> \"Search docs and changelogs.\""))
        .stdout(contains("catalog tool `search_docs` input: `limit` added (optional)"))
        .stdout(contains("catalog tool `search_docs` annotations.readOnlyHint: true -> false"));
}

#[test]
fn secrets_and_prompt_text_stay_out_of_the_lock() {
    let p = Project::new();
    let mut m = p.manifest();
    agent(&mut m)["prompts"] = json!([{"id": "inline", "text": "Hello {user_name}, I am a SECRET-PROMPT-TEXT", "template": true}]);
    p.write_manifest("m.json", &m);
    p.cmd()
        .args(["generate", "-m", "m.json"])
        .env("OPENAI_API_KEY", "sk-ENV-SECRET-123")
        .env("AWS_SECRET_ACCESS_KEY", "aws-ENV-SECRET-456")
        .assert()
        .success();
    let lock = String::from_utf8(p.lock_bytes()).unwrap();
    for secret in [
        "sk-ENV-SECRET-123",
        "aws-ENV-SECRET-456",
        "SECRET-PROMPT-TEXT",
        "user_name",
    ] {
        assert!(!lock.contains(secret), "{secret} leaked into the lock");
    }
    assert!(lock.contains("\"template\": true"));
}

#[test]
fn skill_file_change_names_the_file() {
    let p = Project::new();
    p.generate("manifest.json");
    fs::write(
        p.path("skills/triage/references/levels.md"),
        "P1 = outage\n",
    )
    .unwrap();
    fs::write(p.path("skills/triage/.DS_Store"), "ignored").unwrap();
    p.cmd()
        .args(["verify", "-m", "manifest.json"])
        .assert()
        .code(1)
        .stdout(contains("Skill: triage"))
        .stdout(contains("files.references/levels.md"))
        .stdout(contains(".DS_Store").not());
}

#[test]
fn published_schemas_match_the_code() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas");
    for (file, doc) in [
        ("manifest.v1.schema.json", "manifest"),
        ("lock.v1.schema.json", "lock"),
    ] {
        let out = Command::cargo_bin("agent-lock")
            .unwrap()
            .args(["schema", doc])
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let expected = fs::read(root.join(file)).unwrap_or_default();
        assert!(
            out == expected,
            "schemas/{file} is stale; run `cargo run -q -- schema {doc} > schemas/{file}`"
        );
    }
}

#[test]
fn required_names_without_properties_are_a_change() {
    let p = Project::new();
    let mut m = p.manifest();
    agent(&mut m)["tools"][0]["input_schema"] =
        json!({"type": "object", "additionalProperties": true});
    p.write_manifest("m.json", &m);
    p.generate("m.json");
    agent(&mut m)["tools"][0]["input_schema"]["required"] = json!(["q"]);
    p.write_manifest("m.json", &m);
    p.cmd()
        .args(["verify", "-m", "m.json"])
        .assert()
        .code(1)
        .stdout(contains("input: `q` changed from optional to required"));
}

#[test]
fn equivalent_numbers_and_paths_produce_the_same_lock() {
    let p = Project::new();
    p.generate("manifest.json");
    let mut m = p.manifest();
    agent(&mut m)["model"]["options"]["temperature"] = json!(0.0);
    agent(&mut m)["prompts"][0]["path"] = json!("./prompts//system.md");
    agent(&mut m)["skills"][0]["path"] = json!("skills/triage/");
    p.write_manifest("m.json", &m);
    p.cmd().args(["verify", "-m", "m.json"]).assert().code(0);
}

#[test]
fn closed_stdout_keeps_the_exit_code() {
    let p = Project::new();
    p.generate("manifest.json");
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader); // every write to stdout now fails with a broken pipe
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_agent-lock"))
        .current_dir(p.dir.path())
        .arg("audit")
        .stdout(writer)
        .status()
        .unwrap();
    assert_eq!(
        status.code(),
        Some(0),
        "a closed pipe must not panic (exit 101)"
    );
}

#[cfg(unix)]
#[test]
fn lock_permissions_are_kept_and_new_locks_are_readable() {
    use std::os::unix::fs::PermissionsExt as _;
    let p = Project::new();
    p.generate("manifest.json");
    let mode = |f: &str| fs::metadata(p.path(f)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode("agent.lock.json"), 0o644);
    fs::set_permissions(p.path("agent.lock.json"), fs::Permissions::from_mode(0o664)).unwrap();
    p.generate("manifest.changed.json");
    assert_eq!(mode("agent.lock.json"), 0o664);
}

#[cfg(unix)]
#[test]
fn special_files_in_a_skill_are_rejected_not_read() {
    let p = Project::new();
    let fifo = p.path("skills/triage/pipe");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    p.cmd()
        .args(["generate", "-m", "manifest.json"])
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .code(2)
        .stderr(contains("unsupported file type"));
}
