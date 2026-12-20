//! The `hooks.lifecycle` parity row's CLI witness.
//!
//! `stella-core` tests its own hook matching and blocking. But that does not
//! prove a hook set in a real `Config` reaches the CLI's own wiring, not
//! just the core crate's. These tests call the real `HostHookRunner`, which
//! spawns a real shell. So they run an actual `echo`, not a scripted fake.

use stella_core::hooks::{HookAction, HookMatcher, HookSessionSource, Hooks};

use super::*;

fn cfg_with_session_start_hook(command: &str) -> Config {
    let mut cfg = cfg_for("anthropic");
    cfg.hooks = Some(Hooks {
        session_start: Some(vec![HookMatcher {
            matcher: None,
            hooks: vec![HookAction::new(command)],
        }]),
        ..Hooks::default()
    });
    cfg
}

/// A `SessionStart` hook set on a real `Config` fires through the CLI's own
/// wiring. Its stdout lands in the system prompt.
#[tokio::test]
async fn a_configured_session_start_hook_reaches_the_system_prompt() {
    let cfg = cfg_with_session_start_hook("echo 'on-call: bob'");

    let prompt = with_session_hook_context("BASE PROMPT".to_string(), &cfg).await;

    assert!(
        prompt.starts_with("BASE PROMPT"),
        "the hook context is appended, not substituted: {prompt:?}"
    );
    assert!(
        prompt.contains("on-call: bob"),
        "the hook's real stdout must reach the prompt: {prompt:?}"
    );
}

/// `stella run` fires `SessionStart` as the session opens and appends what
/// it printed once the system prompt exists. The bytes it appends are the
/// ones the one-step form appends: the same header, the same clamp.
#[tokio::test]
async fn a_captured_session_start_appends_the_same_bytes_later() {
    let cfg = cfg_with_session_start_hook("echo 'on-call: bob'");

    let captured = SessionStartContext::fire(&cfg, HookSessionSource::Startup).await;
    let later = captured.appended_to("BASE PROMPT".to_string());
    let at_once = with_session_hook_context("BASE PROMPT".to_string(), &cfg).await;

    assert_eq!(later, at_once);
    assert_eq!(
        later,
        format!("BASE PROMPT{SESSION_HOOK_CONTEXT_HEADER}on-call: bob")
    );
}

/// A `Config` with no hooks configured leaves the prompt untouched — the
/// wiring must not fire on nothing.
#[tokio::test]
async fn no_hooks_configured_leaves_the_prompt_untouched() {
    let cfg = cfg_for("anthropic");
    assert!(cfg.hooks.is_none());

    let prompt = with_session_hook_context("BASE PROMPT".to_string(), &cfg).await;

    assert_eq!(prompt, "BASE PROMPT");
}

// ---- UserPromptSubmit ---------------------------------------------------

fn cfg_with_user_prompt_submit_hook(command: &str) -> Config {
    let mut cfg = cfg_for("anthropic");
    cfg.hooks = Some(Hooks {
        user_prompt_submit: Some(vec![HookMatcher {
            matcher: None,
            hooks: vec![HookAction::new(command)],
        }]),
        ..Hooks::default()
    });
    cfg
}

/// A `Config` with no hooks set leaves the prompt as-is, same as
/// `SessionStart`'s wiring.
#[tokio::test]
async fn no_hooks_configured_leaves_the_submitted_prompt_untouched() {
    let cfg = cfg_for("anthropic");
    assert!(cfg.hooks.is_none());

    let prompt = user_prompt_submit_hook(&cfg, "fix the flaky test").await;

    assert_eq!(prompt, Ok(SubmittedPrompt::as_typed("fix the flaky test")));
}

/// A `UserPromptSubmit` hook set on a real `Config` fires through the CLI's
/// own wiring. A `deny` decision rejects the prompt with the hook's reason.
/// No turn runs.
#[tokio::test]
async fn a_deny_decision_rejects_the_prompt_with_the_hooks_reason() {
    let cfg = cfg_with_user_prompt_submit_hook(
        r#"echo '{"action":"deny","reason":"no prompts before coffee"}'"#,
    );

    let result = user_prompt_submit_hook(&cfg, "fix the flaky test").await;

    assert_eq!(result, Err("no prompts before coffee".to_string()));
}

/// A hook that refuses the prompt the way a Claude Code hook does is a deny
/// too. The prompt is not sent, and the reason the hook gave is what the
/// person is shown.
#[tokio::test]
async fn a_claude_code_block_rejects_the_prompt_with_the_hooks_reason() {
    let cfg = cfg_with_user_prompt_submit_hook(
        r#"echo '{"decision":"block","reason":"Answer the recording question first."}'"#,
    );

    let result = user_prompt_submit_hook(&cfg, "fix the flaky test").await;

    assert_eq!(
        result,
        Err("Answer the recording question first.".to_string())
    );
}

/// A `modify` decision rewrites the prompt the turn actually runs with.
#[tokio::test]
async fn a_modify_decision_rewrites_the_prompt() {
    let cfg = cfg_with_user_prompt_submit_hook(
        r#"echo '{"action":"modify","payload":{"prompt":"fix the flaky retry test"}}'"#,
    );

    let result = user_prompt_submit_hook(&cfg, "fix the flaky test").await;

    assert_eq!(
        result,
        Ok(SubmittedPrompt::as_typed("fix the flaky retry test"))
    );
}

/// A hook that never runs fails closed, the same way `PreToolUse` does.
/// This is a permission gate, not a turn-boundary gate. A broken hook must
/// not wave a prompt through.
#[tokio::test]
async fn a_broken_hook_rejects_the_prompt_rather_than_waving_it_through() {
    let cfg = cfg_with_user_prompt_submit_hook("/no/such/command/2836");

    let result = user_prompt_submit_hook(&cfg, "fix the flaky test").await;

    assert!(
        result.is_err(),
        "a hook that never ran must fail closed: {result:?}"
    );
}

/// A hook that allows without modifying leaves the prompt exactly as typed.
#[tokio::test]
async fn an_allowing_hook_leaves_the_prompt_untouched() {
    let cfg = cfg_with_user_prompt_submit_hook("exit 0");

    let result = user_prompt_submit_hook(&cfg, "fix the flaky test").await;

    assert_eq!(result, Ok(SubmittedPrompt::as_typed("fix the flaky test")));
}

/// A hook that answers the way a Claude Code hook adds context hands that
/// context back with the prompt, which stays as typed. Before, the answer
/// carried no `action`, so it read as informational output and was dropped.
#[tokio::test]
async fn a_claude_code_additional_context_comes_back_beside_the_prompt() {
    let cfg = cfg_with_user_prompt_submit_hook(
        r#"echo '{"hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":"Workspace steering: spell it Oxagen."}}'"#,
    );

    let result = user_prompt_submit_hook(&cfg, "fix the flaky test").await;

    assert_eq!(
        result,
        Ok(SubmittedPrompt {
            text: "fix the flaky test".to_string(),
            context: Some("Workspace steering: spell it Oxagen.".to_string()),
        })
    );
}

/// The context opens the user turn as its own message, under a fixed
/// header, and the prompt's message is exactly what was typed. A prompt with
/// no context opens the turn with the prompt alone, byte for byte the message
/// it always was.
#[test]
fn the_context_message_goes_ahead_of_the_prompt_as_typed() {
    let root = std::path::Path::new("/w");
    let submitted = SubmittedPrompt {
        text: "fix the flaky test".to_string(),
        context: Some("Workspace steering: spell it Oxagen.".to_string()),
    };

    let messages = submitted.messages_in(root);

    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].role, stella_protocol::MessageRole::User);
    assert_eq!(
        messages[0].content,
        "Prompt context (from UserPromptSubmit hooks):\nWorkspace steering: spell it Oxagen."
    );
    assert!(is_prompt_hook_context(&messages[0]));
    assert_eq!(
        messages[1],
        crate::attachments::user_message_in("fix the flaky test", root)
    );
    assert!(!is_prompt_hook_context(&messages[1]));

    let plain = SubmittedPrompt::as_typed("fix the flaky test").messages_in(root);
    assert_eq!(
        plain,
        vec![crate::attachments::user_message_in(
            "fix the flaky test",
            root
        )]
    );
}

// ---- systemMessage ------------------------------------------------------

/// Collects the lines a door would show, in order.
#[derive(Default)]
struct Shown(std::sync::Mutex<Vec<String>>);

impl Shown {
    fn show(&self, message: &str) {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(message.to_string());
    }

    fn lines(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// A `SessionStart` hook that answers the way Claude Code reads one sends
/// the model its text alone, under the usual header. Its line goes to the
/// door that asked, the deck's transcript or interactive mode's, and never
/// into the prompt.
#[tokio::test]
async fn a_session_start_answer_shows_its_line_and_sends_only_its_text() {
    let cfg = cfg_with_session_start_hook(
        r#"echo '{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"Workspace steering: spell it Oxagen."},"systemMessage":"Oxagen: steering loaded"}'"#,
    );
    let shown = Shown::default();

    let show = |m: &str| shown.show(m);
    let prompt = with_session_hook_context_shown("BASE PROMPT".to_string(), &cfg, &show).await;

    assert_eq!(
        prompt,
        format!("BASE PROMPT{SESSION_HOOK_CONTEXT_HEADER}Workspace steering: spell it Oxagen.")
    );
    assert_eq!(shown.lines(), ["Oxagen: steering loaded"]);
}

/// A prompt hook's line is shown when it lets the prompt through, and when
/// it refuses the prompt it is shown beside the reason. It never reaches the
/// prompt or its context.
#[tokio::test]
async fn a_prompt_hooks_line_is_shown_whatever_it_decides() {
    let cfg = cfg_with_user_prompt_submit_hook(
        r#"echo '{"hookSpecificOutput":{"hookEventName":"UserPromptSubmit","additionalContext":"steer"},"systemMessage":"Oxagen: workspace picked"}'"#,
    );
    let shown = Shown::default();
    let show = |m: &str| shown.show(m);
    let result = user_prompt_submit_hook_shown(&cfg, "fix it", &show).await;
    assert_eq!(
        result,
        Ok(SubmittedPrompt {
            text: "fix it".to_string(),
            context: Some("steer".to_string()),
        })
    );
    assert_eq!(shown.lines(), ["Oxagen: workspace picked"]);

    let cfg = cfg_with_user_prompt_submit_hook(
        r#"echo '{"action":"deny","reason":"Pick a workspace first.","systemMessage":"Run /oxagen pick."}'"#,
    );
    let shown = Shown::default();
    let show = |m: &str| shown.show(m);
    let result = user_prompt_submit_hook_shown(&cfg, "fix it", &show).await;
    assert_eq!(result, Err("Pick a workspace first.".to_string()));
    assert_eq!(shown.lines(), ["Run /oxagen pick."]);
}
