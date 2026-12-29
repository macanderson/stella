//! Domain scoping: what one recall is partitioned to, and the two projections
//! the corpus tag map feeds.
//!
//! A scope is two facts: the domains the workspace has, and the domains this
//! query is about. One value cannot stand for both. Read as "the query's
//! domains", the whole vocabulary partitions nothing and matches every tagged
//! node, so a gate that admitted on it admitted the whole corpus.
//!
//! Like [`super::evidence`] and [`super::ranking`], everything here is a pure
//! function over already-loaded rows — the parent owns the one query that
//! loads the map.

use std::collections::{HashMap, HashSet};

use crate::candidates::NodeMeta;

/// The domains one recall is about, against the domains the workspace has.
///
/// - [`query`](Self::query) is what *this* goal selected — in the CLI, the
///   domains owning the workspace files the goal named. It decides everything
///   that varies per turn: what is left out ([`Self::partition`]), what ranks
///   higher (`overlap_ranking`), and what may be admitted on domain overlap
///   (`evidence_ids`).
/// - [`vocabulary`](Self::vocabulary) is every domain the workspace has. It
///   decides nothing by itself. It is what says whether `query` narrowed
///   anything, and which tags on a node still mean something.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecallScope {
    /// Every domain in the workspace's taxonomy. Empty means the caller does
    /// not know one.
    pub vocabulary: Vec<String>,
    /// The domains this query selected. Empty means it selected none, and the
    /// recall then runs over the whole workspace.
    pub query: Vec<String>,
}

impl RecallScope {
    /// A scope for a caller that knows which domains it wants and not what
    /// else the workspace has. It partitions and ranks by `domains`, and never
    /// admits on domain overlap: without a vocabulary, nothing shows that
    /// `domains` is a narrowing.
    pub fn partition_only(domains: &[String]) -> Self {
        Self {
            vocabulary: Vec::new(),
            query: domains.to_vec(),
        }
    }

    /// The domains this recall is confined to, or an empty slice when it is
    /// not confined.
    ///
    /// A query that selected every domain is not confined. It has named a
    /// scope and the scope is the workspace, which is the same as naming none.
    pub(crate) fn partition(&self) -> &[String] {
        let covers_vocabulary =
            !self.vocabulary.is_empty() && self.vocabulary.iter().all(|d| self.query.contains(d));
        if covers_vocabulary { &[] } else { &self.query }
    }
}

/// The domain-overlap **ranking** list: nodes sharing more of the selected
/// domains rank higher, folded into RRF like any other signal.
///
/// Descending overlap, ties on node id. The tiebreak is not cosmetic: `metas`
/// arrives in SQLite's unordered scan order and overlap counts collide
/// constantly (most tagged nodes carry exactly one domain), so ordering by
/// overlap alone would hand equally-tagged nodes a different rank each run,
/// and RRF converts rank directly into score.
pub(crate) fn overlap_ranking(
    metas: &[NodeMeta],
    tags: &HashMap<i64, Vec<String>>,
    selected: &HashSet<&str>,
) -> Vec<i64> {
    if selected.is_empty() {
        return Vec::new();
    }
    let none: Vec<String> = Vec::new();
    let mut scored: Vec<(i64, usize)> = metas
        .iter()
        .filter_map(|m| {
            let overlap = tags
                .get(&m.id)
                .unwrap_or(&none)
                .iter()
                .filter(|d| selected.contains(d.as_str()))
                .count();
            (overlap > 0).then_some((m.id, overlap))
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    scored.into_iter().map(|(id, _)| id).collect()
}

/// The domain **evidence** set: nodes carrying at least one domain the query
/// itself selected.
///
/// Unranked on purpose — admission is a set membership question, and the
/// fusion above has already decided the order. The caller must have cleared
/// [`super::evidence::scope_is_query_conditional`] first; this function does
/// not re-check it, because the check needs both scopes and this needs only
/// one.
pub(crate) fn evidence_ids(
    metas: &[NodeMeta],
    tags: &HashMap<i64, Vec<String>>,
    query: &[String],
) -> Vec<i64> {
    let selected: HashSet<&str> = query.iter().map(String::as_str).collect();
    metas
        .iter()
        .filter(|m| {
            tags.get(&m.id)
                .is_some_and(|t| t.iter().any(|d| selected.contains(d.as_str())))
        })
        .map(|m| m.id)
        .collect()
}
