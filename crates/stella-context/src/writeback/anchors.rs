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
/// One string, shared by all who use it. [`ContextStore::upsert`] writes it,
/// the staleness scan ends it, and recall walks it. Three copies could drift
/// apart, and then anchors would stop matching without a sound.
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
/// Stored beside the date. The three are not the same claim, and `valid_to`
/// alone could not tell them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidityEnd {
    /// A record gives the time the file went away, such as the commit that
    /// deleted it.
    Recorded,
    /// The file was gone by this time and may have gone sooner. The folder it
    /// sat in was last changed then.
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

/// An open anchor, as the staleness scan sees it. Its source is a memory or an
/// episode. The scan asks both the same thing: is this file still here?
#[derive(Debug, Clone)]
pub struct AnchorView {
    /// Edge rowid — pass to [`ContextStore::end_anchor_validity`].
    pub edge_id: i64,
    /// The anchored node's full uri, e.g. `file://stella-cli/src/agent.rs`.
    pub uri: String,
    /// The path to look for: the uri with `file://` taken off. It is relative to
    /// the workspace root, as a path in a
    /// [`TaxonomySnapshot`](super::TaxonomySnapshot) is.
    pub path: String,
    /// The text of the memory, or the summary of the episode. A report uses it
    /// to say what goes stale.
    pub source: String,
    /// The first time an end date may name (RFC-3339). It is the anchor's
    /// `valid_from`, or its `recorded_at` when it has none. A file deleted
    /// before this was some other file at the same path.
    pub held_since: String,
}

impl ContextStore {
    /// Every anchor that is still believed and still holds in the world.
    ///
    /// The store knows which anchors are open. It does not know which files
    /// exist, and it must not look: it would then need a real tree to be
    /// tested. The caller looks, and ends an anchor with
    /// [`ContextStore::end_anchor_validity`].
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

    /// Record that an anchor stopped holding at `valid_to`, and what that date
    /// rests on.
    ///
    /// This ends world time only. The memory was not wrong. Its file went away,
    /// so an `as_of` query still reports the anchor as believed. Returns
    /// `false` if the anchor had an end already, so a second scan cannot move
    /// the date.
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

/// Write an [`ANCHOR_REL`] edge from `src` to each file in `anchors`, and the
/// file node it needs. Each anchor is a path and the world time it is known to
/// have held since.
///
/// Memories and episodes share this. Both make the same claim about a file, and
/// the check for a repeat is easy to get wrong.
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
        // Skip only an anchor that is open in both kinds of time. When a file
        // goes away, its anchor gets a `valid_to` and is still believed. If the
        // file comes back, it needs a new anchor.
        if !open_anchor_exists(tx, src, ANCHOR_REL, dst)? {
            insert_edge(
                tx,
                ANCHOR_REL,
                src,
                dst,
                1.0,
                &serde_json::json!({}),
                // A file's time can be in the future. That start would hide the
                // anchor from recall until the clock caught up. Both strings
                // are UTC and one width, so they compare as text.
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
/// [`super::live_triple_exists`] asks about belief alone. That is right for
/// [`super::apply_fact`], which never ends world time. It is wrong here. The
/// scan sets `valid_to` and leaves `superseded_at` null. A file that went away
/// and came back would look live, and it would never get a new anchor.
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
