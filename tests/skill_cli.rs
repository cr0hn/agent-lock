//! End-to-end: a skill directory with its own `ai.lock` and a virtualenv stays verifiable.

use std::fs;

use assert_cmd::Command;
use tempfile::TempDir;

fn run(dir: &TempDir, args: &[&str]) -> assert_cmd::assert::Assert {
    Command::cargo_bin("ai-lockfile")
        .unwrap()
        .current_dir(dir.path())
        .args(args)
        .assert()
}

#[test]
fn skill_lock_and_venv_do_not_affect_verify() {
    let dir = tempfile::tempdir().unwrap();
    let skill = dir.path().join("skills/x");
    fs::create_dir_all(skill.join(".venv/lib")).unwrap();
    fs::write(skill.join("SKILL.md"), "---\nname: x\n---\nhi\n").unwrap();
    fs::write(skill.join("ai.lock"), "stale").unwrap();
    fs::write(skill.join(".venv/pyvenv.cfg"), "home = /usr").unwrap();
    run(&dir, &["generate"]).success();
    run(&dir, &["verify"]).success();
    fs::write(skill.join(".venv/lib/new.py"), "x = 1").unwrap();
    fs::create_dir_all(skill.join("venv")).unwrap();
    fs::write(skill.join("venv/pyvenv.cfg"), "home = /usr").unwrap();
    fs::write(skill.join("venv/m.py"), "x").unwrap();
    run(&dir, &["verify"]).success();
}
