// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 Oxagen, Inc. Commercial licensing: licensing@oxagen.sh

//! A hook's `systemMessage` on the deck: a notice on Stella's silver rail,
//! never a warning, in a row of its own.

use super::*;
use crate::accessible::NOTICE_MARKER;
use crate::render::row::Rail;
use stella_tui_theme::token;

/// The line every test here shows.
const LINE: &str = "Pick the workspace in the Oxagen app.";

fn hook_line() -> AgentEvent {
    AgentEvent::HookMessage {
        event: "Stop".into(),
        message: LINE.into(),
    }
}

/// The witness. The line takes the silver rail Stella's own notes take,
/// behind the notice marker, and no span of it wears a warning or an error
/// tone.
#[test]
fn a_hooks_line_is_a_notice_on_the_host_rail() {
    let mut model = SessionModel::new();
    model.apply(&hook_line());
    assert_eq!(
        model.transcript,
        vec![TranscriptEntry::HookMessage {
            message: LINE.into()
        }]
    );

    let mut out = Vec::new();
    entry_lines(
        &model.transcript[0],
        EntryView::default(),
        false,
        false,
        false,
        80,
        &mut out,
    );
    let rail = out
        .first()
        .and_then(|line| line.spans.first())
        .expect("a row opens with its rail");
    assert_eq!(rail.content.as_ref(), Rail::Host.prefix());
    assert_eq!(rail.style.fg, Some(token::SILVER));
    let text: String = out
        .iter()
        .flat_map(|line| line.spans.iter())
        .map(|span| span.content.as_ref())
        .collect();
    assert!(text.contains(&format!("{NOTICE_MARKER}{LINE}")), "{text}");
    for span in out.iter().flat_map(|line| line.spans.iter()) {
        let tone = span.style.fg;
        assert_ne!(tone, Some(crate::theme::WARNING), "{text}");
        assert_ne!(tone, Some(crate::theme::DANGER), "{text}");
    }
}

/// The model's next words open a row of their own. They never run on into
/// the line a hook wrote.
#[test]
fn the_models_next_words_start_their_own_row() {
    let mut model = SessionModel::new();
    model.apply(&hook_line());
    model.apply(&AgentEvent::Text {
        text: "Done.".into(),
    });
    assert_eq!(
        model.transcript,
        vec![
            TranscriptEntry::HookMessage {
                message: LINE.into()
            },
            TranscriptEntry::Text("Done.".into()),
        ]
    );
}

/// The plain and exported line is `Info`, never `Warn`.
#[test]
fn the_plain_line_is_information_not_a_warning() {
    let line = crate::textline::event_line(&hook_line()).expect("a line");
    assert_eq!(line.tone, crate::textline::Tone::Info);
    assert_eq!(line.body, LINE);
    assert_eq!(line.detail, None);
}
