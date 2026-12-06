//! Pre-receive hooks as real scripts.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use gitvault_core::auth::Principal;
use gitvault_core::ids::RepoId;
use gitvault_core::ports::{HookOutcome, PreReceiveHooks};
use gitvault_core::refs::{Oid, RefName, UpdateRef};
use gitvault_git::hooks::ScriptHooks;
use gitvault_git::FlatLocator;

const OLD: &str = "1111111111111111111111111111111111111111";
const NEW: &str = "2222222222222222222222222222222222222222";

struct Setup {
    _tmp: tempfile::TempDir,
    hooks_dir: std::path::PathBuf,
    runner: ScriptHooks<FlatLocator>,
}

fn setup(timeout: Duration) -> Setup {
    let tmp = tempfile::tempdir().unwrap();
    let repos = tmp.path().join("repos");
    let locator = FlatLocator::new(&repos);
    let repo_dir = locator.path_for(RepoId::new(42).unwrap());
    std::fs::create_dir_all(&repo_dir).unwrap();
    let hooks_root = tmp.path().join("hooks");
    let hooks_dir = hooks_root.join("42");
    std::fs::create_dir_all(&hooks_dir).unwrap();
    Setup { runner: ScriptHooks::new(&hooks_root, locator, timeout), hooks_dir, _tmp: tmp }
}

fn script(dir: &Path, name: &str, body: &str) {
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn cmd() -> UpdateRef {
    UpdateRef::new(
        RepoId::new(42).unwrap(),
        RefName::new("refs/heads/main").unwrap(),
        Oid::new(OLD).unwrap(),
        Oid::new(NEW).unwrap(),
    )
    .unwrap()
}

#[tokio::test]
async fn no_hooks_accepts() {
    let s = setup(Duration::from_secs(5));
    assert_eq!(s.runner.run(&cmd(), &Principal::Anonymous).await.unwrap(), HookOutcome::Accepted);
}

#[tokio::test]
async fn hook_receives_the_ref_line_and_environment() {
    let s = setup(Duration::from_secs(5));
    // Rejects with what it saw, so the test can inspect it.
    script(&s.hooks_dir, "10-echo", r#"read line; echo "in=$line actor=$GITVAULT_ACTOR_ID repo=$GITVAULT_REPO_ID"; exit 1"#);
    let out = s.runner.run(&cmd(), &Principal::Actor { id: 7 }).await.unwrap();
    assert_eq!(
        out,
        HookOutcome::Rejected { output: format!("in={OLD} {NEW} refs/heads/main actor=7 repo=42\n") }
    );
}

#[tokio::test]
async fn output_is_stdout_then_stderr_and_first_failure_wins() {
    let s = setup(Duration::from_secs(5));
    script(&s.hooks_dir, "10-ok", "exit 0");
    script(&s.hooks_dir, "20-fail", "echo out; echo err >&2; exit 2");
    script(&s.hooks_dir, "30-never", "echo should-not-run; exit 3");
    let out = s.runner.run(&cmd(), &Principal::Anonymous).await.unwrap();
    assert_eq!(out, HookOutcome::Rejected { output: "out\nerr\n".into() });
}

#[tokio::test]
async fn exit_127_rejects_and_non_executables_are_skipped() {
    let s = setup(Duration::from_secs(5));
    std::fs::write(s.hooks_dir.join("05-readme.txt"), "not a hook").unwrap();
    script(&s.hooks_dir, "10-missing-tool", "exit 127");
    let out = s.runner.run(&cmd(), &Principal::Anonymous).await.unwrap();
    assert!(matches!(out, HookOutcome::Rejected { .. }));
}

#[tokio::test]
async fn slow_hook_times_out_and_rejects() {
    let s = setup(Duration::from_millis(300));
    script(&s.hooks_dir, "10-slow", "sleep 5");
    let started = std::time::Instant::now();
    let out = s.runner.run(&cmd(), &Principal::Anonymous).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(3), "timeout must cut the hook short");
    assert!(matches!(out, HookOutcome::Rejected { ref output } if output.contains("timed out")));
}
