//! The workspace taxonomy: which domain owns which path.
//!
//! A taxonomy is written whole. Each `stella init` states every domain and
//! every path, so what the new one leaves out has stopped being true. Applying a
//! [`TaxonomySnapshot`] therefore does three things to the store, in the same
//! transaction as the rest of the delta:
//!
//! 1. Each path's owner is a **single-valued** fact, `path —owned_by→ domain`.
//!    A path that moved gets a correction: the old belief is closed and the new
//!    edge links to it with `SUPERSEDES`.
//! 2. An ownership belief the snapshot does not restate is closed. That covers
//!    a path that was dropped, a domain that was dropped, and every edge of the
//!    older `covers_path` relation.
//! 3. The domain tags on a taxonomy path become exactly the domains that list
//!    it. Recall leaves a node out by its tags, so a tag from an old taxonomy
//!    would leave out the wrong ones.
//!
//! Nothing is deleted from the fact history (`L-C3`): `facts_as_of` still
//! answers who owned a path last month.

use std::collections::{BTreeMap, HashSet};

use rusqlite::{Transaction, params};

use crate::error::ContextError;
use crate::store::{
    NodeInput, NodeKind, clear_node_domains, close_edge, tag_node_domains, upsert_domain,
    upsert_node,
};

use super::{FactAssertion, UpsertReceipt, apply_fact};

/// `edge.rel` for path ownership: *this path belongs to that domain*.
pub const OWNED_BY_REL: &str = "owned_by";

/// The relation earlier releases wrote, from a domain to each of its paths. It
/// was many-valued and nothing closed it, so a moved path kept every owner it
/// ever had. A snapshot closes what is left of it.
const COVERS_PATH_REL: &str = "covers_path";

/// One domain of a taxonomy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaxonomyDomain {
    /// The domain's unique name.
    pub name: String,
    /// What the domain is about, when the taxonomy says.
    pub description: Option<String>,
    /// The workspace-relative path prefixes the domain lists.
    pub paths: Vec<String>,
}

/// Every domain a workspace has, in the taxonomy's own order.
///
/// The order decides ownership when two domains list one path: the first one
/// owns it. Both still tag it, because a query about either domain is about
/// that path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaxonomySnapshot {
    /// The domains. Together they are the whole taxonomy.
    pub domains: Vec<TaxonomyDomain>,
}

impl TaxonomySnapshot {
    /// The part of this snapshot that cannot be written, named for the error.
    pub(super) fn unwritable(&self) -> Option<String> {
        if self.domains.iter().any(|d| d.name.trim().is_empty()) {
            return Some("a taxonomy domain with a blank name".into());
        }
        self.domains
            .iter()
            .find(|d| d.paths.iter().any(|p| p.trim().is_empty()))
            .map(|d| format!("a blank path under taxonomy domain `{}`", d.name))
    }

    /// Every path with the domains that list it, in taxonomy order. The first
    /// is the owner.
    fn domains_by_path(&self) -> BTreeMap<&str, Vec<String>> {
        let mut by_path: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for domain in &self.domains {
            for path in &domain.paths {
                let listed = by_path.entry(path).or_default();
                if !listed.contains(&domain.name) {
                    listed.push(domain.name.clone());
                }
            }
        }
        by_path
    }
}

fn domain_node(name: &str) -> NodeInput {
    NodeInput::new(NodeKind::Concept, name)
        .with_uri(format!("domain://{name}"))
        .with_domains([name.to_owned()])
}

fn path_node(path: &str) -> NodeInput {
    NodeInput::new(NodeKind::File, path).with_uri(format!("file://{path}"))
}

/// Write `snapshot` as the workspace's whole taxonomy. See the module doc.
pub(super) fn apply(
    tx: &Transaction<'_>,
    snapshot: &TaxonomySnapshot,
    now: &str,
    receipt: &mut UpsertReceipt,
) -> Result<(), ContextError> {
    for domain in &snapshot.domains {
        upsert_domain(tx, &domain.name, domain.description.as_deref(), now)?;
    }

    let mut owned: HashSet<i64> = HashSet::new();
    for (path, domains) in snapshot.domains_by_path() {
        let Some(owner) = domains.first() else {
            continue;
        };
        let fact = FactAssertion::new(path_node(path), OWNED_BY_REL, domain_node(owner))
            .with_domains([owner.clone()]);
        let src = upsert_node(tx, &fact.subject, now)?;
        let dst = upsert_node(tx, &fact.object, now)?;
        receipt.nodes_upserted += 2;
        receipt.domain_tags_added += tag_node_domains(tx, dst, &fact.object.domains, now)?;
        clear_node_domains(tx, src)?;
        receipt.domain_tags_added += tag_node_domains(tx, src, &domains, now)?;
        apply_fact(tx, &fact, src, dst, now, receipt)?;
        owned.insert(src);
    }

    for belief in live_taxonomy_beliefs(tx)? {
        if belief.rel == OWNED_BY_REL && owned.contains(&belief.path_node) {
            continue;
        }
        close_edge(tx, belief.edge, now, now)?;
        receipt.facts_retracted += 1;
        // A path the taxonomy dropped belongs to no domain any more.
        if !owned.contains(&belief.path_node) {
            clear_node_domains(tx, belief.path_node)?;
        }
    }
    Ok(())
}

/// A live edge of either ownership relation, with the path end named.
struct TaxonomyBelief {
    edge: i64,
    rel: String,
    path_node: i64,
}

fn live_taxonomy_beliefs(tx: &Transaction<'_>) -> Result<Vec<TaxonomyBelief>, ContextError> {
    let mut stmt = tx.prepare(
        "SELECT id, rel, CASE WHEN rel = ?1 THEN src_id ELSE dst_id END
         FROM edge
         WHERE rel IN (?1, ?2) AND superseded_at IS NULL
         ORDER BY id",
    )?;
    let rows = stmt.query_map(params![OWNED_BY_REL, COVERS_PATH_REL], |r| {
        Ok(TaxonomyBelief {
            edge: r.get(0)?,
            rel: r.get(1)?,
            path_node: r.get(2)?,
        })
    })?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}
