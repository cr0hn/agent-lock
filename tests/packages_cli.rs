//! End-to-end tests of package parsing, MCP pinning and BOM export on temp projects.

use std::fs;

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

fn run(dir: &TempDir, args: &[&str]) -> assert_cmd::assert::Assert {
    Command::cargo_bin("ai-lockfile")
        .unwrap()
        .current_dir(dir.path())
        .args(args)
        .assert()
}

#[test]
fn requirements_with_hashes_and_credentials() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("requirements.txt"),
        "--index-url https://u:SECRET@pypi.example/simple\n\
openai==1.2.3 \\\n    --hash=sha256:aa \\\n    --hash=sha256:bb\n\
anthropic @ https://user:SECRET@host.io/a.whl?token=SECRET#sha256=ab\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("app.py"),
        "import openai\nimport anthropic\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{"dependencies": {"openai": "git+https://TOKEN@github.com/o/r"}}"#,
    )
    .unwrap();
    run(&dir, &["generate"]).success();
    let lock = fs::read_to_string(dir.path().join("ai.lock")).unwrap();
    assert!(
        !lock.contains("SECRET") && !lock.contains("TOKEN"),
        "{lock}"
    );
    assert!(lock.contains("openai==1.2.3"), "{lock}");
}

#[test]
fn unpinned_mcp_tag_fails_the_policy() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".mcp.json"),
        r#"{"mcpServers": {"x": {"command": "npx", "args": ["-y", "pkg@next"]}}}"#,
    )
    .unwrap();
    run(&dir, &["generate"]).success();
    run(&dir, &["audit", "--require", "pinned-mcp"]).code(2);

    fs::write(
        dir.path().join(".mcp.json"),
        r#"{"mcpServers": {"x": {"command": "npx", "args": ["-y", "pkg@1.2.3"]}}}"#,
    )
    .unwrap();
    run(&dir, &["generate"]).success();
    run(&dir, &["audit", "--require", "pinned-mcp"]).success();
}

#[test]
fn export_has_unique_bom_refs() {
    let dir = tempfile::tempdir().unwrap();
    let comp = |id: &str| {
        format!(
            "[[component]]\nid = \"{id}\"\nname = \"{id}\"\nkind = \"provider-sdk\"\necosystem = \"pypi\"\nresolved = [\"boto3==1.35.0\"]\n"
        )
    };
    let model = |via: &str| {
        format!(
            "[[model]]\nprovider = \"openai\"\nid = \"gpt-4o\"\nstatus = \"alias\"\nvia = \"{via}\"\nfiles = [\"a.py\"]\n"
        )
    };
    fs::write(
        dir.path().join("ai.lock"),
        format!(
            "version = 1\nrules = \"x\"\n{}{}{}{}",
            comp("a"),
            comp("b"),
            model("openrouter"),
            model("litellm")
        ),
    )
    .unwrap();
    let out = run(&dir, &["export"]).success().get_output().stdout.clone();
    let bom: Value = serde_json::from_slice(&out).unwrap();
    let refs: Vec<&str> = bom["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["bom-ref"].as_str().unwrap())
        .collect();
    let mut sorted = refs.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), refs.len(), "{refs:?}");
    assert_eq!(refs.len(), 3, "{refs:?}");
}

#[test]
fn lockfile_versions_never_leak_credentials() {
    let cases: [(&str, &str); 7] = [
        (
            "bun.lock",
            r#"{"packages": {"openai": ["openai@git+https://ghp_TOKEN123@github.com/o/r", {}]}}"#,
        ),
        (
            "package-lock.json",
            r#"{"lockfileVersion": 1, "dependencies": {"openai": {"version": "git+https://tok:sekret@github.com/o/openai.git#abc"}}}"#,
        ),
        (
            "package-lock.json",
            r#"{"packages": {"node_modules/openai": {"version": "git+https://tok:sekret@github.com/o/openai.git#abc"}}}"#,
        ),
        (
            "pnpm-lock.yaml",
            "packages:\n  openai@https://u:pw@host/x.tgz:\n    resolution: {}\n",
        ),
        (
            "yarn.lock",
            "\"openai@https://u:pw@host/x.tgz\":\n  version \"https://u:pw@host/x.tgz\"\n",
        ),
        (
            "uv.lock",
            "[[package]]\nname = \"openai\"\nversion = \"https://u:pw@host/x.whl\"\n",
        ),
        (
            "requirements.txt",
            "openai @ https://user:pa#ss@host.io/a.whl\n",
        ),
    ];
    for (file, body) in cases {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(file), body).unwrap();
        fs::write(dir.path().join("app.py"), "import openai\n").unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"dependencies": {"openai": "^1.0.0"}}"#,
        )
        .unwrap();
        run(&dir, &["generate"]).success();
        let lock = fs::read_to_string(dir.path().join("ai.lock")).unwrap();
        for bad in ["TOKEN", "sekret", "pw@", "pa#ss"] {
            assert!(!lock.contains(bad), "{file} leaked {bad}:\n{lock}");
        }
        assert!(lock.contains("openai"), "{file}: package missing:\n{lock}");
    }
}
