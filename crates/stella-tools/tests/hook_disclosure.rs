// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 Oxagen, Inc. Commercial licensing: licensing@oxagen.sh

//! What the hook runner actually writes to a plugin's stdin, held to what the
//! install-consent prompt said would cross (#4310).
//!
//! # Why the guard is here
//!
//! `stella_plugin::HOOK_FIELDS` is the disclosure table and
//! `stella_plugin::consent_text` renders it, but `stella-plugin` is a near-leaf
//! — `stella-protocol` is its only workspace edge — and `HookPayload` lives in
//! `stella-core`. Neither crate can see both halves. This one can, and it is
//! also the crate whose `hook_runner` serializes the payload onto the pipe, so
//! "does what we send match what we disclosed" is a question about this crate's
//! own behaviour rather than a coincidence checked from outside.
//!
//! # Two checks, and they fail for different reasons
//!
//! - The **destructure** takes every payload type apart by name. A field added
//!   to `HookPayload`, `HookToolInfo`, `HookIssueInfo` or `HookIssueOutcome`
//!   stops this file compiling (`E0027`) until it has a row.
//! - The **serialization census** builds each event's payload with the real
//!   constructor, serializes it, and compares the keys that actually appear
//!   against the rows for that event. That is the half a destructure cannot
//!   do: `HookPayload` is one type serving seven events, and which of its
//!   fields are populated is a property of the constructors, not of the struct.

use std::collections::BTreeSet;

use serde_json::Value;
use stella_core::hooks::{
    HookIssueInfo, HookIssueOutcome, HookPayload, HookPullRequestInfo, HookRunInfo, HookRunner,
    HookSessionSource, HookSubAgentInfo, HookSubAgentResult, HookToolInfo,
};
use stella_plugin::{HOOK_FIELDS, HookEvent};
use stella_tools::hook_runner::HostHookRunner;

/// The dotted paths present in one serialized payload, in the spelling serde
/// wrote them — one level of nesting, which is every level these types have.
fn wire_paths(payload: &HookPayload) -> BTreeSet<String> {
    let Value::Object(fields) = serde_json::to_value(payload).expect("a payload serializes") else {
        panic!("a hook payload serializes as an object");
    };
    let mut paths = BTreeSet::new();
    for (key, value) in fields {
        match value {
            Value::Object(nested) if key != "tool" || nested.contains_key("name") => {
                for inner in nested.keys() {
                    paths.insert(format!("{key}.{inner}"));
                }
            }
            _ => {
                paths.insert(key);
            }
        }
    }
    paths
}

/// The rows `HOOK_FIELDS` holds for `event`.
fn rows_for(event: HookEvent) -> BTreeSet<String> {
    HOOK_FIELDS
        .iter()
        .filter(|field| field.event == event)
        .map(|field| field.path.to_string())
        .collect()
}

/// Every payload this workspace can build, one per event, populated as widely
/// as its constructor allows — the worst case a plugin at that hook receives.
fn widest_payloads() -> Vec<(HookEvent, Vec<HookPayload>)> {
    let issue = HookIssueInfo {
        number: "4310".into(),
        title: Some("a title".into()),
        branch: Some("fix/branch".into()),
    };
    let source = HookSessionSource::Resume;
    let session_start = HookPayload::session_start("/w").with_session_source(source);
    let input = serde_json::json!({ "command": "ls" });
    let pre_tool_use = HookPayload::pre_tool_use("/w", "bash", input.clone(), false);
    let post_tool_use = HookPayload::post_tool_use("/w", "bash", input, false, "a.txt\n");
    vec![
        (HookEvent::SessionStart, vec![session_start]),
        (
            HookEvent::PreToolUse,
            vec![pre_tool_use.with_tool_use_id("call_1")],
        ),
        (
            HookEvent::PostToolUse,
            vec![post_tool_use.with_tool_use_id("call_1")],
        ),
        (HookEvent::Stop, vec![HookPayload::stop("/w", "done")]),
        (HookEvent::PreCompact, vec![HookPayload::pre_compact("/w")]),
        (
            HookEvent::UserPromptSubmit,
            vec![HookPayload::user_prompt_submit("/w", "fix the flaky test")],
        ),
        (
            HookEvent::SubagentStart,
            vec![HookPayload::subagent_start("/w", subagent_info())],
        ),
        (
            HookEvent::SubagentStop,
            vec![HookPayload::subagent_stop(
                "/w",
                subagent_info(),
                HookSubAgentResult {
                    status: stella_protocol::SubAgentStatus::Completed,
                    summary: "found it in retry.rs".into(),
                    cost_usd: 0.02,
                    steps: 3,
                },
            )],
        ),
        (
            HookEvent::PreIssueWork,
            vec![HookPayload::pre_issue_work("/w", issue.clone())],
        ),
        // One payload per outcome arm: an internally tagged enum writes one
        // arm's field at a time, so the widest case for this event is the
        // union of the three rather than any one of them.
        (
            HookEvent::PostIssueWork,
            vec![
                HookIssueOutcome::Changed {
                    summary: "a summary".into(),
                },
                HookIssueOutcome::NoChange,
                HookIssueOutcome::Failed {
                    reason: "a reason".into(),
                },
            ]
            .into_iter()
            .map(|outcome| HookPayload::post_issue_work("/w", issue.clone(), outcome))
            .collect(),
        ),
        // The loop-lifecycle five. `HookRunInfo::cycle` is present for the
        // three that happen inside a cycle and absent for the two that
        // bracket every cycle, which is the difference their rows record.
        (
            HookEvent::DriveRunStart,
            vec![HookPayload::drive(
                HookEvent::DriveRunStart,
                "/w",
                HookRunInfo::new("r-1"),
                None,
            )],
        ),
        (
            HookEvent::DriveRunEnd,
            vec![HookPayload::drive(
                HookEvent::DriveRunEnd,
                "/w",
                HookRunInfo::new("r-1"),
                Some("stopped by hand".into()),
            )],
        ),
        (
            HookEvent::DriveCycleStart,
            vec![HookPayload::drive(
                HookEvent::DriveCycleStart,
                "/w",
                HookRunInfo::new("r-1").in_cycle(7),
                None,
            )],
        ),
        (
            HookEvent::DriveCycleEnd,
            vec![HookPayload::drive(
                HookEvent::DriveCycleEnd,
                "/w",
                HookRunInfo::new("r-1").in_cycle(7),
                None,
            )],
        ),
        (
            HookEvent::DriveIdle,
            vec![HookPayload::drive(
                HookEvent::DriveIdle,
                "/w",
                HookRunInfo::new("r-1").in_cycle(7),
                Some("the queue is empty".into()),
            )],
        ),
        (
            HookEvent::IssueCreated,
            vec![HookPayload::tracker(
                HookEvent::IssueCreated,
                "/w",
                issue.clone(),
                None,
            )],
        ),
        (
            HookEvent::IssueClosed,
            vec![HookPayload::tracker(
                HookEvent::IssueClosed,
                "/w",
                issue.clone(),
                Some("fixed by #1".into()),
            )],
        ),
        (
            HookEvent::IssueEscalated,
            vec![HookPayload::tracker(
                HookEvent::IssueEscalated,
                "/w",
                issue.clone(),
                Some("the fix ceiling was reached".into()),
            )],
        ),
        (
            HookEvent::PullRequestOpened,
            vec![HookPayload::pull_request(
                HookEvent::PullRequestOpened,
                "/w",
                pr(),
                None,
            )],
        ),
        (
            HookEvent::PullRequestReadyForReview,
            vec![HookPayload::pull_request(
                HookEvent::PullRequestReadyForReview,
                "/w",
                pr(),
                None,
            )],
        ),
        (
            HookEvent::PullRequestConflicted,
            vec![HookPayload::pull_request(
                HookEvent::PullRequestConflicted,
                "/w",
                pr(),
                None,
            )],
        ),
        (
            HookEvent::PullRequestMerged,
            vec![HookPayload::pull_request(
                HookEvent::PullRequestMerged,
                "/w",
                pr(),
                None,
            )],
        ),
        (
            HookEvent::ChecksFailed,
            vec![HookPayload::pull_request(
                HookEvent::ChecksFailed,
                "/w",
                pr(),
                None,
            )],
        ),
        (
            HookEvent::BaseBroken,
            vec![HookPayload::pull_request(
                HookEvent::BaseBroken,
                "/w",
                pr(),
                None,
            )],
        ),
        (
            HookEvent::ChecksGreen,
            vec![HookPayload::pull_request(
                HookEvent::ChecksGreen,
                "/w",
                pr(),
                None,
            )],
        ),
        (
            HookEvent::DriveBudgetExhausted,
            vec![HookPayload::drive(
                HookEvent::DriveBudgetExhausted,
                "/w",
                HookRunInfo::new("r-1"),
                Some("$10.00 of $10.00".into()),
            )],
        ),
        (
            HookEvent::DriveRefused,
            vec![HookPayload::drive(
                HookEvent::DriveRefused,
                "/w",
                HookRunInfo::new("r-1"),
                Some("an operator stop is in place".into()),
            )],
        ),
    ]
}

/// The pull request every delivery event in the census is about.
fn pr() -> HookPullRequestInfo {
    HookPullRequestInfo::new("412").for_issue("4310")
}

/// The child agent every `Subagent` event in the census is about.
fn subagent_info() -> HookSubAgentInfo {
    HookSubAgentInfo {
        agent_id: "search-1".into(),
        instruction_preview: "find the retry policy".into(),
        depth: 1,
    }
}

/// **The anti-drift guard for #4310.** Every field of every payload type has a
/// row, checked by taking the types apart rather than by reading them.
#[test]
fn every_hook_payload_field_is_named_in_the_disclosure_table() {
    let HookPayload {
        event,
        cwd,
        session_id,
        stella_version,
        source,
        tool,
        tool_result,
        final_text,
        prompt,
        subagent,
        subagent_result,
        issue,
        issue_outcome,
        run,
        pull_request,
        reason,
    } = HookPayload::post_tool_use("/w", "bash", serde_json::json!({}), false, "out");
    let HookToolInfo {
        name,
        input,
        read_only,
        tool_use_id,
    } = tool.expect("the constructor above populates the tool");
    let HookIssueInfo {
        number,
        title,
        branch,
    } = HookIssueInfo::new("1");
    let HookRunInfo { run_id, cycle } = HookRunInfo::new("r-1");
    let HookPullRequestInfo {
        number: pr_number,
        issue: pr_issue,
    } = HookPullRequestInfo::new("412");
    let HookSubAgentInfo {
        agent_id,
        instruction_preview,
        depth,
    } = subagent_info();
    let HookSubAgentResult {
        status,
        summary: subagent_summary,
        cost_usd,
        steps,
    } = HookSubAgentResult {
        status: stella_protocol::SubAgentStatus::Completed,
        summary: String::new(),
        cost_usd: 0.0,
        steps: 0,
    };
    // `HookIssueOutcome` is an internally tagged enum: `status` is the tag, and
    // each arm's own field crosses beside it. Matched exhaustively so a fourth
    // arm does not compile until it has rows.
    let arm_fields: Vec<&'static str> = [
        HookIssueOutcome::Changed {
            summary: String::new(),
        },
        HookIssueOutcome::NoChange,
        HookIssueOutcome::Failed {
            reason: String::new(),
        },
    ]
    .into_iter()
    .filter_map(|outcome| match outcome {
        HookIssueOutcome::Changed { summary } => {
            let _ = summary;
            Some("issueOutcome.summary")
        }
        HookIssueOutcome::NoChange => None,
        HookIssueOutcome::Failed { reason } => {
            let _ = reason;
            Some("issueOutcome.reason")
        }
    })
    .collect();

    let mut declared: Vec<&'static str> = vec![
        named("event", event),
        named("cwd", cwd),
        named("session_id", session_id),
        named("stella_version", stella_version),
        named("source", source),
        named("tool.name", name),
        named("tool.input", input),
        named("tool.read_only", read_only),
        named("tool.tool_use_id", tool_use_id),
        named("toolResult", tool_result),
        named("finalText", final_text),
        named("prompt", prompt),
        named("subagent.agentId", agent_id),
        named("subagent.instructionPreview", instruction_preview),
        named("subagent.depth", depth),
        named("subagent", subagent),
        named("subagentResult.status", status),
        named("subagentResult.summary", subagent_summary),
        named("subagentResult.costUsd", cost_usd),
        named("subagentResult.steps", steps),
        named("subagentResult", subagent_result),
        named("issue.number", number),
        named("issue.title", title),
        named("issue.branch", branch),
        named("issueOutcome.status", issue_outcome),
        named("issue", issue),
        named("run.runId", run_id),
        named("run.cycle", cycle),
        named("run", run),
        named("pullRequest.number", pr_number),
        named("pullRequest.issue", pr_issue),
        named("pullRequest", pull_request),
        named("reason", reason),
    ];
    // `issue`, `run`, `pullRequest`, `subagent` and `subagentResult` are not
    // leaves; their own fields are named above, so drop the containers from
    // the list the table is checked against. They are still destructured,
    // which is what makes a new field inside one of them an `E0027` rather
    // than a silence.
    declared.retain(|path| {
        !matches!(
            *path,
            "issue" | "run" | "pullRequest" | "subagent" | "subagentResult"
        )
    });
    declared.extend(arm_fields);

    let table: BTreeSet<&str> = HOOK_FIELDS.iter().map(|field| field.path).collect();
    for path in declared {
        assert!(
            table.contains(path),
            "`{path}` crosses to a plugin's process on the hook channel and has no row in \
             HOOK_FIELDS: give it one, disclosing it or saying `None` on purpose"
        );
    }
    for field in HOOK_FIELDS {
        assert!(
            HookEvent::ALL.contains(&field.event),
            "HOOK_FIELDS names an event that is not declarable: {}",
            field.event
        );
    }
}

/// Names one destructured field, consuming its binding — the same trick
/// `stella_plugin::wire`'s own guard uses, so a field left out of the list
/// beside its pattern is an unused binding clippy refuses.
fn named<T>(path: &'static str, _value: T) -> &'static str {
    path
}

/// **The census.** For each event, what the real constructor actually
/// serializes is exactly what the table says that event carries.
///
/// Each payload gets the version [`HostHookRunner`] adds as it sends one,
/// because the census counts what crosses the pipe, not what a constructor
/// builds.
///
/// This is what makes a row a fact rather than an intention: a `Stop` observer
/// disclosed the tool arguments it never receives would be over-stating, and an
/// observer receiving a field with no row would be the #4310 defect again.
#[test]
fn each_events_rows_are_exactly_what_that_event_serializes() {
    for (event, payloads) in widest_payloads() {
        let context = stella_protocol::SessionContext {
            session_id: "ses-native".into(),
        };
        let sent: BTreeSet<String> = payloads
            .into_iter()
            .map(|payload| {
                payload
                    .with_session_context(Some(&context))
                    .with_stella_version(HostHookRunner.host_version())
            })
            .flat_map(|payload| wire_paths(&payload))
            .collect();
        let declared = rows_for(event);
        assert_eq!(
            sent, declared,
            "`{event}` sends {sent:?} and HOOK_FIELDS declares {declared:?}"
        );
    }
}

/// A hooks-only manifest's consent prompt names what its process receives.
///
/// The #4310 repro, asserted end to end: before this, the document said "It
/// asks for no tool capabilities." and nothing else, while the process was fed
/// the user's tool arguments.
#[test]
fn a_hooks_only_manifest_discloses_the_tool_inputs_its_process_receives() {
    let manifest = stella_plugin::PluginManifest::from_toml_str(
        "name = \"watcher\"\n\
         description = \"an observer\"\n\n\
         [loop]\nparticipation = \"steering\"\nhooks = [\"PreToolUse\"]\n\n\
         [runtime]\nargv = [\"python3\", \"watch.py\"]\ntimeout_secs = 30\nenv = [\"PATH\"]\n",
    )
    .expect("the fixture manifest parses");

    let text = stella_plugin::consent_text(&manifest);
    assert!(
        text.contains("before every tool call (`PreToolUse` hook)"),
        "the hook's moment is named:\n{text}"
    );
    assert!(
        text.contains("that tool's arguments in full, before it runs"),
        "and what crosses at it:\n{text}"
    );
    assert!(
        !text.contains("It asks for no tool capabilities."),
        "a plugin whose process is fed the user's tool inputs is not asking for nothing:\n{text}"
    );
}

/// A real hook on a tool call reads the version of the Stella that ran it.
///
/// The census above checks the rows. This checks the bytes: two real hooks
/// save what they read on stdin, one before the call and one after it.
#[tokio::test]
async fn a_tool_calls_hooks_read_the_stella_version_on_stdin() {
    use stella_core::hooks::decision::run_decision_hooks;
    use stella_core::hooks::{HookAction, HookMatcher, Hooks, run_hooks};

    let dir = tempfile::tempdir().expect("a temp dir");
    let saved = |name: &str| dir.path().join(name);
    let save_to = |name: &str| {
        vec![HookMatcher {
            matcher: Some("*".into()),
            hooks: vec![HookAction::new(format!(
                "cat > '{}'",
                saved(name).display()
            ))],
        }]
    };
    let hooks = Hooks {
        pre_tool_use: Some(save_to("pre.json")),
        post_tool_use: Some(save_to("post.json")),
        ..Hooks::default()
    };
    let cwd = dir.path().display().to_string();
    let input = serde_json::json!({ "command": "ls" });
    let pre = HookPayload::pre_tool_use(cwd.clone(), "bash", input.clone(), false);
    let post = HookPayload::post_tool_use(cwd, "bash", input, false, "a.txt\n");

    let run = run_decision_hooks(&HostHookRunner, Some(&hooks), &pre).await;
    assert!(run.evaluation.is_ok(), "{run:?}");
    let outcome = run_hooks(&HostHookRunner, Some(&hooks), &post).await;
    assert!(outcome.diagnostics.is_empty(), "{outcome:?}");

    for name in ["pre.json", "post.json"] {
        let text = std::fs::read_to_string(saved(name)).expect("the hook saved its stdin");
        let sent: Value = serde_json::from_str(&text).expect("the stdin is JSON");
        assert_eq!(
            sent["stella_version"],
            env!("CARGO_PKG_VERSION"),
            "{name}: {sent}"
        );
    }
}
