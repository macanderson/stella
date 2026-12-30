//! Domains and scope — the normalized tag table, its indexable junctions, and
//! the anti-join that decides which nodes a scoped recall must exclude.
//!
//! Split out of the store module unchanged (#712 deliverable 1).

use rusqlite::{Connection, params};

use crate::error::ContextError;

/// Insert a domain by name (idempotent), optionally setting/refreshing its
/// description. Returns its rowid.
pub(crate) fn upsert_domain(
    conn: &Connection,
    name: &str,
    description: Option<&str>,
    now: &str,
) -> Result<i64, ContextError> {
    if name.trim().is_empty() {
        return Err(ContextError::InvalidInput(
            "domain name must be non-empty".into(),
        ));
    }
    // COALESCE keeps an existing description when a later tag-only write passes
    // None, but lets an explicit definition set or update it.
    let id: i64 = conn.query_row(
        "INSERT INTO domain (name, description, recorded_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(name) DO UPDATE SET
             description = COALESCE(excluded.description, domain.description)
         RETURNING id",
        params![name, description, now],
        |r| r.get(0),
    )?;
    Ok(id)
}

/// Tag a node with domains (auto-creating unknown ones). Returns the number of
/// new tag associations written.
pub(crate) fn tag_node_domains(
    conn: &Connection,
    node_id: i64,
    domains: &[String],
    now: &str,
) -> Result<usize, ContextError> {
    let mut added = 0;
    for name in domains {
        let domain_id = upsert_domain(conn, name, None, now)?;
        added += conn.execute(
            "INSERT INTO node_domains (node_id, domain_id) VALUES (?1, ?2)
             ON CONFLICT(node_id, domain_id) DO NOTHING",
            params![node_id, domain_id],
        )?;
    }
    Ok(added)
}

/// Remove every domain tag from a node.
///
/// For the taxonomy, which states a path's domains whole. [`tag_node_domains`]
/// only adds, and a tag left over from an old taxonomy would keep its node in,
/// or out of, the wrong recalls.
pub(crate) fn clear_node_domains(conn: &Connection, node_id: i64) -> Result<usize, ContextError> {
    Ok(conn.execute(
        "DELETE FROM node_domains WHERE node_id = ?1",
        params![node_id],
    )?)
}

/// Tag an edge/fact with domains (auto-creating unknown ones). Returns the
/// number of new tag associations written.
pub(crate) fn tag_edge_domains(
    conn: &Connection,
    edge_id: i64,
    domains: &[String],
    now: &str,
) -> Result<usize, ContextError> {
    let mut added = 0;
    for name in domains {
        let domain_id = upsert_domain(conn, name, None, now)?;
        added += conn.execute(
            "INSERT INTO edge_domains (edge_id, domain_id) VALUES (?1, ?2)
             ON CONFLICT(edge_id, domain_id) DO NOTHING",
            params![edge_id, domain_id],
        )?;
    }
    Ok(added)
}

/// Every LIVE node's domain names in one scan, sorted per node for stable
/// citation display — the batched form of the old per-node query. Recall
/// runs this once per prompt; one statement per live node was an N+1 whose
/// cost grew with lifetime memory size. Superseded nodes are filtered in
/// SQL (same liveness predicate as [`live_node_metas`](crate::candidates::live_node_metas)): recall only looks up
/// live candidates, so loading dead nodes' tags made the scan grow with
/// historical store size for no reader.
pub(crate) fn domains_by_node(
    conn: &Connection,
) -> Result<std::collections::HashMap<i64, Vec<String>>, ContextError> {
    let mut stmt = conn.prepare(
        "SELECT nd.node_id, d.name FROM node_domains nd
         JOIN domain d ON d.id = nd.domain_id
         JOIN node n ON n.id = nd.node_id
         WHERE n.superseded_at IS NULL
         ORDER BY nd.node_id, d.name",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    let mut out: std::collections::HashMap<i64, Vec<String>> = std::collections::HashMap::new();
    for r in rows {
        let (id, name) = r?;
        out.entry(id).or_default().push(name);
    }
    Ok(out)
}

/// Live node ids a recall partitioned to `partition` leaves out: those tagged
/// with some domain of `vocabulary` and with none in `partition`.
///
/// Two kinds of node are never returned, because nothing says they belong to
/// another domain:
///
/// - an **untagged** node. Most memories are untagged: a lesson that names no
///   domain, an episode from a turn that touched no file the taxonomy covers.
///   Dropping them would silence recall the moment `stella init` writes a
///   taxonomy.
/// - a node whose only tags are **outside the vocabulary**. The taxonomy that
///   gave it those tags is gone, and today's knows nothing about it.
///
/// An empty `vocabulary` means the caller does not know one, and every tag then
/// counts. An empty `partition` leaves nothing out.
///
/// The test runs in SQL rather than by loading every tag and differencing in
/// Rust: a large workspace carries many tags unrelated to this query.
pub(crate) fn node_ids_excluded_by_scope(
    conn: &Connection,
    partition: &[String],
    vocabulary: &[String],
) -> Result<std::collections::HashSet<i64>, ContextError> {
    if partition.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    let marks = |n: usize| std::iter::repeat_n("?", n).collect::<Vec<_>>().join(",");
    let known = if vocabulary.is_empty() {
        String::new()
    } else {
        format!("AND d.name IN ({})", marks(vocabulary.len()))
    };
    let sql = format!(
        "SELECT DISTINCT nd.node_id FROM node_domains nd
         JOIN node n ON n.id = nd.node_id
         JOIN domain d ON d.id = nd.domain_id
         WHERE n.superseded_at IS NULL {known}
           AND nd.node_id NOT IN (
             SELECT nd2.node_id FROM node_domains nd2
             JOIN domain d2 ON d2.id = nd2.domain_id
             WHERE d2.name IN ({})
           )",
        marks(partition.len())
    );
    let mut stmt = conn.prepare(&sql)?;
    let names = vocabulary.iter().chain(partition);
    let rows = stmt.query_map(rusqlite::params_from_iter(names), |r| r.get::<_, i64>(0))?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}
