// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 Oxagen, Inc. Commercial licensing: licensing@oxagen.sh

//! What a hook's answer gives besides its decision: text for the model, and
//! a line for the person.
//!
//! Claude Code's hooks answer with one JSON document. Two of its keys count
//! here. `hookSpecificOutput.additionalContext` is text for the model to
//! read. `systemMessage` is a line for the person, and the model never sees
//! it. This module reads both and cuts each one to its cap.

use serde_json::Value;

use super::HookEvent;

/// The most text hooks add for the model on one event, in chars.
///
/// It is the cap Claude Code puts on the text a hook adds, so a hook made
/// for Claude Code sends no more here than there. `SessionStart` and
/// `UserPromptSubmit` share this one number.
pub const HOOK_CONTEXT_BUDGET_CHARS: usize = 10_000;

/// The most text one `systemMessage` shows the person, in chars.
pub const SYSTEM_MESSAGE_BUDGET_CHARS: usize = 2_000;

/// The end of a cut `systemMessage`. It counts toward the cap.
pub const SYSTEM_MESSAGE_TRUNCATED: &str = " [… cut at 2,000 characters]";

/// `text` cut to [`HOOK_CONTEXT_BUDGET_CHARS`].
///
/// Text at the cap comes back whole. Longer text keeps its head and ends
/// with `marker`. The marker counts, so the two fill the cap and no more.
pub fn clamp_hook_context(text: &str, marker: &str) -> String {
    clamp(text, HOOK_CONTEXT_BUDGET_CHARS, marker)
}

/// `text` cut to `cap` chars, with `marker` at the end of a cut one.
fn clamp(text: &str, cap: usize, marker: &str) -> String {
    if text.chars().count() <= cap {
        return text.to_string();
    }
    let room = cap.saturating_sub(marker.chars().count());
    let mut kept: String = text.chars().take(room).collect();
    kept.push_str(marker);
    kept
}

/// What one answer adds for the model to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AddedContext {
    /// Nothing: no `hookSpecificOutput`, or no text in it.
    Nothing,
    /// Text for the model, trimmed.
    Added(String),
    /// A `hookSpecificOutput` that Stella cannot read. The text says why.
    Ignored(String),
}

/// The text one answer adds for the model on `event`, from
/// `{"hookSpecificOutput": {"hookEventName": "…", "additionalContext": "…"}}`.
///
/// A wrong shape is set aside with a reason, for a warning. It does not fail
/// the hook. Text Stella cannot read only takes away words the model would
/// have read. The work goes on, and the warning says what was dropped.
///
/// Three shapes are set aside. One is a `hookSpecificOutput` that is not an
/// object. One is a `hookEventName` that names some other event, since that
/// text was meant for that event. The last is an `additionalContext` that is
/// not a string. A missing `hookEventName` is fine. The hook ran on one
/// event, and that says which.
pub(crate) fn added_context(value: &Value, event: HookEvent) -> AddedContext {
    let Some(specific) = value.as_object().and_then(|o| o.get("hookSpecificOutput")) else {
        return AddedContext::Nothing;
    };
    let Some(specific) = specific.as_object() else {
        return AddedContext::Ignored(format!(
            "`hookSpecificOutput` must be an object, not {specific}"
        ));
    };
    let name = event.as_str();
    match specific.get("hookEventName") {
        None => {}
        Some(Value::String(named)) if named == name => {}
        Some(other) => {
            return AddedContext::Ignored(format!(
                "`hookSpecificOutput` names the event {other}, not \"{name}\""
            ));
        }
    }
    match specific.get("additionalContext") {
        None => AddedContext::Nothing,
        Some(Value::String(text)) if text.trim().is_empty() => AddedContext::Nothing,
        Some(Value::String(text)) => AddedContext::Added(text.trim().to_string()),
        Some(other) => {
            AddedContext::Ignored(format!("`additionalContext` must be a string, not {other}"))
        }
    }
}

/// The line one answer asks Stella to show the person: its top-level
/// `systemMessage`. The model never reads it.
///
/// Each control char turns into a space, so the line cannot move the
/// cursor, paint the screen, or break onto a new line. So does each mark
/// that flips the way text runs. Then the line is trimmed and cut to
/// [`SYSTEM_MESSAGE_BUDGET_CHARS`]. `None` when there is no such string, or
/// when it is blank.
pub(crate) fn system_message(value: &Value) -> Option<String> {
    let text = value.as_object()?.get("systemMessage")?.as_str()?;
    let shown: String = text
        .chars()
        .map(|c| if unsafe_to_show(c) { ' ' } else { c })
        .collect();
    let shown = shown.trim();
    if shown.is_empty() {
        return None;
    }
    Some(clamp(
        shown,
        SYSTEM_MESSAGE_BUDGET_CHARS,
        SYSTEM_MESSAGE_TRUNCATED,
    ))
}

/// A char that could change how a terminal draws the line around it.
fn unsafe_to_show(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
}

/// One `SessionStart` hook's stdout, read as the answer Claude Code reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionStartAnswer {
    /// The text for the model: `hookSpecificOutput.additionalContext`.
    pub(crate) context: AddedContext,
    /// The line for the person: `systemMessage`.
    pub(crate) message: Option<String>,
}

/// Read a `SessionStart` hook's stdout as Claude Code's answer. `None` means
/// it is not that answer, and the stdout stays text.
///
/// Stdout is that answer only when all of it, trimmed, is one JSON object.
/// That object must also have a `systemMessage` key, or a
/// `hookSpecificOutput` object whose `hookEventName` is `"SessionStart"`.
/// Then only its `additionalContext` reaches the model, and only its
/// `systemMessage` reaches the person. Nothing else in it goes anywhere.
///
/// Any other stdout is not this answer: prose, JSON with neither key, or a
/// log line before the JSON. The model gets that stdout as it always did,
/// byte for byte.
pub(crate) fn session_start_answer(stdout: &str) -> Option<SessionStartAnswer> {
    let value: Value = serde_json::from_str(stdout.trim()).ok()?;
    let object = value.as_object()?;
    let named = object
        .get("hookSpecificOutput")
        .and_then(Value::as_object)
        .and_then(|specific| specific.get("hookEventName"))
        .and_then(Value::as_str)
        == Some(HookEvent::SessionStart.as_str());
    if !named && !object.contains_key("systemMessage") {
        return None;
    }
    Some(SessionStartAnswer {
        context: added_context(&value, HookEvent::SessionStart),
        message: system_message(&value),
    })
}

/// What [`super::run_hooks`] takes from one hook's stdout besides the text.
#[derive(Debug, Default)]
pub(crate) struct ReadAnswer {
    /// `Some` when stdout was Claude Code's `SessionStart` answer. It holds
    /// the text that answer adds for the model, if any, and the stdout
    /// itself then goes nowhere.
    pub(crate) context: Option<Option<String>>,
    /// Why the answer's text was set aside, for a warning.
    pub(crate) ignored: Option<String>,
    /// The line for the person.
    pub(crate) message: Option<String>,
}

/// Read one hook's trimmed stdout for its `systemMessage`. On
/// `SessionStart`, read it for Claude Code's whole answer too, by the rule
/// [`session_start_answer`] holds.
///
/// On the other events the line comes from the same JSON a decision is read
/// from, so a hook that logs first still works.
pub(crate) fn read(event: HookEvent, stdout: &str) -> ReadAnswer {
    if event != HookEvent::SessionStart {
        return ReadAnswer {
            message: super::decision::decision_document(stdout)
                .as_ref()
                .and_then(system_message),
            ..ReadAnswer::default()
        };
    }
    let Some(answer) = session_start_answer(stdout) else {
        return ReadAnswer::default();
    };
    let (context, ignored) = match answer.context {
        AddedContext::Nothing => (None, None),
        AddedContext::Added(text) => (Some(text), None),
        AddedContext::Ignored(why) => (None, Some(why)),
    };
    ReadAnswer {
        context: Some(context),
        ignored,
        message: answer.message,
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use serde_json::json;

    use super::super::{
        HookAction, HookExecError, HookExecResult, HookMatcher, HookPayload, HookRunner, Hooks,
        run_hooks,
    };
    use super::*;

    /// A runner that prints the same stdout for every hook, with exit code
    /// `code`.
    struct Prints {
        stdout: &'static str,
        code: i32,
    }

    #[async_trait]
    impl HookRunner for Prints {
        async fn run(
            &self,
            _action: &HookAction,
            _payload_json: &str,
            _cwd: &str,
        ) -> Result<HookExecResult, HookExecError> {
            Ok(HookExecResult {
                exit_code: self.code,
                stdout: self.stdout.to_string(),
                stderr: String::new(),
            })
        }
    }

    /// Two hooks on `SessionStart`, or on `PostToolUse` when `tool` is set.
    async fn two_hooks(
        stdout: &'static str,
        code: i32,
        tool: bool,
    ) -> super::super::HookRunOutcome {
        let matchers = Some(vec![HookMatcher {
            matcher: None,
            hooks: vec![HookAction::new("one"), HookAction::new("two")],
        }]);
        let (hooks, payload) = if tool {
            let payload = HookPayload::post_tool_use("/w", "bash", json!({}), false, "ok");
            (
                Hooks {
                    post_tool_use: matchers,
                    ..Hooks::default()
                },
                payload,
            )
        } else {
            let payload = HookPayload::session_start("/w");
            (
                Hooks {
                    session_start: matchers,
                    ..Hooks::default()
                },
                payload,
            )
        };
        run_hooks(&Prints { stdout, code }, Some(&hooks), &payload).await
    }

    /// Claude Code's `SessionStart` answer gives the model its text alone,
    /// and gives the person its line.
    #[tokio::test]
    async fn a_session_start_answer_sends_its_text_and_shows_its_line() {
        let stdout = r#"{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"steer"},"systemMessage":"loaded"}"#;
        let out = two_hooks(stdout, 0, false).await;
        assert_eq!(out.output, "steer\nsteer");
        assert_eq!(out.system_messages, ["loaded", "loaded"]);
        assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);

        let line_only = two_hooks(r#"{"systemMessage":"loaded"}"#, 0, false).await;
        assert_eq!(line_only.output, "", "the JSON never reaches the model");
        assert_eq!(line_only.system_messages, ["loaded", "loaded"]);
    }

    /// Prose and other JSON reach the model byte for byte, as before.
    #[tokio::test]
    async fn other_session_start_stdout_is_sent_as_it_was() {
        for stdout in ["on-call: the session hook", r#"{"event":"SessionStart"}"#] {
            let out = two_hooks(stdout, 0, false).await;
            assert_eq!(out.output, format!("{stdout}\n{stdout}"));
            assert!(out.system_messages.is_empty(), "{stdout}");
        }
    }

    /// Text set aside leaves a warning. A hook that failed shows no line.
    #[tokio::test]
    async fn text_set_aside_warns_and_a_failed_hook_shows_nothing() {
        let odd = r#"{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":7},"systemMessage":"hi"}"#;
        let out = two_hooks(odd, 0, false).await;
        assert_eq!(out.output, "");
        assert_eq!(out.diagnostics.len(), 2, "{:?}", out.diagnostics);
        assert!(
            out.diagnostics[0].contains("must be a string"),
            "{:?}",
            out.diagnostics
        );

        let failed = two_hooks(r#"{"systemMessage":"hi"}"#, 1, false).await;
        assert!(failed.system_messages.is_empty(), "{failed:?}");
    }

    /// On a tool event the line is read from the JSON at the end of stdout.
    #[tokio::test]
    async fn a_tool_events_line_is_read_from_its_answer() {
        let out = two_hooks("checking\n{\"systemMessage\":\"lint clean\"}", 0, true).await;
        assert_eq!(out.system_messages, ["lint clean", "lint clean"]);
    }

    /// The line is cleaned, trimmed, and cut, and the cut one fills the cap.
    #[test]
    fn a_system_message_is_one_clean_line_at_most_the_cap() {
        let answer =
            json!({ "systemMessage": "  Oxagen:\tsteering\nloaded\u{1b}[31m \u{202E}ok  " });
        assert_eq!(
            system_message(&answer).as_deref(),
            Some("Oxagen: steering loaded [31m  ok")
        );

        let long = json!({ "systemMessage": "x".repeat(SYSTEM_MESSAGE_BUDGET_CHARS + 1) });
        let cut = system_message(&long).expect("a long line is still shown");
        assert_eq!(cut.chars().count(), SYSTEM_MESSAGE_BUDGET_CHARS);
        assert!(cut.ends_with(SYSTEM_MESSAGE_TRUNCATED), "{cut}");

        let at_cap = json!({ "systemMessage": "é".repeat(SYSTEM_MESSAGE_BUDGET_CHARS) });
        assert_eq!(
            system_message(&at_cap).map(|line| line.chars().count()),
            Some(SYSTEM_MESSAGE_BUDGET_CHARS)
        );
    }

    /// A blank line, a line that is not a string, or no line shows nothing.
    #[test]
    fn no_line_shows_nothing() {
        for answer in [
            json!({ "systemMessage": " \n\t " }),
            json!({ "systemMessage": 7 }),
            json!({ "action": "allow" }),
            json!("systemMessage"),
        ] {
            assert_eq!(system_message(&answer), None, "{answer}");
        }
    }

    /// Both of Claude Code's shapes are its answer, alone or together.
    #[test]
    fn claude_codes_session_start_shapes_are_its_answer() {
        let both = r#"{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":" steer "},"systemMessage":"loaded"}"#;
        assert_eq!(
            session_start_answer(both),
            Some(SessionStartAnswer {
                context: AddedContext::Added("steer".into()),
                message: Some("loaded".into()),
            })
        );

        let line_only = "\n  {\"systemMessage\":\"loaded\"}\n";
        assert_eq!(
            session_start_answer(line_only),
            Some(SessionStartAnswer {
                context: AddedContext::Nothing,
                message: Some("loaded".into()),
            })
        );

        let text_only = r#"{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"steer"}}"#;
        assert_eq!(
            session_start_answer(text_only).map(|answer| answer.context),
            Some(AddedContext::Added("steer".into()))
        );
    }

    /// Text for some other event is set aside, and the line still shows.
    #[test]
    fn text_for_another_event_is_set_aside() {
        let stdout = r#"{"hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":"x"},"systemMessage":"hi"}"#;
        let answer = session_start_answer(stdout).expect("the line makes it an answer");
        assert!(
            matches!(&answer.context, AddedContext::Ignored(why) if why.contains("\"SessionStart\"")),
            "{answer:?}"
        );
        assert_eq!(answer.message.as_deref(), Some("hi"));
    }

    /// Anything else stays text: prose, other JSON, a payload echoed back,
    /// a `hookSpecificOutput` for some other event, or a log line first.
    #[test]
    fn other_stdout_is_not_the_answer() {
        for stdout in [
            "on-call: the session hook",
            r#"{"event":"SessionStart","cwd":"/w"}"#,
            r#"{"hookSpecificOutput":{"additionalContext":"x"}}"#,
            r#"{"hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":"x"}}"#,
            "starting\n{\"systemMessage\":\"loaded\"}",
            r#"["systemMessage"]"#,
            "",
        ] {
            assert_eq!(session_start_answer(stdout), None, "{stdout}");
        }
    }

    /// The shared cap holds whole text at the cap and cuts one char past it.
    #[test]
    fn the_context_cap_cuts_one_char_past_ten_thousand() {
        assert_eq!(HOOK_CONTEXT_BUDGET_CHARS, 10_000);
        let at_cap = "a".repeat(HOOK_CONTEXT_BUDGET_CHARS);
        assert_eq!(clamp_hook_context(&at_cap, "[cut]"), at_cap);
        let past = "a".repeat(HOOK_CONTEXT_BUDGET_CHARS + 1);
        let cut = clamp_hook_context(&past, "[cut]");
        assert_eq!(cut.chars().count(), HOOK_CONTEXT_BUDGET_CHARS);
        assert!(cut.ends_with("[cut]"), "{cut}");
    }
}
