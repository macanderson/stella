//! Rewriting the taxonomy corrects what the store believed under the old one.

use super::*;

fn snapshot(domains: &[(&str, &[&str])]) -> ContextDelta {
    ContextDelta {
        taxonomy: Some(TaxonomySnapshot {
            domains: domains
                .iter()
                .map(|(name, paths)| TaxonomyDomain {
                    name: (*name).to_owned(),
                    description: None,
                    paths: paths.iter().map(|p| (*p).to_owned()).collect(),
                })
                .collect(),
        }),
        ..ContextDelta::default()
    }
}

fn owners(store: &ContextStore, as_of: Option<&str>) -> Vec<(String, String)> {
    let mut owners: Vec<_> = store
        .facts_as_of(as_of)
        .unwrap()
        .into_iter()
        .filter(|f| f.predicate == OWNED_BY_REL)
        .map(|f| (f.subject, f.object))
        .collect();
    owners.sort();
    owners
}

fn pairs(of: &[(&str, &str)]) -> Vec<(String, String)> {
    of.iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

fn tags(store: &ContextStore, path: &str) -> Vec<String> {
    let conn = store.conn();
    let ids = crate::store::node_ids_for_uris(&conn, &[path.to_owned()]).unwrap();
    crate::store::domains_by_node(&conn)
        .unwrap()
        .remove(&ids[0])
        .unwrap_or_default()
}

/// The witness. A path that moves gets one owner, the new one, and the old
/// belief is closed and linked rather than deleted.
#[tokio::test]
async fn a_moved_path_is_corrected_and_not_given_a_second_owner() {
    let clock = FixedClock::shared(1_000);
    let (_dir, store) = store_at(clock.clone());
    store
        .upsert(snapshot(&[
            ("auth", &["src/keys"]),
            ("billing", &["src/pay"]),
        ]))
        .await
        .unwrap();
    let before = store.clock().now_rfc3339();

    clock.advance(1_000);
    let receipt = store
        .upsert(snapshot(&[
            ("auth", &[]),
            ("billing", &["src/keys", "src/pay"]),
        ]))
        .await
        .unwrap();

    assert_eq!(
        owners(&store, None),
        pairs(&[("src/keys", "billing"), ("src/pay", "billing")])
    );
    assert_eq!(receipt.facts_superseded, 1);
    assert_eq!(receipt.facts_retracted, 0);
    assert_eq!(
        tags(&store, "src/keys"),
        ["billing"],
        "the auth tag is gone"
    );
    assert_eq!(
        owners(&store, Some(&before)),
        pairs(&[("src/keys", "auth"), ("src/pay", "billing")]),
        "what was believed before the move still answers"
    );
    let linked: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM edge new JOIN edge old ON old.id = new.supersedes
              WHERE new.rel = 'owned_by' AND new.superseded_at IS NULL
                AND old.superseded_at IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(linked, 1, "the new belief names the one it replaced");
}

/// A path the new taxonomy leaves out has no owner and no tag.
#[tokio::test]
async fn a_dropped_path_loses_its_owner_and_its_tag() {
    let clock = FixedClock::shared(1_000);
    let (_dir, store) = store_at(clock.clone());
    store
        .upsert(snapshot(&[("auth", &["src/keys", "src/login"])]))
        .await
        .unwrap();
    clock.advance(1_000);
    let receipt = store
        .upsert(snapshot(&[("auth", &["src/login"])]))
        .await
        .unwrap();
    assert_eq!(receipt.facts_retracted, 1);
    assert_eq!(owners(&store, None), pairs(&[("src/login", "auth")]));
    assert!(tags(&store, "src/keys").is_empty());
}

/// Writing the same taxonomy again changes nothing, with a path two domains
/// list included. The first domain to list it owns it, and both tag it.
#[tokio::test]
async fn an_unchanged_taxonomy_writes_no_beliefs() {
    let clock = FixedClock::shared(1_000);
    let (_dir, store) = store_at(clock.clone());
    let same = || snapshot(&[("auth", &["src/shared"]), ("billing", &["src/shared"])]);
    store.upsert(same()).await.unwrap();
    clock.advance(1_000);
    let receipt = store.upsert(same()).await.unwrap();
    assert_eq!(
        (
            receipt.facts_asserted,
            receipt.facts_superseded,
            receipt.facts_retracted
        ),
        (0, 0, 0)
    );
    assert_eq!(owners(&store, None), pairs(&[("src/shared", "auth")]));
    assert_eq!(tags(&store, "src/shared"), ["auth", "billing"]);
}

/// Earlier releases wrote a many-valued `covers_path` edge per domain and never
/// closed one. The first snapshot closes them all.
#[tokio::test]
async fn the_older_relation_is_closed() {
    let clock = FixedClock::shared(1_000);
    let (_dir, store) = store_at(clock.clone());
    let mut old = ContextDelta::new();
    for domain in ["auth", "billing"] {
        let mut fact = FactAssertion::new(
            NodeInput::new(NodeKind::Concept, domain).with_uri(format!("domain://{domain}")),
            "covers_path",
            NodeInput::new(NodeKind::File, "src/keys")
                .with_uri("file://src/keys")
                .with_domains([domain]),
        );
        fact.multivalued = true;
        old = old.with_fact(fact);
    }
    store.upsert(old).await.unwrap();

    clock.advance(1_000);
    let receipt = store
        .upsert(snapshot(&[("billing", &["src/keys"])]))
        .await
        .unwrap();
    assert_eq!(receipt.facts_retracted, 2);
    let live = store.facts_as_of(None).unwrap();
    assert_eq!(live.len(), 1, "{live:?}");
    assert_eq!(owners(&store, None), pairs(&[("src/keys", "billing")]));
    assert_eq!(tags(&store, "src/keys"), ["billing"]);
}

#[tokio::test]
async fn a_blank_path_is_refused_before_anything_is_written() {
    let (_dir, store) = store_at(FixedClock::shared(1_000));
    let err = store
        .upsert(snapshot(&[("auth", &["src/keys", " "])]))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("auth"), "{err}");
    assert!(store.facts_as_of(None).unwrap().is_empty());
}
