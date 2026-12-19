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
