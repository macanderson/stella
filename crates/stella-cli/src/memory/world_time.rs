//! When a workspace file existed, and when it stopped.
//!
//! An anchor says a memory or an episode is about a file. Its world time is the
//! span in which that was so, and only the filesystem and Git know it. This
//! module asks them, so the store can record when a file went away rather than
//! when somebody noticed.
//!
//! Three sources can date a deletion, and each answer carries which one it was
//! ([`ValidityEnd`]):
//!
//! 1. the commit that deleted the file;
//! 2. the modification time of the nearest folder still there. Removing a file
//!    changes its folder, so the file was gone by then;
//! 3. the clock of the scan, when neither of the others can answer.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use stella_context::{ValidityEnd, format_rfc3339};

/// When a file stopped being there, and what that date rests on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ending {
    pub(crate) at: String,
    pub(crate) basis: ValidityEnd,
}

/// The modification time of a workspace file, as the start of an anchor to it.
/// `None` when the filesystem will not say.
pub(crate) fn modified_at(root: &Path, path: &str) -> Option<String> {
    let modified = std::fs::metadata(root.join(path)).ok()?.modified().ok()?;
    Some(format_rfc3339(unix_secs(modified)?))
}

fn unix_secs(at: SystemTime) -> Option<i64> {
    i64::try_from(at.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()
}

/// Date the disappearance of each `(path, held_since)`, in order.
///
/// `now` is the scan's clock and the latest date any answer may carry. Git runs
/// once for the whole list and is stopped at `deadline`; the paths it did not
/// get to date fall through to the next source.
pub(crate) fn endings(
    root: &Path,
    missing: &[(&str, &str)],
    now: &str,
    deadline: Instant,
) -> Vec<Ending> {
    let deleted = deletion_commits(root, missing, deadline).unwrap_or_default();
    missing
        .iter()
        .map(|&(path, held_since)| {
            // A date before the anchor began is about an earlier life of the
            // file: a deletion on another branch, or a folder whose times were
            // copied from elsewhere.
            let usable = |at: &String| at.as_str() >= held_since && at.as_str() <= now;
            if let Some(at) = deleted.get(path).cloned().filter(usable) {
                return Ending {
                    at,
                    basis: ValidityEnd::Recorded,
                };
            }
            match folder_changed_at(root, path).filter(usable) {
                Some(at) => Ending {
                    at,
                    basis: ValidityEnd::NoLaterThan,
                },
                None => Ending {
                    at: now.to_owned(),
                    basis: ValidityEnd::Observed,
                },
            }
        })
        .collect()
}

/// The modification time of the nearest folder above `path` that still exists.
fn folder_changed_at(root: &Path, path: &str) -> Option<String> {
    Path::new(path)
        .ancestors()
        .skip(1)
        .find(|folder| root.join(folder).is_dir())
        .and_then(|folder| modified_at(root, folder.to_str()?))
}

/// The commit date of each path whose newest event on `HEAD` is a deletion.
///
/// `None` when Git cannot answer: no repository, no `git`, or no time left. A
/// path that was last *added* on `HEAD` and is missing from the tree was
/// deleted without a commit, so it gets no entry.
fn deletion_commits(
    root: &Path,
    missing: &[(&str, &str)],
    deadline: Instant,
) -> Option<HashMap<String, String>> {
    let earliest = missing.iter().map(|(_, since)| *since).min()?;
    let mut command = Command::new("git");
    command
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(root)
        .args([
            "log",
            "--no-show-signature",
            "--no-renames",
            "--diff-filter=AD",
            "--name-status",
            "--relative",
            "-z",
            "--format=%x02%ct",
        ])
        .arg(format!("--since={earliest}"))
        .arg("--stdin")
        // A partial clone would otherwise fetch from its remote to answer.
        .env("GIT_NO_LAZY_FETCH", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    stella_tools::subprocess_env::scrub_spawn_std_env(&mut command);

    let mut revisions = String::from("HEAD\n--\n");
    for (path, _) in missing {
        revisions.push_str(path);
        revisions.push('\n');
    }
    let mut child = command.spawn().ok()?;
    let (mut stdin, mut stdout) = (child.stdin.take()?, child.stdout.take()?);
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        // Git reads all of its input before it writes, so one thread can do
        // both without either pipe filling up.
        let mut log = Vec::new();
        let read = stdin
            .write_all(revisions.as_bytes())
            .and_then(|()| {
                drop(stdin);
                stdout.read_to_end(&mut log)
            })
            .map(|_| log);
        let _ = send.send(read);
    });
    let remaining = deadline.saturating_duration_since(Instant::now());
    let log = receive.recv_timeout(remaining);
    if log.is_err() {
        let _ = child.kill();
    }
    let finished = child.wait().ok()?.success();
    let log = log.ok()?.ok()?;
    finished.then(|| newest_deletions(&String::from_utf8_lossy(&log)))
}

/// Read `git log -z --name-status`, newest commit first, into the date each
/// path was deleted. The first event seen for a path is its newest, and decides.
fn newest_deletions(log: &str) -> HashMap<String, String> {
    let mut newest: HashMap<&str, Option<String>> = HashMap::new();
    let mut committed = None;
    let mut fields = log.split('\0').map(str::trim_start);
    while let Some(field) = fields.next() {
        if let Some(secs) = field.strip_prefix('\u{2}') {
            committed = secs.trim_end().parse().ok().map(format_rfc3339);
        } else if matches!(field, "A" | "D")
            && let Some(path) = fields.next()
        {
            let deleted = (field == "D").then(|| committed.clone()).flatten();
            newest.entry(path).or_insert(deleted);
        }
    }
    newest
        .into_iter()
        .filter_map(|(path, at)| Some((path.to_owned(), at?)))
        .collect()
}

#[cfg(test)]
mod tests;
