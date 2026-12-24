// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 Oxagen, Inc. Commercial licensing: licensing@oxagen.sh

//! The JSON a hook command reads on stdin, and the shapes inside it.
//!
//! One struct for every event rather than one per event, because a hook is a
//! shell command reading a document: a consumer that had to know which payload
//! type it held before it could find `cwd` would be harder to write than one
//! that reads a field and finds it absent. Every field is optional except
//! [`HookPayload::event`] and [`HookPayload::cwd`], and which of them an event
//! writes is pinned from outside — `stella_plugin::wire::disclosure`'s table
//! names them, and `stella-tools`'s `hook_disclosure` suite asserts the two
//! agree in both directions.

use serde::{Deserialize, Serialize};

use stella_protocol::hook::HookEvent;

/// The tool a `PreToolUse`/`PostToolUse` hook fires for (TS: `HookPayload["tool"]`),
/// plus the advertised metadata a permission-deciding hook needs (#2684).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookToolInfo {
    pub name: String,
    pub input: serde_json::Value,
    /// The tool's advertised `read_only` bit, from its
    /// [`stella_protocol::ToolSchema`] — `false` for a tool the executor
    /// does not advertise, the cautious direction. The one metadata field
    /// that exists today; the #2716 `ToolContract` fields join here when
    /// they land. `default` so a payload written before this field existed
    /// still deserializes.
    #[serde(default)]
    pub read_only: bool,
    /// The engine's id for this call: its `call_id` without the data only the
    /// provider reads ([`stella_protocol::ToolCall::public_id`]).
    /// `PreToolUse` and `PostToolUse` for one call carry the same value, and
    /// an MCP `tools/call` sends it in `_meta`. Absent from a payload built
    /// before the field existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_use_id: Option<String>,
}

/// The JSON payload fed to a hook command on stdin (TS: `HookPayload`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookPayload {
    pub event: HookEvent,
    pub cwd: String,
    /// Native session identity shared with model requests. An event from the
    /// self-driving loop names its drive here, when a drive is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// The version of the Stella that runs the hook, just as Cargo
    /// writes it: `0.9.540`, not `v0.9.540`. It is on every event. The
    /// chain sets it from [`super::HookRunner::host_version`] as the
    /// payload goes out, so no maker of a payload sets it.
    ///
    /// **Ship this field with its two features, and never apart.** A hook
    /// that sees it knows three things. This Stella adds the
    /// `additionalContext` of a `UserPromptSubmit` answer to the turn. It
    /// shows a hook's `systemMessage` to the person. And it reads the
    /// `SessionStart` answer Claude Code reads. Oxagen's hooks answer in
    /// those shapes only when this field is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stella_version: Option<String>,
    /// Present for `SessionStart` when the host knows how the session
    /// began: `startup` for a new one, `resume` for one continued by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<HookSessionSource>,
    /// Present for `PreToolUse` / `PostToolUse`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<HookToolInfo>,
    /// Present for `PostToolUse`: the result string the tool returned —
    /// `ToolOutput::Ok`'s content or `ToolOutput::Error`'s message, whole.
    /// Nothing clips it, so a hook matching a tool that returns a large body
    /// receives that whole body on stdin; a hook author who only wants a
    /// summary must truncate on their own side.
    #[serde(rename = "toolResult", skip_serializing_if = "Option::is_none")]
    pub tool_result: Option<String>,
    /// Present for `Stop`: the text the turn is about to complete with,
    /// whole — the same unclipped posture as `tool_result`, and for the
    /// same reason: what a hook can afford to read is the hook's call.
    #[serde(rename = "finalText", default, skip_serializing_if = "Option::is_none")]
    pub final_text: Option<String>,
    /// Present for `UserPromptSubmit`: the prompt the user just typed,
    /// whole — the same unclipped posture as `final_text`, before any turn
    /// exists to clip it against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// Present for `SubagentStart` / `SubagentStop`: which child turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent: Option<HookSubAgentInfo>,
    /// Present for `SubagentStop`: how that child's turn ended.
    #[serde(
        rename = "subagentResult",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub subagent_result: Option<HookSubAgentResult>,
    /// Present for `PreIssueWork` / `PostIssueWork`: which issue the
    /// self-driving loop is about to work, or has just worked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<HookIssueInfo>,
    /// Present for `PostIssueWork`: how the work unit ended.
    #[serde(
        rename = "issueOutcome",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub issue_outcome: Option<HookIssueOutcome>,
    /// Present for the loop-lifecycle events: which run, and which cycle
    /// inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<HookRunInfo>,
    /// Present for the pull-request and check events: which pull request.
    #[serde(
        rename = "pullRequest",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pull_request: Option<HookPullRequestInfo>,
    /// Why, in the loop's own words — why a run ended, why the loop is idle,
    /// why it refused to run, why an issue was escalated or closed.
    ///
    /// Prose for a person, and the *event name* is what a subscriber branches
    /// on. That split is why `ChecksFailed` and `BaseBroken` are two events
    /// rather than one carrying a reason: a decision a consumer has to make
    /// belongs in the vocabulary, not in a string it has to parse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl HookPayload {
    /// Attach the engine's captured identity without changing the event data.
    pub fn with_session_context(
        mut self,
        context: Option<&stella_protocol::SessionContext>,
    ) -> Self {
        self.session_id = context.map(|context| context.session_id.clone());
        self
    }

    /// Name the Stella that runs the hook. `None` leaves the field out.
    ///
    /// The two hook chains call this on each payload they send, with
    /// [`super::HookRunner::host_version`]. A caller never needs to.
    #[must_use]
    pub fn with_stella_version(mut self, version: Option<&str>) -> Self {
        self.stella_version = version.map(str::to_owned);
        self
    }

    /// Name the tool call this payload is about. A payload with no tool is
    /// returned as it was.
    #[must_use]
    pub fn with_tool_use_id(mut self, tool_use_id: impl Into<String>) -> Self {
        if let Some(tool) = self.tool.as_mut() {
            tool.tool_use_id = Some(tool_use_id.into());
        }
        self
    }

    /// A payload carrying only the event and the workspace — the shape
    /// every non-tool event shares.
    fn bare(event: HookEvent, cwd: String) -> Self {
        Self {
            event,
            cwd,
            session_id: None,
            stella_version: None,
            source: None,
            tool: None,
            tool_result: None,
            final_text: None,
            prompt: None,
            subagent: None,
            subagent_result: None,
            issue: None,
            issue_outcome: None,
            run: None,
            pull_request: None,
            reason: None,
        }
    }

    /// A `SessionStart` payload — no tool, no result.
    pub fn session_start(cwd: impl Into<String>) -> Self {
        Self::bare(HookEvent::SessionStart, cwd.into())
    }

    /// Say how the session began, on a `SessionStart` payload.
    #[must_use]
    pub fn with_session_source(mut self, source: HookSessionSource) -> Self {
        self.source = Some(source);
        self
    }

    /// A `PreToolUse` payload for the given tool call. `read_only` is the
    /// tool's advertised bit from its schema (#2684).
    pub fn pre_tool_use(
        cwd: impl Into<String>,
        name: impl Into<String>,
        input: serde_json::Value,
        read_only: bool,
    ) -> Self {
        Self {
            tool: Some(HookToolInfo {
                name: name.into(),
                input,
                read_only,
                tool_use_id: None,
            }),
            ..Self::bare(HookEvent::PreToolUse, cwd.into())
        }
    }

    /// A `PostToolUse` payload for the given tool call and its result.
    pub fn post_tool_use(
        cwd: impl Into<String>,
        name: impl Into<String>,
        input: serde_json::Value,
        read_only: bool,
        tool_result: impl Into<String>,
    ) -> Self {
        Self {
            tool: Some(HookToolInfo {
                name: name.into(),
                input,
                read_only,
                tool_use_id: None,
            }),
            tool_result: Some(tool_result.into()),
            ..Self::bare(HookEvent::PostToolUse, cwd.into())
        }
    }

    /// A `Stop` payload carrying the text the turn is about to complete
    /// with.
    pub fn stop(cwd: impl Into<String>, final_text: impl Into<String>) -> Self {
        Self {
            final_text: Some(final_text.into()),
            ..Self::bare(HookEvent::Stop, cwd.into())
        }
    }

    /// A `PreCompact` payload — the event and the workspace, nothing else.
    pub fn pre_compact(cwd: impl Into<String>) -> Self {
        Self::bare(HookEvent::PreCompact, cwd.into())
    }

    /// A `UserPromptSubmit` payload carrying the prompt the user just typed.
    pub fn user_prompt_submit(cwd: impl Into<String>, prompt: impl Into<String>) -> Self {
        Self {
            prompt: Some(prompt.into()),
            ..Self::bare(HookEvent::UserPromptSubmit, cwd.into())
        }
    }

    /// A `SubagentStart` payload — the child about to run.
    pub fn subagent_start(cwd: impl Into<String>, subagent: HookSubAgentInfo) -> Self {
        Self {
            subagent: Some(subagent),
            ..Self::bare(HookEvent::SubagentStart, cwd.into())
        }
    }

    /// A `SubagentStop` payload — the same child, plus how its turn ended.
    pub fn subagent_stop(
        cwd: impl Into<String>,
        subagent: HookSubAgentInfo,
        result: HookSubAgentResult,
    ) -> Self {
        Self {
            subagent: Some(subagent),
            subagent_result: Some(result),
            ..Self::bare(HookEvent::SubagentStop, cwd.into())
        }
    }

    /// A `PreIssueWork` payload — the issue the loop is about to work.
    ///
    /// No outcome, because nothing has happened yet: this is the payload a
    /// hook reads to decide whether the work should happen at all.
    pub fn pre_issue_work(cwd: impl Into<String>, issue: HookIssueInfo) -> Self {
        Self {
            issue: Some(issue),
            ..Self::bare(HookEvent::PreIssueWork, cwd.into())
        }
    }

    /// A `PostIssueWork` payload — the same issue, plus how it went.
    pub fn post_issue_work(
        cwd: impl Into<String>,
        issue: HookIssueInfo,
        outcome: HookIssueOutcome,
    ) -> Self {
        Self {
            issue: Some(issue),
            issue_outcome: Some(outcome),
            ..Self::bare(HookEvent::PostIssueWork, cwd.into())
        }
    }

    /// A loop-lifecycle payload: which run, which cycle, and why where there
    /// is a why.
    ///
    /// One constructor for the five, taking the event, because they differ in
    /// nothing else — five near-identical functions would be five places for
    /// the `run` field to be forgotten. The caller names the event, and
    /// [`HookEvent::in_turn`] is what stops an in-turn one being passed here:
    /// a `SessionStart` carrying a run id is a payload no disclosure row
    /// describes, and the census test in `stella-tools` fails on it.
    pub fn drive(
        event: HookEvent,
        cwd: impl Into<String>,
        run: HookRunInfo,
        reason: Option<String>,
    ) -> Self {
        Self {
            run: Some(run),
            reason,
            ..Self::bare(event, cwd.into())
        }
    }

    /// A tracker payload: which issue, and why where there is a why.
    ///
    /// `IssueCreated` has no reason — the issue's own body is the reason, and
    /// it is one tracker read away — while `IssueClosed` and `IssueEscalated`
    /// carry the loop's own words for what it decided.
    pub fn tracker(
        event: HookEvent,
        cwd: impl Into<String>,
        issue: HookIssueInfo,
        reason: Option<String>,
    ) -> Self {
        Self {
            issue: Some(issue),
            reason,
            ..Self::bare(event, cwd.into())
        }
    }

    /// A pull-request or check payload: which pull request, and why where
    /// there is a why.
    pub fn pull_request(
        event: HookEvent,
        cwd: impl Into<String>,
        pull_request: HookPullRequestInfo,
        reason: Option<String>,
    ) -> Self {
        Self {
            pull_request: Some(pull_request),
            reason,
            ..Self::bare(event, cwd.into())
        }
    }
}

/// How a session began, for [`HookEvent::SessionStart`].
///
/// A recorder reads it to tell a continued session from a new one, the way
/// it does for Claude Code's `source`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookSessionSource {
    /// A new session.
    Startup,
    /// A session continued by its id (`stella run --resume`).
    Resume,
}

/// The child turn a `SubagentStart`/`SubagentStop` hook observes.
///
/// Present on both events, unlike [`HookToolInfo`]/[`HookSubAgentResult`]'s
/// pre/post split: `agent_id` is how a subscriber pairs a `SubagentStop`
/// back to the `SubagentStart` that opened it, so both need to carry it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookSubAgentInfo {
    /// Stable id for this child, unique within the parent turn — the same
    /// identifier [`stella_protocol::SubAgentPhase::agent_id`] carries.
    #[serde(rename = "agentId")]
    pub agent_id: String,
    /// The child's task, truncated for display — never the full prompt, on
    /// the same posture as the `Started` `AgentEvent`.
    #[serde(rename = "instructionPreview")]
    pub instruction_preview: String,
    /// Nesting depth: `1` for a child of the top-level turn.
    pub depth: u8,
}

/// How a child's turn ended, for [`HookEvent::SubagentStop`].
///
/// Mirrors the fields of [`stella_protocol::SubAgentPhase::Finished`] a
/// subscriber can actually act on — not `truncated`/`absorbed_messages`,
/// which describe the parent's bookkeeping rather than the child's outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookSubAgentResult {
    /// Whether the child reached a clean final answer, aborted at a step
    /// boundary, or was refused before its first model call.
    pub status: stella_protocol::SubAgentStatus,
    /// The report handed back to the parent.
    pub summary: String,
    /// The child's total spend, already settled into the parent's budget.
    #[serde(rename = "costUsd")]
    pub cost_usd: f64,
    /// Model calls the child made.
    pub steps: usize,
}

/// The run a loop-lifecycle event belongs to, as a hook sees it.
///
/// [`HookIssueInfo`]'s discipline, for the other identity: the run id is
/// always present because it is what every other record of the run is keyed
/// by, and everything else is what the loop happened to have in hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookRunInfo {
    /// The run's identifier, as `stella self-driving runs` prints it.
    #[serde(rename = "runId")]
    pub run_id: String,
    /// Which cycle of that run, for the cycle events. Absent for the run
    /// events themselves, which bracket every cycle rather than sitting in
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<u64>,
}

impl HookRunInfo {
    /// The run alone — the shape a caller outside any cycle can always build.
    pub fn new(run_id: impl Into<String>) -> Self {
        Self {
            run_id: run_id.into(),
            cycle: None,
        }
    }

    /// The run, and which cycle of it this is.
    #[must_use]
    pub fn in_cycle(mut self, cycle: u64) -> Self {
        self.cycle = Some(cycle);
        self
    }
}

/// The pull request a delivery event is about, as a hook sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookPullRequestInfo {
    /// The pull request's number, as the forge spells it. Always present.
    pub number: String,
    /// The issue it settles, when the loop already had it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
}

impl HookPullRequestInfo {
    /// The identifier alone.
    pub fn new(number: impl Into<String>) -> Self {
        Self {
            number: number.into(),
            issue: None,
        }
    }

    /// The pull request, and the issue it settles.
    #[must_use]
    pub fn for_issue(mut self, issue: impl Into<String>) -> Self {
        self.issue = Some(issue.into());
        self
    }
}

/// The issue a self-driving work unit is about, as a hook sees it.
///
/// # Why the identifier and nothing else is guaranteed
///
/// Only [`Self::number`] is always present. The other fields are values the
/// loop has read from the tracker. A hook that needs more can fetch them with
/// `gh issue view`. Hooks that need no more fields pay for no extra read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookIssueInfo {
    /// The issue number, as the tracker spells it. Always present — it is the
    /// identity everything else about the work unit hangs off.
    pub number: String,
    /// The issue's title, when the loop already had it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The branch the work would land on, when it is already decided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

impl HookIssueInfo {
    /// The identifier alone — the shape a caller that has read nothing else
    /// can always build.
    pub fn new(number: impl Into<String>) -> Self {
        Self {
            number: number.into(),
            title: None,
            branch: None,
        }
    }
}

/// How a work unit ended, for [`HookEvent::PostIssueWork`].
///
/// Three arms rather than a boolean, because a consumer's next move differs
/// for each: `Changed` means there is a branch to review, `NoChange` means the
/// issue is still open and untouched, and `Failed` means something needs a
/// human. Collapsing the last two into "not successful" is what makes a
/// dashboard unable to tell a starved loop from a broken one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum HookIssueOutcome {
    /// The turn ran and left committed or uncommitted work behind.
    Changed {
        /// What changed, as the loop summarized it.
        summary: String,
    },
    /// The turn ran and changed nothing.
    NoChange,
    /// The work unit could not complete.
    Failed {
        /// Why, in the loop's own words.
        reason: String,
    },
}

#[cfg(test)]
mod tests {
    use super::{HookPayload, HookSessionSource};

    #[test]
    fn a_resumed_session_says_so_and_a_plain_one_says_nothing() {
        let source = HookSessionSource::Resume;
        let resumed = HookPayload::session_start("/w").with_session_source(source);
        let json = serde_json::to_value(&resumed).expect("a payload serializes");
        assert_eq!(json["source"], "resume");
        let plain = serde_json::to_value(HookPayload::session_start("/w")).expect("serializes");
        assert!(plain.get("source").is_none(), "{plain}");
    }

    #[test]
    fn a_named_call_serializes_its_id_inside_the_tool() {
        let payload = HookPayload::pre_tool_use("/w", "bash", serde_json::json!({}), false)
            .with_tool_use_id("call_1");
        let json = serde_json::to_value(&payload).expect("a payload serializes");
        assert_eq!(json["tool"]["tool_use_id"], "call_1");
    }

    #[test]
    fn a_payload_with_no_tool_ignores_the_id() {
        let payload = HookPayload::stop("/w", "done").with_tool_use_id("call_1");
        assert_eq!(payload.tool, None);
    }

    /// The version goes out as Cargo wrote it. With none, the field is
    /// left out.
    #[test]
    fn the_stella_version_crosses_as_given_and_is_left_out_when_absent() {
        let named = HookPayload::stop("/w", "done").with_stella_version(Some("0.9.540"));
        let json = serde_json::to_value(&named).expect("a payload serializes");
        assert_eq!(json["stella_version"], "0.9.540");
        let bare = serde_json::to_value(HookPayload::stop("/w", "done")).expect("serializes");
        assert!(bare.get("stella_version").is_none(), "{bare}");
    }

    /// A payload written before the field existed still parses.
    #[test]
    fn a_payload_without_the_id_still_deserializes() {
        let legacy = r#"{"event":"PostToolUse","cwd":"/w","tool":{"name":"bash","input":{},"read_only":false},"toolResult":"ok"}"#;
        let parsed: HookPayload = serde_json::from_str(legacy).expect("a legacy payload parses");
        let tool = parsed.tool.expect("the tool is present");
        assert_eq!(tool.tool_use_id, None);
        let json = serde_json::to_string(&tool).expect("the tool serializes");
        assert!(
            !json.contains("tool_use_id"),
            "an absent id is left out: {json}"
        );
    }
}
