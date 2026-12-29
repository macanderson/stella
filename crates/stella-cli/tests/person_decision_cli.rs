//! End-to-end witness: the real binary refuses to record a person's decision
//! when a model started it, and writes nothing.
//!
//! `env_clear` with `STELLA_HOME` pointed at the temp tree, for the reason
//! `context_review_cli.rs` gives.

use std::path::Path;
use std::process::{Command, Output};

const GOVERN: [&str; 4] = ["context", "govern", "team", "--yes"];

/// `marker` is what `STELLA_AGENT_CHILD` holds, or `None` when a person runs it.
fn stella(workspace: &Path, marker: Option<&str>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_stella"));
    command
        .current_dir(workspace)
        .env_clear()
        .env("STELLA_HOME", workspace.join("home"))
        .env("PATH", "")
        .env("NO_COLOR", "1")
        .args(args);
    if let Some(marker) = marker {
        command.env(stella_tools::person_decisions::AGENT_CHILD_ENV, marker);
    }
    command.output().expect("spawn stella")
}

#[test]
fn a_model_cannot_change_governance_and_a_person_can() {
    let dir = tempfile::tempdir().expect("tempdir");
    let governance = dir.path().join(".stella/rules/governance.toml");

    // An emptied marker is still a marker.
    for marker in ["1", ""] {
        let refused = stella(dir.path(), Some(marker), &GOVERN);
        assert!(!refused.status.success(), "marker {marker:?}");
        let said = String::from_utf8_lossy(&refused.stderr);
        assert!(said.contains("a person's decision"), "{said}");
        assert!(!governance.exists(), "a refused command writes nothing");
    }

    let allowed = stella(dir.path(), None, &GOVERN);
    assert!(allowed.status.success(), "{allowed:?}");
    assert!(governance.exists());
}

#[test]
fn a_model_can_still_read_what_is_pending() {
    let dir = tempfile::tempdir().expect("tempdir");
    for args in [["context", "review"], ["context", "govern"]] {
        let read = stella(dir.path(), Some("1"), &args);
        assert!(read.status.success(), "{read:?}");
    }
}
