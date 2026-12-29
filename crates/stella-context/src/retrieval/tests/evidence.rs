//! Store-level witnesses for the evidence gate (#2289).
//!
//! The scenario throughout is the incident quoted on
//! [`crate::retrieval::DEFAULT_RECENCY_WEIGHT`]: a workspace whose store holds five stale
//! notes about deleting test files, asked about something else entirely. On
//! the old behavior those five filled every recall slot on every prompt —
//! `max_frames` was a cap that always filled — and the witness stage went
//! looking for test files to delete. These tests pin the new contract: a
//! frame is recalled iff something ties it to *this* query, and a recall
//! where nothing qualifies returns **zero frames**.
//!
//! Each test forces the arm it means to exercise through `min_coverage`
//! (0.0 pins the fused arm, 1.1-clamped-to-1.0 pins the lexical fallback),
//! because which arm runs depends on the hash embedder's incidental trigram
//! coverage and a witness must not.

use std::sync::Arc;

use tempfile::TempDir;

use crate::clock::FixedClock;
use crate::embed::{
    EmbedError, Embedder, EmbedderFingerprint, Embedding, HashEmbedder, SimilarityPosture,
};
use crate::retrieval::{RecallScope, RecallTuning};
use crate::store::{ContextStore, NodeInput, NodeKind};
use crate::writeback::{ContextDelta, FactAssertion};
use contextgraph_types::ContextQuery;

/// The five stale notes. Every one shares glue ("the", "from") with any
/// English prompt and none shares a distinctive term with [`QUERY`].
const CONTAMINANTS: [&str; 5] = [
    "remove the obsolete unit test files from the fixtures tree",
    "delete the stale golden snapshot files under the fixtures tree",
    "prune the disused integration test files and their helpers",
    "sweep the abandoned property test files out of the crate",
    "clear the orphaned example files from the samples tree",
];

/// An unrelated prompt: shares "the" (glue, df = N) with every contaminant
/// and no distinctive term with any of them.
const QUERY: &str = "restore the deck keybinding for scrollback paging";

/// The workspace's whole domain vocabulary. In production it is
/// `Domains::names()` (`stella-cli/src/memory.rs`), handed to
/// `recall_scoped_excluding` by `ScopedStore::query`.
const VOCABULARY: [&str; 3] = ["retrieval", "tui", "bench"];

fn base_query(goal: &str) -> ContextQuery {
    ContextQuery {
        goal: goal.into(),
        query_text: Some(goal.into()),
        embedding: None,
        kinds: vec![],
        anchors: vec![],
        max_frames: 10,
        max_tokens: 4000,
        as_of: None,
        representation_preferences: vec![],
    }
}

fn tuning(min_coverage: f32, require_evidence: bool) -> RecallTuning {
    RecallTuning {
        min_coverage,
        require_evidence,
        ..RecallTuning::default()
    }
}

async fn contaminated_store(t: RecallTuning) -> (TempDir, ContextStore) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("context.db");
    let store = ContextStore::open_with(
        &path,
        Arc::new(HashEmbedder::default()),
        FixedClock::shared(1_000),
    )
    .unwrap()
    .with_tuning(t);
    let mut delta = ContextDelta::new();
    for (i, text) in CONTAMINANTS.iter().enumerate() {
        delta = delta
            .with_node(NodeInput::new(NodeKind::Artifact, format!("note-{i}")).with_content(*text));
    }
    store.upsert(delta).await.unwrap();
    (dir, store)
}

/// THE witness: five live nodes, an unrelated prompt, and the recall comes
/// back **empty** — where the old behavior filled all five slots with them,
/// on this prompt and every other, forever. The refusals are counted, not
/// silent (`L-C5`).
#[tokio::test]
async fn recall_abstains_when_nothing_ties_the_corpus_to_the_query() {
    let (_dir, store) = contaminated_store(tuning(0.0, true)).await;
    let result = store.recall(&base_query(QUERY)).await.unwrap();
    assert!(
        result.frames.is_empty(),
        "nothing in the store relates to the prompt, so nothing may be \
         recalled; got {} frames",
        result.frames.len()
    );
    assert_eq!(
        result.no_evidence_cut, 5,
        "the refusals are reported, never silent"
    );
}

/// The positive control: add one genuinely related note and the gate admits
/// exactly it — abstention is not blindness.
#[tokio::test]
async fn recall_admits_exactly_the_relevant_node() {
    let (_dir, store) = contaminated_store(tuning(0.0, true)).await;
    store
        .upsert(
            ContextDelta::new().with_node(
                NodeInput::new(NodeKind::Artifact, "deck-lesson")
                    .with_content("the deck keybinding map moved into the scrollback paging state"),
            ),
        )
        .await
        .unwrap();
    let result = store.recall(&base_query(QUERY)).await.unwrap();
    assert_eq!(
        result.frames.len(),
        1,
        "exactly the related note is admitted"
    );
    assert_eq!(result.frames[0].title, "deck-lesson");
    assert_eq!(result.no_evidence_cut, 5, "the contaminants were refused");
}

/// The gated lexical fallback: on a weak-coverage turn the fallback arm used
/// to admit any node matching any term — and every contaminant matches
/// "the". Now a glue-only match is refused there too, and a distinctive one
/// still gets through.
#[tokio::test]
async fn the_lexical_fallback_is_gated_too() {
    let (_dir, store) = contaminated_store(tuning(1.0, true)).await;
    let empty = store.recall(&base_query(QUERY)).await.unwrap();
    assert!(empty.used_lexical_fallback, "the arm this test pins");
    assert!(empty.frames.is_empty(), "glue-only matches admit nothing");
    assert_eq!(empty.no_evidence_cut, 5);

    store
        .upsert(
            ContextDelta::new().with_node(
                NodeInput::new(NodeKind::Artifact, "deck-lesson")
                    .with_content("the deck keybinding map for scrollback paging"),
            ),
        )
        .await
        .unwrap();
    let one = store.recall(&base_query(QUERY)).await.unwrap();
    assert!(one.used_lexical_fallback);
    assert_eq!(one.frames.len(), 1);
    assert_eq!(one.frames[0].title, "deck-lesson");
}

/// The escape hatch: `require_evidence: false` restores the pre-#2289
/// padding byte-for-byte — all five contaminants fill the budget again, and
/// the gate reports nothing because it judged nothing.
#[tokio::test]
async fn the_escape_hatch_restores_the_old_padding() {
    let (_dir, store) = contaminated_store(tuning(0.0, false)).await;
    let result = store.recall(&base_query(QUERY)).await.unwrap();
    assert_eq!(
        result.frames.len(),
        5,
        "with the gate off, the budget fills with whatever exists"
    );
    assert_eq!(result.no_evidence_cut, 0);
}

/// The gate runs **before** the shortlist cut: an inadmissible head cannot
/// displace admissible candidates ranked below the cut window.
///
/// Twelve noise nodes whose text is near-identical to the query — maximal
/// trigram cosine, so they own the top of the fused ranking — but every term
/// they share with the query saturates the corpus (df ≥ 12 of 13 → glue).
/// One quiet node carries the query's `zzzunique` term (df = 1 →
/// distinctive) in otherwise-unrelated text, so it ranks *below* the
/// `max_frames × mmr_candidate_multiple = 8` shortlist. Gate-after-cut would
/// truncate to the eight inadmissible heads, refuse them all, and return
/// empty; gate-before-cut admits exactly the quiet node. This pins the
/// ordering the implementation comment claims.
#[tokio::test]
async fn the_gate_runs_before_the_shortlist_cut_not_after() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("context.db");
    let store = ContextStore::open_with(
        &path,
        Arc::new(HashEmbedder::default()),
        FixedClock::shared(1_000),
    )
    .unwrap()
    .with_tuning(tuning(0.0, true));
    let mut delta = ContextDelta::new();
    for i in 0..12 {
        delta = delta.with_node(
            NodeInput::new(NodeKind::Artifact, format!("noise-{i}")).with_content(format!(
                "pack the context frames to the token budget note {i}"
            )),
        );
    }
    delta = delta.with_node(
        NodeInput::new(NodeKind::Artifact, "ordering-witness")
            .with_content("zzzunique marker for the ordering property"),
    );
    store.upsert(delta).await.unwrap();

    let mut q = base_query("pack the context frames to the token budget zzzunique");
    q.max_frames = 1;
    let result = store.recall(&q).await.unwrap();
    assert_eq!(
        result.frames.len(),
        1,
        "the one admissible candidate must survive the cut"
    );
    assert_eq!(result.frames[0].title, "ordering-witness");
    assert_eq!(
        result.no_evidence_cut, 12,
        "every glue-only head was refused, and reported"
    );
}

/// An anchor is evidence with no lexical overlap at all: the user named the
/// file, and that outranks every heuristic. Its 1-hop graph neighborhood is
/// grounded by the same naming.
#[tokio::test]
async fn anchors_and_their_neighbors_are_admitted_without_term_overlap() {
    let (_dir, store) = contaminated_store(tuning(0.0, true)).await;
    store
        .upsert(
            ContextDelta::new().with_fact(FactAssertion::new(
                NodeInput::new(NodeKind::File, "src/render_grid.rs")
                    .with_uri("file:///repo/src/render_grid.rs")
                    .with_content("owns the double buffer swap cadence"),
                "EXPLAINS",
                NodeInput::new(NodeKind::Concept, "flicker-lesson")
                    .with_content("the flicker came from swapping buffers mid pass"),
            )),
        )
        .await
        .unwrap();
    let mut q = base_query(QUERY);
    q.anchors = vec!["file:///repo/src/render_grid.rs".into()];
    let result = store.recall(&q).await.unwrap();
    let titles: Vec<&str> = result.frames.iter().map(|f| f.title.as_str()).collect();
    assert!(
        titles.contains(&"src/render_grid.rs"),
        "the anchored file is admitted: {titles:?}"
    );
    assert!(
        titles.contains(&"flicker-lesson"),
        "its 1-hop neighbor is admitted: {titles:?}"
    );
    assert_eq!(
        result.frames.len(),
        2,
        "and the contaminants still are not: {titles:?}"
    );
}

/// The contaminated store, additionally domain-tagged: note `i` carries
/// `VOCABULARY[i % 3]`, so `retrieval` owns notes 0 and 3, `tui` owns 1 and 4,
/// `bench` owns 2. No note shares a distinctive term with [`QUERY`], so the
/// **only** channel that can fire in these tests is domain overlap — which is
/// what makes them a clean read on it.
async fn domain_tagged_store() -> (TempDir, ContextStore) {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("context.db");
    let store = ContextStore::open_with(
        &path,
        Arc::new(HashEmbedder::default()),
        FixedClock::shared(1_000),
    )
    .unwrap()
    .with_tuning(tuning(0.0, true));
    let mut delta = ContextDelta::new();
    for (i, text) in CONTAMINANTS.iter().enumerate() {
        delta = delta.with_node(
            NodeInput::new(NodeKind::Artifact, format!("note-{i}"))
                .with_content(*text)
                .with_domains([VOCABULARY[i % VOCABULARY.len()]]),
        );
    }
    store.upsert(delta).await.unwrap();
    (dir, store)
}

fn vocabulary() -> Vec<String> {
    VOCABULARY.iter().map(|d| (*d).to_string()).collect()
}

/// Sharing a domain with a **full-vocabulary** scope is not evidence, because
/// the predicate degenerates: "overlaps the query's domains" becomes "carries
/// any tag at all", which is a fact about the *node*, never about *this
/// query*. Evidence must be query-conditional or it is not evidence.
///
/// This is the shape production had when the rung first shipped — recall got the
/// whole vocabulary and nothing narrowed it — and reflection
/// write-back tags every episode whose turn touched files, so admitting on it
/// re-opened #2289 at full width: the same tagged notes on every prompt,
/// forever.
///
/// Read this together with [`a_narrowed_domain_scope_is_evidence`]: same
/// corpus, same prompt, one variable changed. That is the whole contract.
#[tokio::test]
async fn a_full_vocabulary_domain_scope_is_not_evidence() {
    let (_dir, store) = domain_tagged_store().await;
    let scope = RecallScope {
        vocabulary: vocabulary(),
        query: vocabulary(),
    };
    let result = store
        .recall_scoped_excluding(&base_query(QUERY), &scope, &Default::default())
        .await
        .unwrap();
    let titles: Vec<&str> = result.frames.iter().map(|f| f.title.as_str()).collect();
    assert!(
        result.frames.is_empty(),
        "every note shares a domain with the whole-vocabulary scope, which \
         says nothing about this query; got {titles:?}"
    );
    assert_eq!(
        result.no_evidence_cut, 5,
        "and the refusals are reported, never silent"
    );
}

/// The other half: a scope the query actually **narrowed** is evidence, and
/// admits exactly its own domain.
///
/// Same corpus and same prompt as
/// [`a_full_vocabulary_domain_scope_is_not_evidence`] — only the query scope
/// differs, from the whole vocabulary to one domain of it. Notes 0 and 3 carry
/// `retrieval` and are admitted; the `tui` and `bench` notes belong to other
/// domains and are left out before the gate, despite being just as tagged, just
/// as recent, and just as irrelevant to the prompt. Nothing here has term overlap beyond glue, so domain overlap is the
/// only channel that could have admitted them.
#[tokio::test]
async fn a_narrowed_domain_scope_is_evidence() {
    let (_dir, store) = domain_tagged_store().await;
    let scope = RecallScope {
        vocabulary: vocabulary(),
        query: vec!["retrieval".to_string()],
    };
    let result = store
        .recall_scoped_excluding(&base_query(QUERY), &scope, &Default::default())
        .await
        .unwrap();
    let mut titles: Vec<&str> = result.frames.iter().map(|f| f.title.as_str()).collect();
    titles.sort_unstable();
    assert_eq!(
        titles,
        vec!["note-0", "note-3"],
        "exactly the nodes in the domain THIS query selected"
    );
    assert_eq!(
        result.out_of_scope_cut, 3,
        "the other two domains' notes are left out, and reported"
    );
    assert_eq!(result.no_evidence_cut, 0, "nothing else needed refusing");
}

/// The convenience entry point is not told the vocabulary, so nothing shows that
/// its domains are a narrowing and it cannot admit on domain overlap however the
/// corpus is tagged. A caller that does not know the vocabulary gets the
/// conservative behavior by construction rather than by remembering to ask.
#[tokio::test]
async fn recall_scoped_alone_never_admits_on_domain() {
    let (_dir, store) = domain_tagged_store().await;
    let result = store
        .recall_scoped(&base_query(QUERY), &vocabulary())
        .await
        .unwrap();
    assert!(result.frames.is_empty(), "no vocabulary, no admission");
    assert_eq!(result.no_evidence_cut, 5);
}

/// An embedder that maps every text to the same unit vector and declares
/// [`SimilarityPosture::Semantic`] — the shape a real ONNX/API backend
/// (#2288) will take. Under it, cosine alone admits; the same corpus that
/// [`recall_abstains_when_nothing_ties_the_corpus_to_the_query`] refused
/// under `Surface` is served.
struct ConstEmbedder;

#[async_trait::async_trait]
impl Embedder for ConstEmbedder {
    fn fingerprint(&self) -> EmbedderFingerprint {
        EmbedderFingerprint {
            model_id: "const-test".to_string(),
            revision: "1".to_string(),
            dims: 4,
            normalization: "l2".to_string(),
        }
    }

    async fn embed(&self, texts: &[String]) -> Result<Vec<Embedding>, EmbedError> {
        if texts.is_empty() {
            return Err(EmbedError::EmptyInput);
        }
        let fingerprint = self.fingerprint().id();
        Ok(texts
            .iter()
            .map(|_| Embedding {
                fingerprint: fingerprint.clone(),
                vector: vec![1.0, 0.0, 0.0, 0.0],
            })
            .collect())
    }

    fn similarity_posture(&self) -> SimilarityPosture {
        SimilarityPosture::Semantic {
            admission_floor: 0.5,
        }
    }
}

#[tokio::test]
async fn a_semantic_posture_admits_by_cosine_alone() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("context.db");
    let store = ContextStore::open_with(&path, Arc::new(ConstEmbedder), FixedClock::shared(1_000))
        .unwrap()
        .with_tuning(tuning(0.0, true));
    let mut delta = ContextDelta::new();
    for (i, text) in CONTAMINANTS.iter().enumerate() {
        delta = delta
            .with_node(NodeInput::new(NodeKind::Artifact, format!("note-{i}")).with_content(*text));
    }
    store.upsert(delta).await.unwrap();

    let result = store.recall(&base_query(QUERY)).await.unwrap();
    assert_eq!(
        result.frames.len(),
        5,
        "every node clears the declared floor (cosine 1.0 ≥ 0.5), so the \
         semantic channel admits them all"
    );
    assert_eq!(result.no_evidence_cut, 0);
}
