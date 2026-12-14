//! The ledger claim this loop holds while it is working an issue (#4300).
//!
//! [`super::contention`] gathers four signals, and three of them are names:
//! a remote branch, a pull request title, a worktree path. A name cannot say
//! *when*. That is the whole difficulty #4300 names — at claim time the
//! loop's own crashed run and a live peer leave the same string at the same
//! path under the same root, so no filter over paths can separate them.
//!
//! This module supplies the signal that can: a **fenced lease** in the
//! workspace's fleet ledger, taken before a turn starts and released when it
//! settles, renewed by a heartbeat for as long as the turn runs. Liveness is
//! what distinguishes the two cases and a lease is what carries liveness:
//!
//! | Who left the worktree under the loop's root | Its lease | Claim time |
//! |---|---|---|
//! | this loop's own crashed run | lapsed — nothing renewed it | proceed, and `work::start` repairs it |
//! | a live peer self-driving process | held and beating | defer |
//!
//! So the own-root worktree exclusion in [`super::contention::worktrees_naming`]
//! is safe *because this exists*. Without a producer, `ledger_claims` is
//! always empty, the exclusion drops a live peer's worktree along with the
//! loop's own, and #4300's second half — "a live peer's still does" — is not
//! delivered.
//!
//! # Why a lease and not a lock file or a pid
//!
//! Because the crash case is the case. A lock file has to be cleaned up by
//! the process that died; a pid can be reused, and is meaningless across the
//! shared checkout of a machine that reboots. A lease expires with no reaper,
//! no daemon and no `--force`: `stella_fleet`'s claim statement evaluates
//! expiry inside the write, so a dead holder's key is reclaimed as a side
//! effect of the next claimant asking for it. `crates/stella-fleet/src/ledger/lease.rs`
//! carries the full argument; this module is a second dispatcher on the same
//! table, which is what the `issue:<n>` namespace was reserved for.
//!
//! # It also closes the race the read-only probe cannot
//!
//! [`super::contention::for_issue`] reads. Two loops polling the same clone
//! can both read "free" before either writes — the exact race
//! [`stella_fleet::Ledger::claim_dispatch`] exists to close, in one
//! conditional statement where the affected-row count decides the winner. So
//! the Claim arm asks for the lease *after* the verdict: the verdict is what
//! weighs branches and worktrees, and the lease is what makes two loops agree
//! about who won.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use stella_fleet::{ClaimOutcome, DispatchLease, Ledger, RenewOutcome, issue_claim_key};

/// How long an issue looks taken after this process stops beating.
///
/// A heartbeat renews well inside it, so this never has to cover the length
/// of a turn — only the longest pause a *live* loop can take between two
/// local SQLite writes without being dead. Five minutes is generous for that
/// and is the number that matters in the other direction: after a hard kill
/// it is how long the loop's own issue stays deferred before the recovery in
/// `work::start` becomes reachable again.
///
/// Deliberately shorter than `stella_fleet`'s 15-minute task lease. A fleet
/// worker's rival would duplicate a whole dispatched task; here the loser is
/// the loop's own next pass, and the thing being protected — one issue, one
/// poll interval — is cheaper than the delay a long TTL costs after a crash.
const LEASE_TTL: Duration = Duration::from_secs(5 * 60);

/// How often the heartbeat thread wakes to look at the stop flag.
///
/// Independent of the beat cadence, and small, because it is also what
/// dropping a [`Lease`] waits for: a loop that finishes an issue should
/// release the key immediately, not a heartbeat interval later.
const STOP_POLL: Duration = Duration::from_millis(250);

/// The answer to asking for an issue.
#[derive(Debug)]
pub(crate) enum Claim {
    /// This run holds it. Dropping the [`Lease`] releases the key.
    Granted(Lease),
    /// A live peer holds it, named so the audit line can say who.
    HeldBy(String),
    /// The ledger could not answer.
    ///
    /// **Fails open**, like every other contention probe: an unopenable
    /// ledger is not a peer, and a loop meant to run for days cannot treat a
    /// local I/O error as somebody else's work. The cost is that this pass
    /// works the issue without a lease, so a peer starting in the same
    /// moment sees no claim — the weaker signals still apply, and the
    /// alternative is a loop that stops working because a file would not
    /// open.
    Unavailable,
}

/// A held claim, released when it drops.
///
/// Ownership is the release: every path out of the Work arm — the outcome,
/// an early `continue`, the run reaching its bound, a `?` — drops this, and
/// the key is free for the next pass rather than waiting out [`LEASE_TTL`].
#[derive(Debug)]
pub(crate) struct Lease {
    /// The grant: key, owner and fence, which is what renew and release are
    /// conditional on.
    lease: DispatchLease,
    /// The ledger this grant lives in. Held as a path rather than a
    /// connection because the heartbeat runs on its own thread and
    /// `rusqlite::Connection` is not `Sync`.
    path: PathBuf,
    /// Set to stop the heartbeat.
    stop: Arc<AtomicBool>,
    /// The heartbeat, joined before the release so a renewal cannot land
    /// after it.
    beat: Option<JoinHandle<()>>,
}

impl Lease {
    /// The grant this lease holds — owner, fence, expiry — for a caller that
    /// wants to show a human what it is rather than only hold it.
    ///
    /// [`super::claim_mirror`] is the one caller today: it reads `owner` and
    /// `ttl_ms` to build the comment it posts on the tracker when the lease
    /// is granted. Read-only — nothing outside this module may renew or
    /// release a lease it does not own.
    #[must_use]
    pub(super) fn dispatch_lease(&self) -> &DispatchLease {
        &self.lease
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(beat) = self.beat.take() {
            let _ = beat.join();
        }
        // Fenced, so a lease this process already lost cannot delete the
        // rival row that superseded it. Best-effort: a ledger that will not
        // open on the way out leaves a row that expires on its own, which is
        // the whole reason the row has an expiry.
        if let Ok(ledger) = Ledger::open(&self.path) {
            let _ = ledger.release_dispatch(&self.lease);
        }
    }
}

/// Take the ledger claim on `key`, for as long as the returned lease lives.
///
/// Every failure is [`Claim::Unavailable`] rather than an error: see that
/// variant for why a probe that cannot answer must not defer.
pub(crate) fn acquire(root: &Path, key: &str) -> Claim {
    acquire_as(root, key, &owner())
}

/// [`acquire`], with the holder's identity given rather than derived.
///
/// The identity is a parameter because a peer is *defined* by being a
/// different one, and a test that mints a peer's claim under this process's
/// own owner string would be testing the loop against itself — which
/// [`super::contention::claims_naming`] deliberately treats as no contention
/// at all.
pub(crate) fn acquire_as(root: &Path, key: &str, owner: &str) -> Claim {
    acquire_with(root, key, owner, LEASE_TTL)
}

/// [`acquire_as`], with the lease's lifetime given rather than fixed.
///
/// The TTL is a parameter for the same reason the owner is one: the thing
/// worth proving about it cannot be reached otherwise. Renewal is a *timing*
/// behaviour, and nothing that finishes in milliseconds can observe it — every
/// test written about this module completed far inside [`LEASE_TTL`] and so
/// passed with the heartbeat thread deleted entirely, while a turn longer than
/// five minutes (the normal case for a `stella run` on a real issue, not the
/// edge case) would lose its lease mid-flight to a peer polling at that
/// moment (#4314).
///
/// Deliberately **not** a setting. Five minutes is the right default and an
/// operator has no reason to tune it — see [`LEASE_TTL`] for both directions
/// of that argument. This makes the constant observable to a test without
/// making it configurable by anyone.
pub(super) fn acquire_with(root: &Path, key: &str, owner: &str, ttl: Duration) -> Claim {
    let Ok(path) = stella_store::workspace_private_sqlite_path(root, "fleet.db") else {
        return Claim::Unavailable;
    };
    let Ok(ledger) = Ledger::open(&path) else {
        return Claim::Unavailable;
    };
    let Some(now_ms) = now_ms() else {
        return Claim::Unavailable;
    };

    let ttl_ms = u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX);
    match ledger.claim_dispatch(&issue_claim_key(key), owner, now_ms, ttl_ms) {
        Ok(ClaimOutcome::Granted(lease)) => hold(path, lease),
        Ok(ClaimOutcome::Held(who)) => Claim::HeldBy(
            who.map(|claim| claim.owner)
                .unwrap_or_else(|| "another worker".to_string()),
        ),
        Err(_) => Claim::Unavailable,
    }
}

/// Who this process is in the ledger.
///
/// The pid is here to make an audit line legible — "held by
/// `self-driving:8412`" tells an operator which process to look for — not to
/// be checked for liveness. Liveness is the lease's expiry, which is the one
/// answer that survives a reboot and a recycled pid.
#[must_use]
pub(super) fn owner() -> String {
    format!("self-driving:{}", std::process::id())
}

/// Wrap a granted lease in the guard, and start beating.
fn hold(path: PathBuf, lease: DispatchLease) -> Claim {
    let stop = Arc::new(AtomicBool::new(false));
    let beat = {
        let path = path.clone();
        let lease = lease.clone();
        let stop = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("self-driving-claim".to_string())
            .spawn(move || beat(&path, lease, &stop))
            .ok()
    };
    settle(path, lease, stop, beat)
}

/// Turn a grant plus the heartbeat that was (or was not) started into the
/// claim to report.
///
/// **A lease nothing renews is worse than no lease.** Spawning the heartbeat
/// can fail — a machine out of threads, which is a state this loop reaches by
/// design because it fans out. Keeping the grant anyway buys [`LEASE_TTL`] of
/// protection and then expires *mid-turn*, silently: this process still
/// believes it holds the key, a peer reclaims it, and two loops work one issue
/// at the moment the turn is deepest in. Nothing anywhere is watching for that
/// state, because it is not a state the design has.
///
/// Releasing the grant and reporting [`Claim::Unavailable`] trades that for a
/// state the rest of the loop already understands: this pass works the issue
/// without a lease, and the three weaker contention signals — a remote branch,
/// a pull request title, a worktree path — arbitrate as they do whenever the
/// ledger cannot answer. A collision becomes possible immediately rather than
/// in five minutes, and it becomes possible where something is looking.
///
/// Separate from [`hold`] so the failure is reachable in a test: a thread that
/// will not spawn is not something a test can ask for.
fn settle(
    path: PathBuf,
    lease: DispatchLease,
    stop: Arc<AtomicBool>,
    beat: Option<JoinHandle<()>>,
) -> Claim {
    match beat {
        Some(beat) => Claim::Granted(Lease {
            lease,
            path,
            stop,
            beat: Some(beat),
        }),
        // Built and dropped rather than left alone, so the guard's `Drop`
        // releases the row we were granted instead of leaving it to expire.
        None => {
            drop(Lease {
                lease,
                path,
                stop,
                beat: None,
            });
            Claim::Unavailable
        }
    }
}

/// The clock and the sleep the heartbeat runs on.
///
/// Production reads the wall clock and sleeps; a test advances a number. Two
/// methods rather than `stella_core::retry::Sleeper` because that trait's
/// `sleep` is `async` and this heartbeat is a plain OS thread, and because
/// the reading that matters here is the wall clock the lease's expiry is
/// written from rather than a monotonic `Instant`.
trait Beats {
    /// Wall-clock milliseconds, or `None` on a clock before the epoch.
    fn now_ms(&self) -> Option<u64>;

    /// Wait, so the stop flag is read on a cadence.
    fn sleep(&self, duration: Duration);
}

/// The real clock and the real sleep.
struct SystemBeats;

impl Beats for SystemBeats {
    fn now_ms(&self) -> Option<u64> {
        now_ms()
    }

    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// Whether a renewal is due, read off the clock the expiry is written from.
///
/// [`beat_with`] wakes on [`STOP_POLL`] so it can see the stop flag promptly,
/// and the obvious way to time the renewal off that is to add `STOP_POLL` on
/// each wake. That counts the sleeps it asked for, not the time they took.
/// `thread::sleep` promises a floor and no ceiling, so on a box running a
/// whole test suite — or any machine under real load — each 250ms wake can
/// take much longer, and a renewal timed by wake count then lands after the
/// lease it renews has already expired. `renew_dispatch` refuses an expired
/// row, so that late beat comes back [`RenewOutcome::Lost`] and the heartbeat
/// returns: a live loop gives up the issue it is working, `live_dispatch_claims`
/// shows the key free, and a second loop takes it. That is the collision the
/// lease exists to stop, and a busy machine is where real turns run.
///
/// Subtracting two readings of that one clock costs nothing and holds under
/// any scheduling delay: the first wake at or past the interval renews.
fn due(last_ms: u64, now_ms: u64, interval_ms: u64) -> bool {
    now_ms.saturating_sub(last_ms) >= interval_ms
}

/// Renew until told to stop, or until the key is somebody else's.
///
/// A failed renewal is retried on the next beat — a busy SQLite file is not a
/// lost lease, and giving up on one would let a live loop's key lapse
/// underneath it. [`RenewOutcome::Lost`] is different: a rival already
/// reclaimed the key, and beating on would be trying to extend a grant this
/// process no longer holds. The turn in flight is deliberately left running,
/// which is `stella_fleet::Fleet::dispatch`'s policy for the same event —
/// killing a worker mid-flight throws away real work to enforce a lease whose
/// own documentation calls this overlap the price of not wedging.
fn beat(path: &Path, lease: DispatchLease, stop: &AtomicBool) {
    beat_with(&SystemBeats, path, lease, stop);
}

/// [`beat`] over an injected clock and sleep.
///
/// The seam is what makes the overrun assertable. A test that proves a
/// renewal survives slow wakes by taking slow wakes has to spend that time,
/// and a test that spends it on a machine fast enough to pass anyway proves
/// nothing — which is the shape the witness below had, and why it only ever
/// failed where nobody could re-run it.
fn beat_with<B: Beats>(beats: &B, path: &Path, mut lease: DispatchLease, stop: &AtomicBool) {
    let Ok(ledger) = Ledger::open(path) else {
        return;
    };
    let interval_ms = lease.heartbeat_interval_ms();
    // The grant's own reading, on the clock its expiry is measured in, so the
    // first interval is counted from when the key was actually taken.
    let mut last_ms = lease.acquired_at_ms;

    while !stop.load(Ordering::Relaxed) {
        beats.sleep(STOP_POLL);

        let Some(now_ms) = beats.now_ms() else {
            continue;
        };
        if !due(last_ms, now_ms, interval_ms) {
            continue;
        }
        last_ms = now_ms;

        match ledger.renew_dispatch(&lease, now_ms) {
            Ok(RenewOutcome::Renewed(renewed)) => lease = renewed,
            Ok(RenewOutcome::Lost(_)) => return,
            Err(_) => {}
        }
    }
}

/// Wall-clock milliseconds, or `None` on a clock before the epoch.
///
/// Shared with [`super::contention`] so the two halves of one question — who
/// holds a claim, and who is asking — read the same clock.
#[must_use]
pub(super) fn now_ms() -> Option<u64> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    Some(since.as_millis().min(u128::from(u64::MAX)) as u64)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// A workspace root with nothing in it — `acquire` creates the ledger it
    /// needs, because a loop that has never fanned out still has peers.
    fn workspace() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    /// A second self-driving process, as far as the ledger can tell.
    const PEER: &str = "self-driving:99999";

    /// The producer half of #4300: taking an issue writes a claim the
    /// claim-time *reader* can see.
    ///
    /// Asserted through `contention::ledger_claims` rather than by querying
    /// the ledger directly, because the defect this closes was precisely that
    /// the reader existed and nothing ever fed it: a probe that always returns
    /// empty passes every test written about the probe.
    #[test]
    fn a_held_claim_is_visible_to_the_claim_time_reader() {
        let root = workspace();

        let held = acquire_as(root.path(), "4300", PEER);
        assert!(matches!(held, Claim::Granted(_)));

        assert_eq!(
            super::super::contention::ledger_claims(root.path(), "4300"),
            vec![format!("issue:4300 held by {PEER}")]
        );
    }

    /// Releasing is the drop, not the TTL: the next pass sees a free key
    /// immediately rather than waiting out `LEASE_TTL`.
    #[test]
    fn dropping_the_lease_frees_the_key_at_once() {
        let root = workspace();

        drop(acquire_as(root.path(), "4300", PEER));

        assert!(super::super::contention::ledger_claims(root.path(), "4300").is_empty());
        assert!(matches!(acquire(root.path(), "4300"), Claim::Granted(_)));
    }

    /// Two loops, one clone: the second is told who won rather than both
    /// working the issue. This is the race the read-only probe cannot close,
    /// because both can read "free" before either writes.
    #[test]
    fn a_second_claimant_loses_and_is_told_who_holds_it() {
        let root = workspace();

        let _peer = acquire_as(root.path(), "4300", PEER);
        let ours = acquire(root.path(), "4300");

        match ours {
            Claim::HeldBy(who) => assert_eq!(who, PEER),
            other => panic!("expected the key to be held, got {other:?}"),
        }
    }

    /// A grant whose heartbeat never started is released, not held.
    ///
    /// The heartbeat is spawned with `.ok()`, and a machine out of threads is a
    /// state this loop reaches by fanning out. Keeping the grant when that
    /// fails buys `LEASE_TTL` of protection and then expires mid-turn while
    /// this process still believes it holds the key — a peer reclaims it, two
    /// loops work one issue, and nothing is watching, because "a lease that
    /// will lapse" is not a state the design has.
    ///
    /// `Claim::Unavailable` is a state it does have: work the issue without a
    /// lease and let the three weaker contention signals arbitrate.
    #[test]
    fn a_grant_whose_heartbeat_never_started_is_released() {
        let root = workspace();
        let path = stella_store::workspace_private_sqlite_path(root.path(), "fleet.db")
            .expect("a private sqlite path");

        // Take a real grant, then settle it as though the spawn had failed.
        let ledger = Ledger::open(&path).expect("open the ledger");
        let now = now_ms().expect("a clock");
        let ClaimOutcome::Granted(lease) = ledger
            .claim_dispatch(&issue_claim_key("4300"), PEER, now, 300_000)
            .expect("claim")
        else {
            panic!("the key was free, so the claim must be granted");
        };
        drop(ledger);

        let claim = settle(path, lease, Arc::new(AtomicBool::new(false)), None);

        assert!(
            matches!(claim, Claim::Unavailable),
            "an unrenewable grant is not a claim: {claim:?}"
        );
        assert!(
            super::super::contention::ledger_claims(root.path(), "4300").is_empty(),
            "and the row is released rather than left to expire mid-turn"
        );
        assert!(
            matches!(acquire(root.path(), "4300"), Claim::Granted(_)),
            "so the key is free for whoever asks next"
        );
    }

    /// The ordinary path is unchanged: a heartbeat that did start is a grant.
    #[test]
    fn a_grant_with_a_live_heartbeat_is_still_granted() {
        let root = workspace();
        let path = stella_store::workspace_private_sqlite_path(root.path(), "fleet.db")
            .expect("a private sqlite path");

        let ledger = Ledger::open(&path).expect("open the ledger");
        let now = now_ms().expect("a clock");
        let ClaimOutcome::Granted(lease) = ledger
            .claim_dispatch(&issue_claim_key("4300"), PEER, now, 300_000)
            .expect("claim")
        else {
            panic!("the key was free, so the claim must be granted");
        };
        drop(ledger);

        let stop = Arc::new(AtomicBool::new(false));
        let beat = {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(STOP_POLL);
                }
            })
        };

        let claim = settle(path, lease, stop, Some(beat));
        assert!(matches!(claim, Claim::Granted(_)), "{claim:?}");
        assert_eq!(
            super::super::contention::ledger_claims(root.path(), "4300"),
            vec![format!("issue:4300 held by {PEER}")]
        );
    }

    /// A claim on one issue says nothing about another.
    #[test]
    fn a_claim_is_scoped_to_its_own_issue() {
        let root = workspace();

        let _held = acquire_as(root.path(), "4300", PEER);

        assert!(super::super::contention::ledger_claims(root.path(), "4301").is_empty());
        assert!(matches!(acquire(root.path(), "4301"), Claim::Granted(_)));
    }

    /// **Witness (#4314).** The heartbeat actually renews: a lease held past
    /// its own TTL is still live.
    ///
    /// Every other test in this module completes in milliseconds and so passes
    /// with the `beat` thread deleted. This one fails without it, which is the
    /// only way to cover the case that matters — a turn longer than the TTL,
    /// which for a real `stella run` is the normal case.
    ///
    /// # The numbers, and the margin they leave
    ///
    /// A 6s TTL gives a 2s beat interval (`heartbeat_interval_ms` is TTL/3),
    /// which is far coarser than the 250ms [`STOP_POLL`] the thread wakes on —
    /// so the TTL is chosen against that constant rather than the constant
    /// being lowered to suit a test. [`due`] reads the clock, so a beat lands
    /// on the first wake at or past 2s however long each wake really takes,
    /// and each one pushes the expiry six seconds out. The assertion is at 8s,
    /// past the TTL, which is the case being covered.
    ///
    /// **The margin is the TTL less the interval: 4s.** Two renewals are
    /// `interval + stall` apart, and the row dies when that passes the TTL, so
    /// the stall that kills this test is 4s rather than a whole TTL. At the
    /// earlier 2s TTL that stall was 1334ms — inside what a box running the
    /// whole suite does, which is how a release write-back came to fail on
    /// this test. Widening the TTL moves the number and does not remove it: no
    /// test that asserts a real heartbeat kept a real lease can separate a
    /// starved thread from a broken one.
    ///
    /// Which is why it is not the cadence's witness. This one sleeps for real,
    /// so it covers a real thread, a real sleep and a real SQLite renewal end
    /// to end. The cadence itself is asserted against a driven clock in
    /// [`a_slow_wake_renews_before_the_lease_expires`], which cannot flake at
    /// all, and that is the test a regression has to get past.
    #[test]
    fn the_heartbeat_keeps_a_lease_alive_past_its_own_ttl() {
        // Declared before the lease so it outlives it: dropping a `Lease`
        // joins the beat thread and writes to the ledger underneath.
        let root = workspace();
        let ttl = Duration::from_millis(6_000);

        let held = acquire_with(root.path(), "4314", PEER, ttl);
        assert!(matches!(held, Claim::Granted(_)), "the key was free");

        std::thread::sleep(Duration::from_millis(8_000));

        // Through the claim-time reader, which filters on liveness
        // (`live_dispatch_claims`) — so this asserts what a *peer* would see
        // rather than merely that a row exists.
        assert_eq!(
            super::super::contention::ledger_claims(root.path(), "4314"),
            vec![format!("issue:4314 held by {PEER}")],
            "a lease held past its TTL must still be live — without the \
             heartbeat a peer polling now takes an issue this loop is working"
        );
    }

    /// A lease a rival has already taken stops the heartbeat rather than
    /// spinning on a grant this process no longer holds.
    ///
    /// The `Lost` branch of [`beat`], which nothing covered. Asserted by
    /// bounded wait rather than a bare `join`: the failure being guarded
    /// against is a thread that never returns, and a `join` on one would hang
    /// the suite instead of failing it.
    #[test]
    fn the_heartbeat_stops_when_a_rival_takes_the_key() {
        let root = workspace();
        let path = stella_store::workspace_private_sqlite_path(root.path(), "fleet.db")
            .expect("a path under the workspace");
        let ledger = Ledger::open(&path).expect("the ledger opens");
        let key = issue_claim_key("4314");

        // A grant that lapses, so the rival's claim can take the key and bump
        // the fence — which is what makes the first grant unrenewable.
        let ours = match ledger
            .claim_dispatch(&key, PEER, now_ms().expect("clock"), 200)
            .expect("the key is free")
        {
            ClaimOutcome::Granted(lease) => lease,
            ClaimOutcome::Held(_) => panic!("the key was free"),
        };
        std::thread::sleep(Duration::from_millis(250));
        let rival = ledger.claim_dispatch(&key, "self-driving:1", now_ms().expect("clock"), 60_000);
        assert!(
            matches!(rival, Ok(ClaimOutcome::Granted(_))),
            "the lapsed key must be reclaimable: {rival:?}"
        );

        let (tx, rx) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                beat(&path, ours, &stop);
                let _ = tx.send(());
            });
        }

        let returned = rx.recv_timeout(Duration::from_secs(5)).is_ok();
        // Set whatever happened, so a spinning thread does not outlive the
        // test and keep writing into a tempdir that is about to go.
        stop.store(true, Ordering::Relaxed);
        assert!(
            returned,
            "`beat` must return on RenewOutcome::Lost — a rival holds the key, \
             and beating on would be trying to extend a grant this process no \
             longer has"
        );
    }

    /// #4309's third requirement: the loop never defers on its own lease.
    ///
    /// The claim this process holds is real, live, and names the issue — and
    /// reads as no contention, because contention is other people. Without
    /// this the producer would hand the loop a new way to defer forever on
    /// evidence only it produces, which is #4300 again through the one signal
    /// that is supposed to be authoritative.
    #[test]
    fn the_loop_never_defers_on_its_own_lease() {
        let root = workspace();

        let ours = acquire(root.path(), "4300");
        assert!(matches!(ours, Claim::Granted(_)));

        assert!(super::super::contention::ledger_claims(root.path(), "4300").is_empty());
    }

    /// A clock a test drives, where every wake costs more than it asked for.
    ///
    /// `sleep` spends no real time: it advances the reading by `overrun_ms`
    /// and stops the loop once the reading reaches `stop_at_ms`, so a run
    /// that models four seconds of a loaded box takes microseconds.
    struct SlowBeats {
        now_ms: Mutex<u64>,
        overrun_ms: u64,
        stop_at_ms: u64,
        stop: Arc<AtomicBool>,
    }

    impl Beats for SlowBeats {
        fn now_ms(&self) -> Option<u64> {
            Some(*self.now_ms.lock().expect("the clock is not poisoned"))
        }

        fn sleep(&self, _duration: Duration) {
            let mut now = self.now_ms.lock().expect("the clock is not poisoned");
            *now += self.overrun_ms;
            if *now >= self.stop_at_ms {
                self.stop.store(true, Ordering::Relaxed);
            }
        }
    }

    /// **Witness.** A wake that overruns its poll still renews in time.
    ///
    /// The heartbeat timed its interval by adding [`STOP_POLL`] on each wake,
    /// so a renewal fell due after a fixed *number* of wakes whatever those
    /// wakes cost. Here each 250ms wake takes 700ms: three of them reach the
    /// interval by count at a reading of 2100ms, and the 2000ms lease ended at
    /// 2000ms. `renew_dispatch` refuses an expired row, the heartbeat takes
    /// that for a rival and returns, and a peer reads the key as free while
    /// this loop is still working the issue.
    ///
    /// Asked on the clock the expiry is written from, the first wake is
    /// already past the 666ms interval and renews there, and every wake after
    /// it does the same — so the row is live at 3500ms, which is what a peer
    /// polling then has to see.
    ///
    /// The readings are synthetic and the base is arbitrary: every expiry in
    /// the row is written from this clock, so nothing here reads the real one
    /// and the test cannot flake on a loaded box — the defect it covers.
    #[test]
    fn a_slow_wake_renews_before_the_lease_expires() {
        const BASE_MS: u64 = 1_700_000_000_000;
        const TTL_MS: u64 = 2_000;
        const ASSERT_AT_MS: u64 = BASE_MS + 3_500;

        let root = workspace();
        let path = stella_store::workspace_private_sqlite_path(root.path(), "fleet.db")
            .expect("a path under the workspace");
        let ledger = Ledger::open(&path).expect("the ledger opens");
        let key = issue_claim_key("4314");

        let lease = match ledger
            .claim_dispatch(&key, PEER, BASE_MS, TTL_MS)
            .expect("the key is free")
        {
            ClaimOutcome::Granted(lease) => lease,
            ClaimOutcome::Held(_) => panic!("the key was free"),
        };
        assert_eq!(lease.heartbeat_interval_ms(), 666, "TTL/3, the cadence");

        let stop = Arc::new(AtomicBool::new(false));
        let beats = SlowBeats {
            now_ms: Mutex::new(BASE_MS),
            // Longer than the 250ms asked for, and short of the 666ms
            // interval, so no single wake can reach it by count.
            overrun_ms: 700,
            stop_at_ms: ASSERT_AT_MS,
            stop: Arc::clone(&stop),
        };

        beat_with(&beats, &path, lease, &stop);

        let live: Vec<String> = ledger
            .live_dispatch_claims(ASSERT_AT_MS)
            .expect("the ledger reads")
            .into_iter()
            .map(|claim| format!("{} held by {}", claim.claim_key, claim.owner))
            .collect();
        assert_eq!(
            live,
            vec![format!("issue:4314 held by {PEER}")],
            "a wake that overran its poll must still have renewed: a peer \
             polling at 3500ms takes an issue this loop is working"
        );
    }

    /// The cadence boundary, so a renewal cannot slip a whole poll.
    #[test]
    fn a_renewal_falls_due_on_elapsed_time() {
        // One overrunning wake reaches the interval on its own.
        assert!(due(1_000, 1_900, 666));
        // The exact boundary renews.
        assert!(due(1_000, 1_666, 666));
        // Short of it, nothing is spent on a write that changes nothing.
        assert!(!due(1_000, 1_665, 666));
        // A clock that stepped backwards waits rather than renewing forever.
        assert!(!due(1_000, 900, 666));
    }
}
