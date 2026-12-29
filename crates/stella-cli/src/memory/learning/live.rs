//! The lessons a turn really learned: the ones the store kept live.

use stella_context::UpsertReceipt;

use crate::memory::ReflectionLesson;

/// Keep the lessons whose memory is live, and return their ids in the same
/// order.
///
/// `SessionMemory::retain_unforgotten` matches a lesson against what a person
/// forgot, and it can miss: it reads a different file, and the read can fail.
/// The store still refuses to bring the memory back, and says so. Such a lesson
/// was not learned, so it is not announced and does not reach the mining log.
pub(super) fn retain_live(
    novel: &mut Vec<ReflectionLesson>,
    receipt: &UpsertReceipt,
) -> Vec<String> {
    let is_live = |id: &&String| !receipt.suppressed_memory_node_ids.contains(id);
    let mut ids = receipt.memory_node_ids.iter();
    novel.retain(|_| ids.next().as_ref().is_none_or(is_live));
    receipt
        .memory_node_ids
        .iter()
        .filter(is_live)
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lesson(text: &str) -> ReflectionLesson {
        serde_json::from_value(serde_json::json!({"lesson": text, "domains": []})).unwrap()
    }

    #[test]
    fn a_lesson_the_store_kept_suppressed_is_not_reported() {
        let mut novel = vec![lesson("one"), lesson("forgotten"), lesson("three")];
        let receipt = UpsertReceipt {
            memory_node_ids: ["n1", "n2", "n3"].map(str::to_owned).to_vec(),
            suppressed_memory_node_ids: vec!["n2".to_owned()],
            ..UpsertReceipt::default()
        };
        assert_eq!(retain_live(&mut novel, &receipt), ["n1", "n3"]);
        let kept: Vec<&str> = novel.iter().map(|l| l.lesson.as_str()).collect();
        assert_eq!(kept, ["one", "three"]);
    }
}
