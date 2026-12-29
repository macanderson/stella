//! End-to-end witness: the real binary refuses to record a person's decision
//! when a model started it, and writes nothing.
//!
//! `env_clear` with `STELLA_HOME` pointed at the temp tree, for the reason
//! `context_review_cli.rs` gives.

use std::path::Path;
use std::process::{Command, Output};

const GOVERN: [&str; 4] = ["context", "govern", "team", "--yes"];

fn stella(workspace: &Path, started_by_a_model: bool, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_stella"));
    command
        .current_dir(workspace)
        .env_clear()
        .env("STELLA_HOME", workspace.join("home"))
        .env("PATH", "")
        .env("NO_COLOR", "1")
        .args(args);
    if started_by_a_model {
        command.env(stella_tools::person_decisions::AGENT_CHILD_ENV, "1");
    }
    command.output().expect("spawn stella")
}

#[test]
fn a_model_cannot_change_governance_and_a_person_can() {
    let dir = tempfile::tempdir().expect("tempdir");
    let governance = dir.path().join(".stella/rules/governance.toml");

    let refused = stella(dir.path(), true, &GOVERN);
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("a person's decision"), "{said}");
    assert!(!governance.exists(), "a refused command writes nothing");

    let allowed = stella(dir.path(), false, &GOVERN);
    assert!(allowed.status.success(), "{allowed:?}");
    assert!(governance.exists());
}

#[test]
fn a_model_can_still_read_what_is_pending() {
    let dir = tempfile::tempdir().expect("tempdir");
    let read = stella(dir.path(), true, &["context", "review"]);
    assert!(read.status.success(), "{read:?}");
}
