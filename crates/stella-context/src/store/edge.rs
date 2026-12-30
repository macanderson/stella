//! Edge access — fact assertion, supersession, and the two point-in-time
//! readers (`neighbors` for adjacency, `edges_as_of` for the audit query).
//!
//! Split out of the store module unchanged (#712 deliverable 1).

use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::{Connection, params};

use crate::error::ContextError;

use super::sha256_hex;

/// 1-hop neighbours over edges believed at `as_of` **and** holding in the
/// world at `valid_at`.
///
/// Two axes, two parameters, deliberately independent. `as_of` answers "what
/// did we believe then"; `valid_at` answers "what was true then". Collapsing
/// them into one would make it impossible to ask the question this exists for
/// — *we still believe the anchor was correct, and it stopped being true in
/// March* — which is precisely a memory whose file has since been deleted.
///
/// `valid_at = None` preserves the historical behaviour exactly: world
/// validity is ignored, which is what every existing caller and
/// `as_of_ignores_world_validity_valid_from_valid_to` expect.
pub(crate) fn neighbors_valid_at(
    conn: &Connection,
    seeds: &[i64],
    as_of: Option<&str>,
    valid_at: Option<&str>,
) -> Result<Vec<(i64, f64)>, ContextError> {
    if let Some(at) = valid_at {
        // Half-open [valid_from, valid_to), matching the belief-time interval
        // convention pinned by the supersession tests.
        let sql = "SELECT CASE WHEN src_id = ?1 THEN dst_id ELSE src_id END AS other, weight
             FROM edge
             WHERE (src_id = ?1 OR dst_id = ?1)
               AND (?3 IS NULL OR (recorded_at <= ?3 AND (superseded_at IS NULL OR superseded_at > ?3)))
               AND (?3 IS NOT NULL OR superseded_at IS NULL)
               AND (valid_from IS NULL OR valid_from <= ?2)
               AND (valid_to IS NULL OR valid_to > ?2)";
        let mut out = Vec::new();
        let mut stmt = conn.prepare(sql)?;
        for &seed in seeds {
            for r in stmt.query_map(params![seed, at, as_of], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?))
            })? {
                out.push(r?);
            }
        }
        return Ok(out);
    }
    let mut out = Vec::new();
    // Undirected 1-hop: a seed on either endpoint pulls in the other.
    let sql = match as_of {
        None => {
            "SELECT CASE WHEN src_id = ?1 THEN dst_id ELSE src_id END AS other, weight
             FROM edge
             WHERE (src_id = ?1 OR dst_id = ?1) AND superseded_at IS NULL"
        }
        Some(_) => {
            "SELECT CASE WHEN src_id = ?1 THEN dst_id ELSE src_id END AS other, weight
             FROM edge
             WHERE (src_id = ?1 OR dst_id = ?1)
               AND recorded_at <= ?2
               AND (superseded_at IS NULL OR superseded_at > ?2)"
        }
    };
    let map = |r: &rusqlite::Row<'_>| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?));
    let mut stmt = conn.prepare(sql)?;
    for &seed in seeds {
        // Each arm's `MappedRows` is a distinct closure type, so consume it
        // fully inside the arm rather than binding it across the `match`.
        match as_of {
            None => {
                for r in stmt.query_map(params![seed], map)? {
                    out.push(r?);
                }
            }
            Some(t) => {
                for r in stmt.query_map(params![seed, t], map)? {
                    out.push(r?);
                }
            }
        }
    }
    Ok(out)
}

/// A fact edge read back for point-in-time queries. Endpoints are node rowids
/// the caller resolves to human labels (`L-C4`).
#[derive(Debug, Clone)]
pub(crate) struct EdgeView {
    pub rel: String,
    pub src_id: i64,
    pub dst_id: i64,
    pub recorded_at: String,
    pub superseded_at: Option<String>,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    /// What `valid_to` rests on, when the writer that ended the edge said.
    pub valid_to_basis: Option<String>,
}

/// Sequence disambiguating two facts asserted within the same clock second,
/// which would otherwise hash to the same edge `public_id`.
///
/// It is process-local, so the hash also folds in [`process_nonce`] — two
/// stella processes writing the same workspace db in the same second mint
/// from different keyspaces — and schema v10 backs the whole thing with a
/// `UNIQUE` index on `edge.public_id` (#617), so a collision that somehow
/// survived both would surface as a loud constraint error instead of two
/// rows coexisting silently.
static EDGE_SEQ: AtomicU64 = AtomicU64::new(0);

/// A per-process value folded into every edge id mint, so the process-local
/// [`EDGE_SEQ`] cannot collide across processes. Pid plus first-use subsecond
/// nanos plus the static's ASLR-randomized address — not cryptographic, just
/// distinct per process, which is all the v10 `UNIQUE` constraint needs
/// backing for.
///
/// **Audited for the clock port (#2320): this is an identity nonce, not a time
/// reading, and it stays off [`crate::Clock`].** The `SystemTime`
/// read below never reaches a comparable field — nothing orders, ranges over or
/// compares `edge.public_id`; the row's *time* is the separate `recorded_at`
/// column, which callers already pass in as `now` and which the clock port does
/// govern. Putting a fixed clock behind the nonce would only make two processes
/// in one second mint from the same keyspace, which is the collision it exists
/// to prevent.
///
/// Determinism note for replay harnesses: `public_id` is unreproducible anyway,
/// and not because of this nonce. [`EDGE_SEQ`] is a process-global counter, so
/// two replays of one trace *inside a single process* mint different ids for
/// the same logical edge. An edge `public_id` is therefore never admissible in
/// a replay summary compared for byte-identity — compare edge content, not edge
/// identity (`doc:trace-replay-learning-harness` §4.2).
fn process_nonce() -> u64 {
    static NONCE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *NONCE.get_or_init(|| {
        let pid = u64::from(std::process::id());
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| u64::from(d.subsec_nanos()))
            .unwrap_or(0);
        (pid << 32) ^ nanos ^ (&NONCE as *const _ as u64)
    })
}

/// Insert a fact edge. `supersedes` links to the edge this one replaced (the
/// `SUPERSEDES` relation of), or `None` for a
/// fresh assertion. Returns the new edge's rowid.
#[expect(
    clippy::too_many_arguments,
    reason = "the parameters are the edge row's own columns; a struct would just move the same list up one level"
)]
pub(crate) fn insert_edge(
    conn: &Connection,
    rel: &str,
    src_id: i64,
    dst_id: i64,
    weight: f64,
    properties: &serde_json::Value,
    valid_from: Option<&str>,
    valid_to: Option<&str>,
    now: &str,
    supersedes: Option<i64>,
) -> Result<i64, ContextError> {
    let seq = EDGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let nonce = process_nonce();
    let public_id = format!(
        "edg_{}",
        &sha256_hex(&format!("{rel}:{src_id}:{dst_id}:{now}:{nonce}:{seq}"))[..24]
    );
    let props = serde_json::to_string(properties)?;
    let id: i64 = conn.query_row(
        "INSERT INTO edge (public_id, rel, src_id, dst_id, weight, properties, valid_from, valid_to, recorded_at, supersedes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         RETURNING id",
        params![public_id, rel, src_id, dst_id, weight, props, valid_from, valid_to, now, supersedes],
        |r| r.get(0),
    )?;
    Ok(id)
}

/// Close an edge's intervals: set `superseded_at` (transaction time) and, if
/// not already ended, `valid_to` (world time). **Never deletes** (`L-C3`) — the
/// row survives so "what did we believe at T1" still answers.
///
/// The world interval may not invert (#5325): a correction backdated to
/// before this edge's own `valid_from` clamps to it, so the edge ends the
/// instant it began rather than before — `valid_to < valid_from` would match
/// `neighbors_valid_at`'s half-open test at *no* instant, retroactively
/// erasing the old belief from every world-time query while belief-time
/// queries still show it.
pub(crate) fn close_edge(
    conn: &Connection,
    edge_id: i64,
    superseded_at: &str,
    valid_to: &str,
) -> Result<(), ContextError> {
    conn.execute(
        "UPDATE edge SET superseded_at = ?2,
             valid_to = COALESCE(valid_to, MAX(COALESCE(valid_from, ?3), ?3))
         WHERE id = ?1",
        params![edge_id, superseded_at, valid_to],
    )?;
    Ok(())
}

/// End an edge's **world validity** without touching belief.
///
/// The distinction is the whole point of storing two axes. Superseding says
/// "we were wrong, or we replaced this"; ending world validity says "this was
/// true, and then the world changed". A memory anchored to a file that has
/// since been deleted is the second case: the anchor was never a mistake, it
/// simply stopped holding at the moment the file went away. Recording it as a
/// supersession would erase a true past.
///
/// `superseded_at` is left alone, so `as_of` — which reads belief
/// time only (see `as_of_ignores_world_validity_valid_from_valid_to`) — still
/// reports the edge as believed. `valid_at` is what hides it from the present.
///
/// `basis` says what the date rests on, and is stored in the edge's
/// `valid_to_basis` property. A commit's date and a scan's clock are not the
/// same claim, and the date alone cannot say which one it is.
///
/// The world interval may not invert, for the reason [`close_edge`] gives: a
/// date before the edge's own `valid_from` moves up to it.
///
/// An edge that has an end keeps it, with one exception. The other bases say
/// "gone by then", so a `recorded` date that is no later agrees with them and
/// says more. It replaces them.
///
/// Never deletes (`L-C3`): "what was true at T1" must still answer.
pub(crate) fn end_world_validity(
    conn: &Connection,
    edge_id: i64,
    valid_to: &str,
    basis: &str,
) -> Result<bool, ContextError> {
    let changed = conn.execute(
        "UPDATE edge SET
             valid_to = MAX(COALESCE(valid_from, ?2), ?2),
             properties = json_set(COALESCE(properties, '{}'), '$.valid_to_basis', ?3)
         WHERE id = ?1
           AND (valid_to IS NULL
                OR (superseded_at IS NULL
                    AND ?3 = 'recorded'
                    AND ?2 <= valid_to
                    AND COALESCE(json_extract(properties, '$.valid_to_basis'), '')
                        <> 'recorded'))",
        params![edge_id, valid_to, basis],
    )?;
    Ok(changed > 0)
}

/// One anchor edge that is still believed, with the target it names.
#[derive(Debug, Clone)]
pub(crate) struct AnchorRow {
    /// Edge rowid — what [`end_world_validity`] takes.
    pub edge_id: i64,
    /// The anchored node's `uri`, e.g. `file://stella-cli/src/agent.rs`.
    pub uri: String,
    /// The anchoring record's content — a memory's text or an episode's
    /// summary — for reporting which record goes stale.
    pub source: String,
    /// The edge's `valid_from`, or its `recorded_at` when it has none.
    pub held_since: String,
    /// The first instant the target can have gone. See [`ANCHOR_COLUMNS`].
    pub present_at: String,
}

/// What [`anchor_row`] reads.
///
/// The last column is when the target was last known to be there. The writer of
/// a memory looks at the file, so a memory's anchor held when it was recorded. A
/// turn may delete a file it touched before its episode is written, so an
/// episode's anchor is only known to have held when it started.
const ANCHOR_COLUMNS: &str = "e.id, dst.uri, src.content, COALESCE(e.valid_from, e.recorded_at),
    CASE src.kind WHEN 'memory' THEN MAX(COALESCE(e.valid_from, e.recorded_at), e.recorded_at)
                  ELSE COALESCE(e.valid_from, e.recorded_at) END";

fn anchor_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AnchorRow> {
    Ok(AnchorRow {
        edge_id: row.get(0)?,
        uri: row.get(1)?,
        source: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        held_since: row.get(3)?,
        present_at: row.get(4)?,
    })
}

/// Every `rel` anchor still believed *and* still holding in the world.
///
/// Both axes are filtered, and for different reasons: a superseded anchor is
/// one we no longer believe and must not re-end, and an anchor whose world
/// validity already ended is one a previous scan already handled — re-ending it
/// is not merely wasted work, it would move the date the file actually
/// disappeared if `end_world_validity` were ever made unconditional.
///
/// Returned in edge-id order so a scan's report is stable between runs.
pub(crate) fn open_anchors(conn: &Connection, rel: &str) -> Result<Vec<AnchorRow>, ContextError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {ANCHOR_COLUMNS}
         FROM edge e
         JOIN node dst ON dst.id = e.dst_id
         JOIN node src ON src.id = e.src_id
         WHERE e.rel = ?1
           AND e.superseded_at IS NULL
           AND e.valid_to IS NULL
           AND dst.uri IS NOT NULL
         ORDER BY e.id"
    ))?;
    let rows = stmt.query_map(params![rel], anchor_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Each `rel` anchor that is still believed and has ended, with its `valid_to`
/// and the basis of that date. The one that ended last comes first.
///
/// A record can have several anchors to one file, one for each time the file was
/// there. Only the newest is returned, and only when it has ended. A record that
/// was forgotten has none.
pub(crate) fn ended_anchors(
    conn: &Connection,
    rel: &str,
) -> Result<Vec<(AnchorRow, String, Option<String>)>, ContextError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {ANCHOR_COLUMNS}, e.valid_to, json_extract(e.properties, '$.valid_to_basis')
         FROM edge e
         JOIN node dst ON dst.id = e.dst_id
         JOIN node src ON src.id = e.src_id
         WHERE e.rel = ?1
           AND e.superseded_at IS NULL
           AND e.valid_to IS NOT NULL
           AND dst.uri IS NOT NULL
           AND src.superseded_at IS NULL
           AND NOT EXISTS (
                 SELECT 1 FROM edge newer
                  WHERE newer.src_id = e.src_id
                    AND newer.dst_id = e.dst_id
                    AND newer.rel = e.rel
                    AND newer.superseded_at IS NULL
                    AND newer.id > e.id)
         ORDER BY e.valid_to DESC, e.id"
    ))?;
    let rows = stmt.query_map(params![rel], |r| Ok((anchor_row(r)?, r.get(5)?, r.get(6)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Fact edges as believed at a transaction-time instant. `as_of = None` means
/// "currently believed" (`superseded_at IS NULL`); `Some(t)` reconstructs the
/// belief set at `t` — the bi-temporal audit query (`L-C3`).
pub(crate) fn edges_as_of(
    conn: &Connection,
    as_of: Option<&str>,
) -> Result<Vec<EdgeView>, ContextError> {
    let map = |r: &rusqlite::Row<'_>| {
        Ok(EdgeView {
            rel: r.get(0)?,
            src_id: r.get(1)?,
            dst_id: r.get(2)?,
            recorded_at: r.get(3)?,
            superseded_at: r.get(4)?,
            valid_from: r.get(5)?,
            valid_to: r.get(6)?,
            valid_to_basis: r.get(7)?,
        })
    };
    let mut out = Vec::new();
    match as_of {
        None => {
            let mut stmt = conn.prepare(
                "SELECT rel, src_id, dst_id, recorded_at, superseded_at, valid_from, valid_to,
                        json_extract(properties, '$.valid_to_basis')
                 FROM edge WHERE superseded_at IS NULL",
            )?;
            for r in stmt.query_map([], map)? {
                out.push(r?);
            }
        }
        Some(t) => {
            let mut stmt = conn.prepare(
                "SELECT rel, src_id, dst_id, recorded_at, superseded_at, valid_from, valid_to,
                        json_extract(properties, '$.valid_to_basis')
                 FROM edge
                 WHERE recorded_at <= ?1 AND (superseded_at IS NULL OR superseded_at > ?1)",
            )?;
            for r in stmt.query_map(params![t], map)? {
                out.push(r?);
            }
        }
    }
    Ok(out)
}
