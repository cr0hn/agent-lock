//! End-to-end test of the known AI config formats on a project with one file of each.

use std::fs;
use std::path::Path;

use assert_cmd::Command;
use toml::Value;

const PROJECT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/config-project");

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

fn rows<'a>(lock: &'a Value, section: &str) -> Vec<&'a Value> {
    lock.get(section)
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_default()
}

fn run(dir: &Path, arg: &str) -> assert_cmd::assert::Assert {
    Command::cargo_bin(env!("CARGO_PKG_NAME"))
        .unwrap()
        .current_dir(dir)
        .arg(arg)
        .assert()
}

#[test]
fn every_known_format_is_recorded_and_no_secret_is_stored() {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(Path::new(PROJECT), dir.path());
    run(dir.path(), "generate").success();
    let text = fs::read_to_string(dir.path().join("ai.lock")).unwrap();
    let lock: Value = toml::from_str(&text).unwrap();

    assert!(
        !text.contains("LITERAL-SECRET"),
        "a secret value reached ai.lock"
    );
    assert!(!text.contains("sk-"), "a key-looking value reached ai.lock");

    let model = |id: &str| {
        rows(&lock, "model")
            .into_iter()
            .find(|m| field(m, "id") == id)
            .unwrap_or_else(|| panic!("model {id} missing:\n{text}"))
    };
    for (id, provider, status) in [
        ("chatgpt-v-2", "azure", "alias"),
        ("gpt-4o-2024-08-06", "openai", "pinned"),
        ("claude-sonnet-4-5-20250929", "anthropic", "pinned"),
        ("gpt-4o", "openai", "alias"),
        ("gpt-4", "openai", "alias"),
        ("mycorp-finetune", "ollama", "alias"),
        ("sonnet", "unknown", "alias"),
        ("my-gpt-4-deployment", "azure", "alias"),
        ("claude-opus-4-1-20250805", "anthropic", "pinned"),
        ("gpt-5-codex", "openai", "alias"),
    ] {
        let m = model(id);
        assert_eq!(field(m, "provider"), provider, "{id}");
        assert_eq!(field(m, "status"), status, "{id}");
    }

    let settings = rows(&lock, "setting");
    let has = |kind: &str, name: &str, value: &str| {
        settings.iter().any(|s| {
            field(s, "kind") == kind && field(s, "name") == name && field(s, "value") == value
        })
    };
    assert!(has("api-version", "api_version", "2023-05-15"));
    assert!(has("api-version", "api_version", "2024-02-01"));
    assert!(has("endpoint", "base_url", "https://proxy.example.com/v1"));
    assert!(has("parameter", "max_tokens", "2000"));
    assert!(has("parameter", "temperature", "0.9"));
    assert!(has("parameter", "temperature", "0.7"));
    assert!(has("parameter", "reasoning_effort", "medium"));

    let env: Vec<&str> = rows(&lock, "env")
        .iter()
        .map(|e| field(e, "name"))
        .collect();
    for n in [
        "OPENAI_API_KEY",
        "LITELLM_MASTER_KEY",
        "ANTHROPIC_API_KEY",
        "AZURE_API_VERSION",
    ] {
        assert!(env.contains(&n), "env {n} missing: {env:?}");
    }

    let mcp = rows(&lock, "mcp");
    let server = |n: &str| {
        mcp.iter()
            .find(|m| field(m, "name") == n)
            .unwrap_or_else(|| panic!("mcp {n} missing:\n{text}"))
    };
    assert_eq!(field(server("DevServer"), "version"), "2.0.1");
    assert_eq!(field(server("docs"), "version"), "1.2.3");
    assert_eq!(field(server("web"), "url"), "https://mcp.example.com/mcp");
    assert_eq!(field(server("filesystem"), "transport"), "stdio");

    let files = rows(&lock, "file");
    for path in [
        "litellm/litellm_config.yaml",
        "crew/config/agents.yaml",
        "langgraph.json",
        "promptfooconfig.yaml",
        ".continue/config.yaml",
        ".aider.conf.yml",
        "OAI_CONFIG_LIST",
        ".claude/settings.json",
        ".codex/config.toml",
        "goose/config.yaml",
    ] {
        let f = files
            .iter()
            .find(|f| field(f, "path") == path)
            .unwrap_or_else(|| panic!("file {path} not hashed"));
        assert_eq!(field(f, "kind"), "agent-config", "{path}");
        assert_eq!(field(f, "sha256").len(), 64, "{path}");
    }

    // The lock is deterministic and verifies against the same tree.
    run(dir.path(), "verify").success();
}

#[test]
fn generic_config_yaml_is_read_only_when_it_is_a_litellm_proxy_config() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("config.yaml"),
        "model_list:\n  - model_name: a\n    litellm_params:\n      model: openai/gpt-4o\n",
    )
    .unwrap();
    fs::create_dir(dir.path().join("app")).unwrap();
    fs::write(
        dir.path().join("app/config.yaml"),
        "model: gpt-4o\nport: 80\n",
    )
    .unwrap();
    run(dir.path(), "generate").success();
    let lock: Value =
        toml::from_str(&fs::read_to_string(dir.path().join("ai.lock")).unwrap()).unwrap();
    let paths: Vec<&str> = rows(&lock, "file")
        .iter()
        .map(|f| field(f, "path"))
        .collect();
    assert_eq!(paths, ["config.yaml"]);
    assert_eq!(rows(&lock, "model").len(), 1);
}
