// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 Oxagen, Inc. Commercial licensing: licensing@oxagen.sh

//! One line for a hook's `systemMessage`.

use super::{EventLine, Tone};

/// A hook's line for the person, drawn as a plain notice.
///
/// `Info`, never `Warn`: the line is news from a hook the person set up, and
/// nothing went wrong. The glyph is the marker Stella's own notices wear.
#[must_use]
pub fn hook_message(message: &str) -> EventLine {
    EventLine {
        glyph: "\u{25b8}",
        tone: Tone::Info,
        strong: false,
        body: message.to_string(),
        detail: None,
    }
}
