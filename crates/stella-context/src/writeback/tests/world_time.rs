//! World time on anchors: where each end of the interval comes from.

use super::*;

/// The clock when the store writes. Every world time below differs from it, so
/// a date that came from the clock is visible.
const WRITTEN: i64 = 5_000;

fn anchor_facts(store: &ContextStore) -> Vec<FactView> {
    let mut facts = store.facts_as_of(None).unwrap();
    facts.retain(|f| f.predicate == ANCHOR_REL);
    facts
}

async fn store_with_anchor(held_since: i64) -> (TempDir, ContextStore) {
    let (dir, store) = store_at(FixedClock::shared(WRITTEN));
    let anchor = MemoryAnchor::since("src/keys.rs", format_rfc3339(held_since));
    store
        .upsert(ContextDelta::new().with_memory(
            MemoryInput::reflection("keys rotate hourly", ["auth"]).with_anchors([anchor]),
        ))
        .await
        .unwrap();
    (dir, store)
}

/// An episode's anchors start when the turn started. Without that,
/// the only time on the row is when it was written.
#[tokio::test]
async fn an_episode_anchor_starts_when_the_turn_did() {
    let (_dir, store) = store_at(FixedClock::shared(WRITTEN));
    let started = format_rfc3339(3_000);
    store
        .upsert(
            ContextDelta::new().with_episode(
                EpisodeInput::new("rotate the keys", started.clone(), format_rfc3339(4_000))
                    .with_files(["src/keys.rs"]),
            ),
        )
        .await
        .unwrap();
    let fact = anchor_facts(&store).remove(0);
    assert_eq!(fact.valid_from, Some(started));
    assert_eq!(fact.recorded_at, format_rfc3339(WRITTEN));
}

/// A memory's anchor starts when the caller can show the file existed.
#[tokio::test]
async fn a_memory_anchor_keeps_the_date_its_caller_gave() {
    let (_dir, store) = store_with_anchor(2_000).await;
    assert_eq!(
        anchor_facts(&store)[0].valid_from,
        Some(format_rfc3339(2_000))
    );
    assert_eq!(
        store.open_anchors().unwrap()[0].held_since,
        format_rfc3339(2_000)
    );
}

/// A file can carry a modification time in the future. Recall asks what holds
/// now, so a start past the clock would hide the anchor.
#[tokio::test]
async fn an_anchor_cannot_start_in_the_future() {
    let (_dir, store) = store_with_anchor(WRITTEN + 9_000).await;
    assert_eq!(
        anchor_facts(&store)[0].valid_from,
        Some(format_rfc3339(WRITTEN))
    );
}

/// The end keeps the date it was given and what that date rests on.
#[tokio::test]
async fn an_ended_anchor_says_what_its_end_rests_on() {
    for basis in ValidityEnd::ALL {
        let (_dir, store) = store_with_anchor(2_000).await;
        let edge = store.open_anchors().unwrap()[0].edge_id;
        assert!(
            store
                .end_anchor_validity(edge, &format_rfc3339(2_500), basis)
                .unwrap()
        );
        let fact = anchor_facts(&store).remove(0);
        assert_eq!(fact.valid_to, Some(format_rfc3339(2_500)));
        assert_eq!(fact.valid_to_basis, Some(basis));
    }
}

/// An end before the start would make an interval that holds at no instant.
/// That erases the anchor from the past as well as the present.
#[tokio::test]
async fn an_anchor_cannot_end_before_it_started() {
    let (_dir, store) = store_with_anchor(2_000).await;
    let edge = store.open_anchors().unwrap()[0].edge_id;
    store
        .end_anchor_validity(edge, &format_rfc3339(1_000), ValidityEnd::Recorded)
        .unwrap();
    assert_eq!(
        anchor_facts(&store)[0].valid_to,
        Some(format_rfc3339(2_000))
    );
}
