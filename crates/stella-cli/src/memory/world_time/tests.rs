use super::*;
use std::fs::{self, File};
use std::time::Duration;

const ADDED: i64 = 1_700_000_000;
const DELETED: i64 = 1_700_100_000;
const FOLDER_CHANGED: i64 = 1_700_200_000;
const NOW: i64 = 1_700_300_000;

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

fn git(root: &Path, at: i64, args: &[&str]) {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args);
    stella_tools::subprocess_env::scrub_spawn_std_env(&mut command);
    let date = format!("{at} +0000");
    let out = command
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

fn set_modified(path: &Path, at: i64) {
    let at = UNIX_EPOCH + Duration::from_secs(at.unsigned_abs());
    File::open(path).unwrap().set_modified(at).unwrap();
}

/// `src/gone.rs`, added and committed at [`ADDED`].
fn repository() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/gone.rs"), "fn gone() {}").unwrap();
    git(dir.path(), ADDED, &["init", "-q"]);
    git(dir.path(), ADDED, &["add", "."]);
    git(dir.path(), ADDED, &["commit", "-qm", "add"]);
    dir
}

fn ending(root: &Path, held_since: i64) -> Ending {
    let since = format_rfc3339(held_since);
    let now = format_rfc3339(NOW);
    endings(root, &[("src/gone.rs", &since)], &now, soon()).remove(0)
}

/// The witness. The end is the commit that deleted the file, and the scan's
/// clock is nowhere in it.
#[test]
fn a_committed_deletion_is_dated_by_its_commit() {
    let dir = repository();
    git(dir.path(), DELETED, &["rm", "-q", "src/gone.rs"]);
    git(dir.path(), DELETED, &["commit", "-qm", "delete"]);
    assert_eq!(
        ending(dir.path(), ADDED),
        Ending {
            at: format_rfc3339(DELETED),
            basis: ValidityEnd::Recorded
        }
    );
}

/// The workspace can be a folder inside a repository, and a path can hold a
/// character Git would otherwise quote or read as a pattern.
#[test]
fn a_workspace_below_the_repository_root_is_dated_too() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = dir.path().join("app");
    let name = "src/[id] é.tsx";
    fs::create_dir_all(workspace.join("src")).unwrap();
    fs::write(workspace.join(name), "x").unwrap();
    git(dir.path(), ADDED, &["init", "-q"]);
    git(dir.path(), ADDED, &["add", "."]);
    git(dir.path(), ADDED, &["commit", "-qm", "add"]);
    fs::remove_file(workspace.join(name)).unwrap();
    git(dir.path(), DELETED, &["commit", "-qam", "delete"]);

    let since = format_rfc3339(ADDED);
    let found = endings(&workspace, &[(name, &since)], &format_rfc3339(NOW), soon());
    assert_eq!(found[0].at, format_rfc3339(DELETED));
    assert_eq!(found[0].basis, ValidityEnd::Recorded);
}

/// Deleted and not committed: Git has nothing to say, and the folder does.
#[test]
fn an_uncommitted_deletion_is_dated_by_its_folder() {
    let dir = repository();
    fs::remove_file(dir.path().join("src/gone.rs")).unwrap();
    set_modified(&dir.path().join("src"), FOLDER_CHANGED);
    assert_eq!(
        ending(dir.path(), ADDED),
        Ending {
            at: format_rfc3339(FOLDER_CHANGED),
            basis: ValidityEnd::NoLaterThan
        }
    );
}

/// A folder that went with the file leaves its parent as the witness.
#[test]
fn a_removed_folder_is_dated_by_the_one_above_it() {
    let dir = tempfile::tempdir().unwrap();
    set_modified(dir.path(), FOLDER_CHANGED);
    assert_eq!(
        ending(dir.path(), ADDED),
        Ending {
            at: format_rfc3339(FOLDER_CHANGED),
            basis: ValidityEnd::NoLaterThan
        }
    );
}

/// A date before the anchor began cannot be when it ended. The commit and the
/// folder both predate this one, so all that is left is that the scan looked.
#[test]
fn a_date_before_the_anchor_began_is_not_its_end() {
    let dir = repository();
    git(dir.path(), DELETED, &["rm", "-q", "src/gone.rs"]);
    git(dir.path(), DELETED, &["commit", "-qm", "delete"]);
    set_modified(dir.path(), DELETED);
    assert_eq!(
        ending(dir.path(), FOLDER_CHANGED),
        Ending {
            at: format_rfc3339(NOW),
            basis: ValidityEnd::Observed
        }
    );
}

/// No time left for Git is an answer of its own kind, never a wait.
#[test]
fn a_spent_deadline_falls_through_to_the_folder() {
    let dir = repository();
    git(dir.path(), DELETED, &["rm", "-q", "src/gone.rs"]);
    git(dir.path(), DELETED, &["commit", "-qm", "delete"]);
    set_modified(dir.path(), FOLDER_CHANGED);
    let since = format_rfc3339(ADDED);
    let found = endings(
        dir.path(),
        &[("src/gone.rs", &since)],
        &format_rfc3339(NOW),
        Instant::now(),
    );
    assert_eq!(found[0].basis, ValidityEnd::NoLaterThan);
}

#[test]
fn an_existing_file_starts_at_its_modification_time() {
    let dir = repository();
    set_modified(&dir.path().join("src/gone.rs"), ADDED);
    assert_eq!(
        modified_at(dir.path(), "src/gone.rs"),
        Some(format_rfc3339(ADDED))
    );
    assert_eq!(modified_at(dir.path(), "src/never.rs"), None);
}
