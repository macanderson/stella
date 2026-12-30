//! When a workspace file existed, and when it stopped.
//!
//! An anchor says a memory or an episode is about a file. Its world time is when
//! that was so. The disk and Git know that, so this module asks them. The store
//! can then say when a file went away, and not just when somebody looked.
//!
//! A deletion can be dated from these, best first. The answer says which one it
//! was ([`ValidityEnd`]):
//!
//! 1. The commit that deleted the file.
//! 2. The last change to the nearest folder still there. Taking a file out
//!    changes its folder, so the file was gone by then.
//! 3. The clock of the scan, when the first two cannot say.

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

/// A path with no file, and the time its file can have gone in.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Gone<'a> {
    pub(crate) path: &'a str,
    /// The file was still there at this time (RFC-3339).
    pub(crate) present_at: &'a str,
    /// The file was gone by this time (RFC-3339). For a new gap, that is the
    /// clock of the scan.
    pub(crate) by: &'a str,
}

/// When a file was last changed. An anchor to it starts then. `None` when the
/// disk will not say.
pub(crate) fn modified_at(root: &Path, path: &str) -> Option<String> {
    let modified = std::fs::metadata(root.join(path)).ok()?.modified().ok()?;
    Some(format_rfc3339(unix_secs(modified)?))
}

fn unix_secs(at: SystemTime) -> Option<i64> {
    i64::try_from(at.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()
}

/// Say when each file went away, in order.
///
/// No answer is later than [`Gone::by`]. Git runs once for the whole list and
/// stops at `deadline`. The next source dates any path it did not get to.
pub(crate) fn endings(root: &Path, missing: &[Gone<'_>], deadline: Instant) -> Vec<Ending> {
    let deleted = deletion_commits(root, missing, deadline).unwrap_or_default();
    missing
        .iter()
        .map(|gone| {
            // A date from when the file was still here is about something else.
            // The commit may have deleted it in another clone and been pulled
            // later. The folder may have been copied with its old times.
            let usable = |at: &String| at.as_str() >= gone.present_at && at.as_str() <= gone.by;
            if let Some(at) = deleted.get(gone.path).cloned().filter(usable) {
                return Ending {
                    at,
                    basis: ValidityEnd::Recorded,
                };
            }
            match folder_changed_at(root, gone.path).filter(usable) {
                Some(at) => Ending {
                    at,
                    basis: ValidityEnd::NoLaterThan,
                },
                None => Ending {
                    at: gone.by.to_owned(),
                    basis: ValidityEnd::Observed,
                },
            }
        })
        .collect()
}

/// When the nearest folder above `path` that is still there last changed.
fn folder_changed_at(root: &Path, path: &str) -> Option<String> {
    Path::new(path)
        .ancestors()
        .skip(1)
        .find(|folder| root.join(folder).is_dir())
        .and_then(|folder| modified_at(root, folder.to_str()?))
}

/// The commit date of each path whose newest event on `HEAD` is a deletion.
///
/// `None` when Git cannot say: no repository, no `git`, or no time left. A path
/// that `HEAD` still has was deleted with no commit, so it gets no entry.
fn deletion_commits(
    root: &Path,
    missing: &[Gone<'_>],
    deadline: Instant,
) -> Option<HashMap<String, String>> {
    let earliest = missing.iter().map(|gone| gone.present_at).min()?;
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
    for gone in missing {
        revisions.push_str(gone.path);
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
