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

/// The file was read when the memory was written, so it cannot have gone before
/// then. An older commit that deleted it did so in another copy of the
/// repository.
#[tokio::test]
async fn a_memory_anchor_held_when_it_was_written() {
    let (_dir, store) = store_with_anchor(2_000).await;
    assert_eq!(
        store.open_anchors().unwrap()[0].present_at,
        format_rfc3339(WRITTEN)
    );
}

/// A turn can delete a file it touched before its episode is written.
#[tokio::test]
async fn an_episode_anchor_is_known_to_hold_only_at_its_start() {
    let (_dir, store) = store_at(FixedClock::shared(WRITTEN));
    store
        .upsert(
            ContextDelta::new().with_episode(
                EpisodeInput::new(
                    "drop the keys",
                    format_rfc3339(3_000),
                    format_rfc3339(4_000),
                )
                .with_files(["src/keys.rs"]),
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        store.open_anchors().unwrap()[0].present_at,
        format_rfc3339(3_000)
    );
}

/// A pass that ran out of time writes a weak date. A later one that finds the
/// commit can still put it right.
#[tokio::test]
async fn a_recorded_date_replaces_a_weaker_one() {
    for weak in [ValidityEnd::NoLaterThan, ValidityEnd::Observed] {
        let (_dir, store) = store_with_anchor(2_000).await;
        let edge = store.open_anchors().unwrap()[0].edge_id;
        let end = |at, basis| {
            store
                .end_anchor_validity(edge, &format_rfc3339(at), basis)
                .unwrap()
        };
        assert!(end(7_000, weak));
        assert!(!end(6_000, ValidityEnd::NoLaterThan), "not a better source");
        assert!(
            !end(8_000, ValidityEnd::Recorded),
            "the file was gone by 7000, so this is some later deletion"
        );
        assert!(end(6_000, ValidityEnd::Recorded));
        assert!(!end(5_500, ValidityEnd::Recorded), "and that one stands");
        let fact = anchor_facts(&store).remove(0);
        assert_eq!(fact.valid_to, Some(format_rfc3339(6_000)));
        assert_eq!(fact.valid_to_basis, Some(ValidityEnd::Recorded));
    }
}

/// The file is back, as after a switch to another branch and back again. The
/// anchor holds from then, and the time it did not hold stays on record.
#[tokio::test]
async fn an_anchor_starts_again_when_its_file_returns() {
    let (_dir, store) = store_with_anchor(2_000).await;
    let edge = store.open_anchors().unwrap()[0].edge_id;
    assert!(store.ended_anchors().unwrap().is_empty());
    assert!(!store.reopen_anchor(edge, None).unwrap(), "it still holds");

    store
        .end_anchor_validity(edge, &format_rfc3339(3_000), ValidityEnd::NoLaterThan)
        .unwrap();
    let ended = store.ended_anchors().unwrap().remove(0);
    assert_eq!(ended.anchor.path, "src/keys.rs");
    assert_eq!(ended.ended_at, format_rfc3339(3_000));
    assert_eq!(ended.basis, Some(ValidityEnd::NoLaterThan));

    assert!(
        store
            .reopen_anchor(edge, Some(&format_rfc3339(4_000)))
            .unwrap()
    );
    assert!(store.ended_anchors().unwrap().is_empty());
    assert!(!store.reopen_anchor(edge, None).unwrap(), "once is enough");
    assert_eq!(
        store.open_anchors().unwrap()[0].held_since,
        format_rfc3339(4_000)
    );
    let spans: Vec<_> = anchor_facts(&store)
        .into_iter()
        .map(|f| (f.valid_from, f.valid_to))
        .collect();
    assert_eq!(
        spans,
        [
            (Some(format_rfc3339(2_000)), Some(format_rfc3339(3_000))),
            (Some(format_rfc3339(4_000)), None),
        ]
    );
}

/// A file put back with its old date would make two spans that overlap.
#[tokio::test]
async fn a_new_span_starts_no_sooner_than_the_last_one_ended() {
    let (_dir, store) = store_with_anchor(2_000).await;
    let edge = store.open_anchors().unwrap()[0].edge_id;
    store
        .end_anchor_validity(edge, &format_rfc3339(3_000), ValidityEnd::NoLaterThan)
        .unwrap();
    store
        .reopen_anchor(edge, Some(&format_rfc3339(1_000)))
        .unwrap();
    assert_eq!(
        store.open_anchors().unwrap()[0].held_since,
        format_rfc3339(3_000)
    );
}

/// A forgotten memory asks for nothing, so its files are not looked for.
#[tokio::test]
async fn a_forgotten_memory_has_no_anchor_to_start_again() {
    let (_dir, store) = store_with_anchor(2_000).await;
    let edge = store.open_anchors().unwrap()[0].edge_id;
    store
        .end_anchor_validity(edge, &format_rfc3339(3_000), ValidityEnd::Observed)
        .unwrap();
    let memory = store.memory_nodes().unwrap().remove(0);
    store.supersede_node(&memory.public_id).unwrap();
    assert!(store.ended_anchors().unwrap().is_empty());
}
