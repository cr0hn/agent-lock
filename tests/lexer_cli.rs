//! End-to-end: lexer edge cases must not lose model ids from `ai.lock`.

use std::fs;

use assert_cmd::Command;

fn generate(files: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().unwrap();
    for (name, body) in files {
        fs::write(dir.path().join(name), body).unwrap();
    }
    Command::cargo_bin("ai-lockfile")
        .unwrap()
        .current_dir(dir.path())
        .arg("generate")
        .assert()
        .success();
    fs::read_to_string(dir.path().join("ai.lock")).unwrap()
}

#[test]
fn model_after_regex_with_quote_is_detected() {
    let lock = generate(&[(
        "a.ts",
        "import Anthropic from \"@anthropic-ai/sdk\";\nconst t = s.replace(/'/g, \"\"); const m = \"claude-3-5-haiku-20241022\";\n",
    )]);
    assert!(lock.contains("claude-3-5-haiku-20241022"), "{lock}");
}

#[test]
fn model_after_nested_fstring_is_detected() {
    let lock = generate(&[(
        "a.py",
        "import openai\nd = {}\nx = f\"{d[\"k\"]} y\"; m = \"gpt-4o-2024-08-06\"\n",
    )]);
    assert!(lock.contains("gpt-4o-2024-08-06"), "{lock}");
}
