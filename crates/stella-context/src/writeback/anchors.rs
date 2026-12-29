//! File anchors: the `observed_in` edges that say which files a record is
//! about, and the world time each one held for.
//!
//! An anchor holds in the world while its file exists. Both ends of that
//! interval come from evidence about the file. Neither one is the clock of the
//! code that wrote the row: that clock is `recorded_at`, a separate column.
//!
//! The store cannot look at a filesystem or a git history, so the caller
//! brings the dates. [`MemoryAnchor::held_since`] opens the interval and
//! [`ContextStore::end_anchor_validity`] closes it.

use crate::error::ContextError;
use crate::store::{
    ContextStore, NodeInput, NodeKind, end_world_validity, insert_edge, open_anchors, upsert_node,
};

use super::UpsertReceipt;

/// `edge.rel` for a record-to-file anchor: *this record is about that file*.
/// Minted from memories (the files a lesson is about) and from episodes (the
/// files a turn touched).
///
/// One string, exported, because three planes have to agree on it — the write
/// side in [`ContextStore::upsert`], the staleness scan that ends its world
/// validity, and any future recall that traverses it. A literal repeated in
/// three crates is a rename away from anchors that silently stop matching.
pub const ANCHOR_REL: &str = "observed_in";

/// One file a memory is about, and the earliest time that is known to hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryAnchor {
    /// The file's workspace-relative path.
    pub path: String,
    /// RFC-3339 world time the anchor is known to have held since. It is a
    /// bound: the anchor held by then, and may have held earlier. A caller that
    /// read the file's modification time knows the file was there then.
    ///
    /// `None` when nothing dates the file. The interval is then open into the
    /// past.
    pub held_since: Option<String>,
}

impl MemoryAnchor {
    /// An anchor to `path` with a dated start.
    pub fn since(path: impl Into<String>, held_since: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            held_since: Some(held_since.into()),
        }
    }
}

impl From<&str> for MemoryAnchor {
    fn from(path: &str) -> Self {
        path.to_owned().into()
    }
}

impl From<String> for MemoryAnchor {
    fn from(path: String) -> Self {
        Self {
            path,
            held_since: None,
        }
    }
}

/// What the end of an anchor's world validity rests on.
///
/// Stored beside the date, because the three are different claims and a reader
/// of `valid_to` alone could not tell them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidityEnd {
    /// A record gives the time the file went away, such as the commit that
    /// deleted it.
    Recorded,
    /// The file was gone by this time and may have gone earlier. The directory
    /// it sat in was last changed then.
    NoLaterThan,
    /// Nothing dates the change. This is the clock of the scan that noticed.
    Observed,
}

impl ValidityEnd {
    /// Every basis, for parsing one back.
    pub const ALL: [Self; 3] = [Self::Recorded, Self::NoLaterThan, Self::Observed];

    /// The string stored in the edge's `valid_to_basis` property.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Recorded => "recorded",
            Self::NoLaterThan => "no_later_than",
            Self::Observed => "observed",
        }
    }

    /// Read a stored basis back. `None` for an edge ended before the basis was
    /// stored: those dates are all scan clocks, and nothing on the row says so.
    #[must_use]
    pub fn parse(stored: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.as_str() == stored)
    }
}

/// An open record→file anchor, as the staleness scan sees it. The source is a
/// memory or an episode; the scan treats both the same, because the question
/// it asks — is this file still here — does not depend on which.
#[derive(Debug, Clone)]
pub struct AnchorView {
    /// Edge rowid — pass to [`ContextStore::end_anchor_validity`].
    pub edge_id: i64,
    /// The anchored node's full uri, e.g. `file://stella-cli/src/agent.rs`.
    pub uri: String,
    /// The uri with its `file://` scheme stripped: the workspace-relative path
    /// to test for existence. Anchors are written relative (matching
    /// [`TaxonomySnapshot`](super::TaxonomySnapshot)), so this joins onto the
    /// workspace root directly.
    pub path: String,
    /// The anchoring record's text — a memory's content or an episode's
    /// summary — so a report can name what goes stale.
    pub source: String,
    /// The earliest time an end date may name (RFC-3339): the anchor's
    /// `valid_from`, or its `recorded_at` when it has none. A deletion dated
    /// before this is some earlier file at the same path.
    pub held_since: String,
}

impl ContextStore {
    /// Every record→file anchor still believed and still holding in the world.
    ///
    /// This is a *reader*, not a scan. The store knows which
    /// anchors are open; it does not know which files exist, and it must not
    /// learn — a workspace walk in here would put filesystem policy behind the
    /// database's back and make the store untestable without a real tree. The
    /// caller pairs this with [`ContextStore::end_anchor_validity`].
    pub fn open_anchors(&self) -> Result<Vec<AnchorView>, ContextError> {
        let conn = self.conn();
        Ok(open_anchors(&conn, ANCHOR_REL)?
            .into_iter()
            .map(|a| AnchorView {
                edge_id: a.edge_id,
                path: a.uri.strip_prefix("file://").unwrap_or(&a.uri).to_string(),
                uri: a.uri,
                source: a.source,
                held_since: a.held_since,
            })
            .collect())
    }

    /// Record that an anchor stopped holding in the world at `valid_to`, and
    /// what that date rests on.
    ///
    /// Ends world validity only: the memory is not retracted and `as_of`
    /// queries still report the anchor as believed, because it was never wrong
    /// — the file simply went away. Returns `false` if the anchor had already
    /// been ended, so a second scan cannot move the date the file disappeared.
    ///
    /// A `valid_to` before the anchor's own start is moved up to it. See
    /// `store::edge::end_world_validity` for that rule, and for why this is not
    /// `close_edge`.
    pub fn end_anchor_validity(
        &self,
        edge_id: i64,
        valid_to: &str,
        basis: ValidityEnd,
    ) -> Result<bool, ContextError> {
        let conn = self.conn();
        end_world_validity(&conn, edge_id, valid_to, basis.as_str())
    }
}

/// Mint an [`ANCHOR_REL`] edge from `src` to every file in `anchors`, upserting
/// the file node each one needs. Each anchor is a path and the world time it is
/// known to have held since.
///
/// One helper for both record kinds rather than a copy in each loop. A memory
/// and an episode make the *same* claim about a file, and the duplicate check
/// below is easy to get wrong. Two copies would diverge invisibly until a scan
/// reported one kind of anchor and not the other.
///
/// The file node takes no domain tags from the record. A turn that touched
/// three domains says nothing about which one owns each file, and a tag now
/// decides which recalls a node is left out of. The taxonomy is what tags a
/// file.
pub(super) fn anchor_to_files<'a>(
    tx: &rusqlite::Transaction<'_>,
    src: i64,
    anchors: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    now: &str,
    receipt: &mut UpsertReceipt,
) -> Result<(), ContextError> {
    for (path, held_since) in anchors {
        let file = NodeInput::new(NodeKind::File, path).with_uri(format!("file://{path}"));
        let dst = upsert_node(tx, &file, now)?;
        receipt.nodes_upserted += 1;
        // Open on BOTH axes, not merely un-superseded: an anchor whose file
        // was deleted has `valid_to` set and `superseded_at` null, and
        // re-asserting it after the file comes back must open a new interval
        // rather than be swallowed as a duplicate. `live_triple_exists` checks
        // belief only, which is right for `apply_fact` and wrong here.
        if !open_anchor_exists(tx, src, ANCHOR_REL, dst)? {
            insert_edge(
                tx,
                ANCHOR_REL,
                src,
                dst,
                1.0,
                &serde_json::json!({}),
                // A start in the future would hide the anchor from live recall
                // until the clock caught up, and a file's modification time can
                // be one. Both strings are fixed-width UTC, so they compare as
                // text.
                held_since.map(|at| if at > now { now } else { at }),
                None,
                now,
                None,
            )?;
            receipt.anchors_written += 1;
        }
    }
    Ok(())
}

/// Does an anchor exist that is open on **both** time axes?
///
/// The belief-only test ([`super::live_triple_exists`]) is the right idempotence
/// check for [`super::apply_fact`], where ending world validity is not a thing
/// that happens. It is the wrong one for anchors: the staleness scan sets
/// `valid_to` and leaves `superseded_at` null, so a deleted-then-restored file
/// would look "live" forever and never regain an anchor.
fn open_anchor_exists(
    conn: &rusqlite::Connection,
    src: i64,
    rel: &str,
    dst: i64,
) -> Result<bool, ContextError> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM edge
         WHERE src_id = ?1 AND rel = ?2 AND dst_id = ?3
           AND superseded_at IS NULL AND valid_to IS NULL",
        rusqlite::params![src, rel, dst],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}
