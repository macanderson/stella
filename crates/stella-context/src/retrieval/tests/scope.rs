//! What a domain scope leaves out of a recall, over a real store.
//!
//! The evidence gate is off here (`require_evidence: false`). So the partition
//! is all that can keep a node out. [`super::evidence`] tests what a scope may
//! let in.

use std::collections::HashSet;
use std::sync::Arc;

use contextgraph_types::ContextQuery;
use tempfile::TempDir;

use crate::clock::FixedClock;
use crate::embed::HashEmbedder;
use crate::retrieval::{RecallResult, RecallScope, RecallTuning};
use crate::store::ContextStore;
use crate::writeback::{ContextDelta, EpisodeInput, MemoryInput, TaxonomyDomain, TaxonomySnapshot};

const BILLING: &str = "retry the card processor twice before failing the invoice";
const AUTH: &str = "rotate the signing key every hour and keep the last two";
const UNTAGGED: &str = "keep each commit small enough to read in one sitting";
const RETIRED: &str = "the old mobile client pins an api version";

async fn store() -> (TempDir, ContextStore) {
    let dir = TempDir::new().unwrap();
    let store = ContextStore::open_with(
        dir.path().join("context.db"),
        Arc::new(HashEmbedder::default()),
        FixedClock::shared(1_000),
    )
    .unwrap()
    .with_tuning(RecallTuning {
        require_evidence: false,
        ..RecallTuning::default()
    });
    let memory = |text: &str, domains: &[&str]| {
        MemoryInput::reflection(text, domains.iter().map(|d| (*d).to_owned()))
    };
    store
        .upsert(
            ContextDelta::new()
                .with_memory(memory(BILLING, &["billing"]))
                .with_memory(memory(AUTH, &["auth"]).with_anchors(["src/auth/keys.rs"]))
                .with_memory(memory(UNTAGGED, &[]))
                .with_memory(memory(RETIRED, &["mobile"])),
        )
        .await
        .unwrap();
    (dir, store)
}

fn names(domains: &[&str]) -> Vec<String> {
    domains.iter().map(|d| (*d).to_owned()).collect()
}

/// `mobile` is on a memory and not in the taxonomy: it is a domain a past
/// taxonomy had.
fn scope(query: &[&str]) -> RecallScope {
    RecallScope {
        vocabulary: names(&["auth", "billing"]),
        query: names(query),
    }
}

fn query(anchors: &[&str]) -> ContextQuery {
    // Words from every memory, so each one would be served if it were a
    // candidate.
    let text = format!("{BILLING} {AUTH} {UNTAGGED} {RETIRED}");
    ContextQuery {
        goal: text.clone(),
        query_text: Some(text),
        embedding: None,
        kinds: vec![],
        anchors: names(anchors),
        max_frames: 10,
        max_tokens: 4000,
        as_of: None,
        representation_preferences: vec![],
    }
}

async fn recall(store: &ContextStore, scope: &RecallScope, anchors: &[&str]) -> RecallResult {
    store
        .recall_scoped_excluding(&query(anchors), scope, &HashSet::new())
        .await
        .unwrap()
}

fn bodies(result: &RecallResult) -> HashSet<&str> {
    result
        .frames
        .iter()
        .filter_map(|f| f.content.as_deref())
        .collect()
}

/// The witness. A query about billing leaves the auth memory out.
#[tokio::test]
async fn a_query_that_selects_a_domain_leaves_the_others_out() {
    let (_dir, store) = store().await;
    let result = recall(&store, &scope(&["billing"]), &[]).await;
    assert_eq!(
        bodies(&result),
        HashSet::from([BILLING, UNTAGGED, RETIRED]),
        "the selected domain, the untagged memory, and the one whose only \
         domain the taxonomy has dropped"
    );
    assert_eq!(result.out_of_scope_cut, 1, "and the cut is reported");
}

/// A query that selects nothing, or everything, has narrowed nothing.
#[tokio::test]
async fn an_unnarrowed_query_leaves_nothing_out() {
    let (_dir, store) = store().await;
    for selected in [&[][..], &["auth", "billing"][..]] {
        let result = recall(&store, &scope(selected), &[]).await;
        assert_eq!(bodies(&result).len(), 4, "scope {selected:?}");
        assert_eq!(result.out_of_scope_cut, 0);
    }
}

/// Naming a file beats the partition. The goal picked billing. It also named an
/// auth file. The memory about that file stays in.
#[tokio::test]
async fn a_memory_about_a_named_file_is_exempt_from_the_partition() {
    let (_dir, store) = store().await;
    let result = recall(&store, &scope(&["billing"]), &["src/auth/keys.rs"]).await;
    assert!(bodies(&result).contains(AUTH), "{:?}", bodies(&result));
    assert_eq!(result.out_of_scope_cut, 0);
}

/// A goal names a file by its path. The store keeps the file under a `file://`
/// uri. The two have to match, or the file the goal named is not found.
#[tokio::test]
async fn a_workspace_path_resolves_to_its_file_node() {
    let (_dir, store) = store().await;
    let conn = store.conn();
    let by_path = crate::store::node_ids_for_uris(&conn, &names(&["src/auth/keys.rs"])).unwrap();
    let by_uri =
        crate::store::node_ids_for_uris(&conn, &names(&["file://src/auth/keys.rs"])).unwrap();
    assert_eq!(by_path.len(), 1);
    assert_eq!(by_path, by_uri);
}

/// A file node has no text. It must not take a frame slot of its own. The slot
/// is for what is known about the file.
#[tokio::test]
async fn a_node_with_no_body_never_becomes_a_frame() {
    let (_dir, store) = store().await;
    store
        .upsert(
            ContextDelta::new().with_episode(
                EpisodeInput::new(
                    "moved the key rotation job",
                    "1970-01-01T00:10:00Z",
                    "1970-01-01T00:11:00Z",
                )
                .with_files(["src/auth/keys.rs"]),
            ),
        )
        .await
        .unwrap();
    let mut q = query(&["src/auth/keys.rs"]);
    q.max_frames = 2;
    let result = store.recall(&q).await.unwrap();
    assert_eq!(result.frames.len(), 2);
    for frame in &result.frames {
        let body = frame.content.as_deref().unwrap_or_default();
        assert!(!body.is_empty(), "`{}` has nothing to read", frame.title);
    }
}

/// The cut counts what a reader could miss. A file node has no text, so it was
/// never going to be served.
#[tokio::test]
async fn the_cut_does_not_count_nodes_without_a_body() {
    let (_dir, store) = store().await;
    let auth = TaxonomyDomain {
        name: "auth".into(),
        description: None,
        paths: names(&["src/auth", "src/login"]),
    };
    store
        .upsert(ContextDelta {
            taxonomy: Some(TaxonomySnapshot {
                domains: vec![auth],
            }),
            ..ContextDelta::default()
        })
        .await
        .unwrap();
    let result = recall(&store, &scope(&["billing"]), &[]).await;
    assert_eq!(result.out_of_scope_cut, 1, "the auth memory and no more");
}
