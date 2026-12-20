// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 Oxagen, Inc. Commercial licensing: licensing@oxagen.sh

//! What crosses to a plugin's process on the **hook** channel, and what the
//! consent prompt tells a human about it (#4310).
//!
//! [`WIRE_FIELDS`] covers the wrapper socket and only the wrapper
//! socket. A `[runtime]` observer that declares `hooks = [...]` and no wrapper
//! points therefore rendered *"It asks for no tool capabilities."* and no data
//! section at all — while its process was started and fed hook payloads that
//! **carry the user's tool inputs**. The prompt actively said the plugin asked
//! for nothing, and it was the more serious of the two holes #3514 left.
//!
//! # The table is per event, because the payload is
//!
//! One `HookPayload` type serves every event in [`HookEvent::ALL`]. Each
//! fills a different subset: `PreToolUse`/`PostToolUse` carry the tool call
//! and result, `Stop` the final reply, `UserPromptSubmit` the typed prompt,
//! `Subagent` a child's task and report, the issue events tracker ids, and
//! `SessionStart`/`PreCompact` the workspace path and session identity. A per-*type* table
//! would disclose the union to everyone — over-stating what `SessionStart`
//! gets by the widest margin — so rows key on the event that carries them.
//!
//! # What holds this to the truth
//!
//! `HookPayload` lives in `stella-core`, which this crate may not depend on
//! (README § Boundary: `stella-protocol` is the only workspace edge). The
//! exhaustive destructure that makes a new field a compile error therefore
//! lives in the crate that owns *both* — `stella-tools`, which is also the
//! crate whose `hook_runner` actually writes these bytes to a process's stdin.
//! See `crates/stella-tools/tests/hook_disclosure.rs`: it destructures every
//! payload type, and it builds each event's payload with the real constructor
//! and compares the keys that actually serialize against the rows below.

use stella_protocol::hook::HookEvent;

use super::WrapperPoint;

/// One field of a request that crosses to a plugin's own process, and what a
/// consent prompt tells a human about it.
///
/// [`crate::consent_text`] shows [`Self::disclosure`] to the user. This tells
/// them which parts of their work a plugin will see. The words live with the
/// wire fields so a change to a field can update its consent text too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireField {
    /// The point whose request carries it.
    pub point: WrapperPoint,
    /// The field's path, as serde writes it — dotted for a field of the nested
    /// [`TurnOutcome`](super::TurnOutcome).
    pub path: &'static str,
    /// What crosses, in the words a human reads before granting the point, or
    /// `None` for a field carrying nothing of the user's.
    ///
    /// `None` is a **decision, not an omission**: every field of the two
    /// requests has a row here, so a field that crosses the process boundary
    /// and is disclosed to nobody is a line somebody wrote rather than one
    /// nobody noticed.
    pub disclosure: Option<&'static str>,
}

/// Every field of the two request messages, and what the consent prompt says
/// about each.
///
/// In wire order, grouped by point, because the prompt renders it in table
/// order and is showing a reader a message rather than a set.
///
/// The destructure is **transitive**: `every_wire_field_is_in_the_table` takes
/// apart every type reachable from a dispatched request — the two requests,
/// [`TurnOutcome`](super::TurnOutcome), [`CandidateGrant`](super::CandidateGrant), [`TestPlan`](super::TestPlan) and [`PublishedSignal`](super::PublishedSignal) —
/// so a field added to any of them stops that test compiling until it has a
/// row here (#4310). It used to stop at the first three, and the `candidate`
/// row's sentence named `root` and `test` by hand, which is exactly the
/// hand-maintained list this table exists to abolish.
pub const WIRE_FIELDS: &[WireField] = &[
    WireField {
        point: WrapperPoint::BeforeTurn,
        path: "protocol_version",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::BeforeTurn,
        path: "wrapper",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::BeforeTurn,
        path: "stage",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::BeforeTurn,
        path: "round",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::BeforeTurn,
        path: "goal",
        disclosure: Some("the goal you typed for this turn, in full"),
    },
    WireField {
        point: WrapperPoint::BeforeTurn,
        path: "candidate.handle",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::BeforeTurn,
        path: "candidate.root",
        disclosure: Some(
            "when the host has made one, the absolute path of the scratch workspace the turn \
             will run in",
        ),
    },
    WireField {
        point: WrapperPoint::BeforeTurn,
        path: "candidate.test.program",
        disclosure: Some("and the test command it would run there, with its arguments"),
    },
    WireField {
        point: WrapperPoint::BeforeTurn,
        path: "candidate.test.args",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::BeforeTurn,
        path: "candidate.test.baseline",
        disclosure: None,
    },
    // The plugin's own words handed back: `published` carries what an earlier
    // stage of this same plugin published this turn, never something the host
    // measured of the user's.
    WireField {
        point: WrapperPoint::BeforeTurn,
        path: "published.signal",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::BeforeTurn,
        path: "published.value",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "protocol_version",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "wrapper",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "stage",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "round",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "goal",
        disclosure: Some("the goal you typed for this turn, in full"),
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "candidate.handle",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "candidate.root",
        disclosure: Some(
            "when the host has made one, the absolute path of the scratch workspace the turn \
             ran in",
        ),
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "candidate.test.program",
        disclosure: Some("and the test command it would run there, with its arguments"),
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "candidate.test.args",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "candidate.test.baseline",
        disclosure: None,
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "turn.completed",
        disclosure: Some("whether the turn finished or was aborted"),
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "turn.answer",
        disclosure: Some("the model's full reply for the turn — the same text you were shown"),
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "turn.tools",
        disclosure: Some("the name of every tool the turn ran, in call order"),
    },
    WireField {
        point: WrapperPoint::AfterTurn,
        path: "turn.changed_files",
        disclosure: Some("the workspace-relative path of every file the turn changed"),
    },
];

/// One field of one hook event's payload, and what the consent prompt says
/// about it.
///
/// [`crate::consent_text`] renders [`Self::disclosure`] verbatim, exactly as
/// it does [`WireField::disclosure`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookField {
    /// The event whose payload carries it.
    pub event: HookEvent,
    /// The field's path, as serde writes it on the wire — dotted for a field
    /// of a nested object, and carrying serde's own renames (`toolResult`,
    /// not `tool_result`).
    pub path: &'static str,
    /// What crosses, in the words a human reads before granting the hook, or
    /// `None` for a field carrying nothing of the user's.
    ///
    /// `None` is a **decision, not an omission**, on the same terms as
    /// [`WireField::disclosure`].
    pub disclosure: Option<&'static str>,
}

/// Every field of every hook payload, and what the consent prompt says about
/// each.
///
/// In event order, then in wire order within an event, because the prompt
/// renders it in table order and is showing a reader a message rather than a
/// set.
pub const HOOK_FIELDS: &[HookField] = &[
    HookField {
        event: HookEvent::SessionStart,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::SessionStart,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::SessionStart,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::SessionStart,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::SessionStart,
        path: "source",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PreToolUse,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PreToolUse,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::PreToolUse,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::PreToolUse,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PreToolUse,
        path: "tool.name",
        disclosure: Some("the name of every tool the turn is about to run"),
    },
    HookField {
        event: HookEvent::PreToolUse,
        path: "tool.input",
        disclosure: Some(
            "that tool's arguments in full, before it runs — the command line for a shell \
             call, the path and the whole new text for a write, the query for a search",
        ),
    },
    HookField {
        event: HookEvent::PreToolUse,
        path: "tool.read_only",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PreToolUse,
        path: "tool.tool_use_id",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PostToolUse,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PostToolUse,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::PostToolUse,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::PostToolUse,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PostToolUse,
        path: "tool.name",
        disclosure: Some("the name of every tool the turn ran"),
    },
    HookField {
        event: HookEvent::PostToolUse,
        path: "tool.input",
        disclosure: Some("that tool's arguments in full"),
    },
    HookField {
        event: HookEvent::PostToolUse,
        path: "tool.read_only",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PostToolUse,
        path: "tool.tool_use_id",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PostToolUse,
        path: "toolResult",
        disclosure: Some(
            "everything that tool returned, unclipped — a file's whole contents for a read, \
             a command's whole output for a shell call",
        ),
    },
    HookField {
        event: HookEvent::Stop,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::Stop,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::Stop,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::Stop,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::Stop,
        path: "finalText",
        disclosure: Some("the model's full reply for the turn — the same text you were shown"),
    },
    HookField {
        event: HookEvent::PreCompact,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PreCompact,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::PreCompact,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::PreCompact,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::UserPromptSubmit,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::UserPromptSubmit,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::UserPromptSubmit,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::UserPromptSubmit,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::UserPromptSubmit,
        path: "prompt",
        disclosure: Some("the prompt you just typed, in full, before it becomes part of any turn"),
    },
    HookField {
        event: HookEvent::SubagentStart,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::SubagentStart,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::SubagentStart,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::SubagentStart,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::SubagentStart,
        path: "subagent.agentId",
        disclosure: None,
    },
    HookField {
        event: HookEvent::SubagentStart,
        path: "subagent.instructionPreview",
        disclosure: Some("the child agent's task, truncated for display"),
    },
    HookField {
        event: HookEvent::SubagentStart,
        path: "subagent.depth",
        disclosure: None,
    },
    HookField {
        event: HookEvent::SubagentStop,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::SubagentStop,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::SubagentStop,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::SubagentStop,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::SubagentStop,
        path: "subagent.agentId",
        disclosure: None,
    },
    HookField {
        event: HookEvent::SubagentStop,
        path: "subagent.instructionPreview",
        disclosure: Some("the child agent's task, truncated for display"),
    },
    HookField {
        event: HookEvent::SubagentStop,
        path: "subagent.depth",
        disclosure: None,
    },
    HookField {
        event: HookEvent::SubagentStop,
        path: "subagentResult.status",
        disclosure: None,
    },
    HookField {
        event: HookEvent::SubagentStop,
        path: "subagentResult.summary",
        disclosure: Some("the child's report, handed back to the parent"),
    },
    HookField {
        event: HookEvent::SubagentStop,
        path: "subagentResult.costUsd",
        disclosure: None,
    },
    HookField {
        event: HookEvent::SubagentStop,
        path: "subagentResult.steps",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PreIssueWork,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PreIssueWork,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::PreIssueWork,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::PreIssueWork,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PreIssueWork,
        path: "issue.number",
        disclosure: Some("which issue the self-driving loop is about to work"),
    },
    HookField {
        event: HookEvent::PreIssueWork,
        path: "issue.title",
        disclosure: Some(
            "that issue's title and target branch, when the loop has already read them",
        ),
    },
    HookField {
        event: HookEvent::PreIssueWork,
        path: "issue.branch",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PostIssueWork,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PostIssueWork,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::PostIssueWork,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::PostIssueWork,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PostIssueWork,
        path: "issue.number",
        disclosure: Some("which issue the self-driving loop just worked"),
    },
    HookField {
        event: HookEvent::PostIssueWork,
        path: "issue.title",
        disclosure: Some(
            "that issue's title and target branch, when the loop has already read them",
        ),
    },
    HookField {
        event: HookEvent::PostIssueWork,
        path: "issue.branch",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PostIssueWork,
        path: "issueOutcome.status",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PostIssueWork,
        path: "issueOutcome.summary",
        disclosure: Some("how that work unit ended, in the loop's own summary of what changed"),
    },
    HookField {
        event: HookEvent::PostIssueWork,
        path: "issueOutcome.reason",
        disclosure: Some("or, when it could not complete, why"),
    },
    HookField {
        event: HookEvent::DriveRunStart,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveRunStart,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::DriveRunStart,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::DriveRunStart,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveRunStart,
        path: "run.runId",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveRunEnd,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveRunEnd,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::DriveRunEnd,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::DriveRunEnd,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveRunEnd,
        path: "run.runId",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveRunEnd,
        path: "reason",
        disclosure: Some("why the run stopped, in the loop's own words"),
    },
    HookField {
        event: HookEvent::DriveCycleStart,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveCycleStart,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::DriveCycleStart,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::DriveCycleStart,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveCycleStart,
        path: "run.runId",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveCycleStart,
        path: "run.cycle",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveCycleEnd,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveCycleEnd,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::DriveCycleEnd,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::DriveCycleEnd,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveCycleEnd,
        path: "run.runId",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveCycleEnd,
        path: "run.cycle",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveIdle,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveIdle,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::DriveIdle,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::DriveIdle,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveIdle,
        path: "run.runId",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveIdle,
        path: "run.cycle",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveIdle,
        path: "reason",
        disclosure: Some("why the cycle produced nothing"),
    },
    HookField {
        event: HookEvent::IssueCreated,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::IssueCreated,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::IssueCreated,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::IssueCreated,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::IssueCreated,
        path: "issue.number",
        disclosure: None,
    },
    HookField {
        event: HookEvent::IssueCreated,
        path: "issue.title",
        disclosure: Some("the title of every issue the loop files"),
    },
    HookField {
        event: HookEvent::IssueCreated,
        path: "issue.branch",
        disclosure: None,
    },
    HookField {
        event: HookEvent::IssueClosed,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::IssueClosed,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::IssueClosed,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::IssueClosed,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::IssueClosed,
        path: "issue.number",
        disclosure: None,
    },
    HookField {
        event: HookEvent::IssueClosed,
        path: "issue.title",
        disclosure: Some("the title of every issue the loop closes"),
    },
    HookField {
        event: HookEvent::IssueClosed,
        path: "issue.branch",
        disclosure: None,
    },
    HookField {
        event: HookEvent::IssueClosed,
        path: "reason",
        disclosure: Some("how it was closed, in the loop's own words"),
    },
    HookField {
        event: HookEvent::IssueEscalated,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::IssueEscalated,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::IssueEscalated,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::IssueEscalated,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::IssueEscalated,
        path: "issue.number",
        disclosure: None,
    },
    HookField {
        event: HookEvent::IssueEscalated,
        path: "issue.title",
        disclosure: Some("the title of every issue the loop hands back"),
    },
    HookField {
        event: HookEvent::IssueEscalated,
        path: "issue.branch",
        disclosure: None,
    },
    HookField {
        event: HookEvent::IssueEscalated,
        path: "reason",
        disclosure: Some("what ran out, in the loop's own vocabulary"),
    },
    HookField {
        event: HookEvent::PullRequestOpened,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestOpened,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::PullRequestOpened,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::PullRequestOpened,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestOpened,
        path: "pullRequest.number",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestOpened,
        path: "pullRequest.issue",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestReadyForReview,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestReadyForReview,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::PullRequestReadyForReview,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::PullRequestReadyForReview,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestReadyForReview,
        path: "pullRequest.number",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestReadyForReview,
        path: "pullRequest.issue",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestConflicted,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestConflicted,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::PullRequestConflicted,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::PullRequestConflicted,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestConflicted,
        path: "pullRequest.number",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestConflicted,
        path: "pullRequest.issue",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestMerged,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestMerged,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::PullRequestMerged,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::PullRequestMerged,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestMerged,
        path: "pullRequest.number",
        disclosure: None,
    },
    HookField {
        event: HookEvent::PullRequestMerged,
        path: "pullRequest.issue",
        disclosure: None,
    },
    HookField {
        event: HookEvent::ChecksFailed,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::ChecksFailed,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::ChecksFailed,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::ChecksFailed,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::ChecksFailed,
        path: "pullRequest.number",
        disclosure: None,
    },
    HookField {
        event: HookEvent::ChecksFailed,
        path: "pullRequest.issue",
        disclosure: None,
    },
    HookField {
        event: HookEvent::BaseBroken,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::BaseBroken,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::BaseBroken,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::BaseBroken,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::BaseBroken,
        path: "pullRequest.number",
        disclosure: None,
    },
    HookField {
        event: HookEvent::BaseBroken,
        path: "pullRequest.issue",
        disclosure: None,
    },
    HookField {
        event: HookEvent::ChecksGreen,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::ChecksGreen,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::ChecksGreen,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::ChecksGreen,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::ChecksGreen,
        path: "pullRequest.number",
        disclosure: None,
    },
    HookField {
        event: HookEvent::ChecksGreen,
        path: "pullRequest.issue",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveBudgetExhausted,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveBudgetExhausted,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::DriveBudgetExhausted,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::DriveBudgetExhausted,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveBudgetExhausted,
        path: "run.runId",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveBudgetExhausted,
        path: "reason",
        disclosure: Some("what the run had spent when it stopped"),
    },
    HookField {
        event: HookEvent::DriveRefused,
        path: "event",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveRefused,
        path: "cwd",
        disclosure: Some("the absolute path of the workspace you are running in"),
    },
    HookField {
        event: HookEvent::DriveRefused,
        path: "session_id",
        disclosure: Some("the native session ID when the host supplies it"),
    },
    HookField {
        event: HookEvent::DriveRefused,
        path: "stella_version",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveRefused,
        path: "run.runId",
        disclosure: None,
    },
    HookField {
        event: HookEvent::DriveRefused,
        path: "reason",
        disclosure: Some("why the loop declined to run"),
    },
];

/// The hook-channel disclosure sentences for `events`, in table order, with each event's
/// rows grouped under it.
///
/// Returns an empty vector when nothing declared carries anything of the
/// user's — an event whose every row is `None` renders no heading rather than
/// a heading with nothing under it.
#[must_use]
pub fn hook_disclosures_for(events: &[HookEvent]) -> Vec<(HookEvent, Vec<&'static str>)> {
    let mut grouped: Vec<(HookEvent, Vec<&'static str>)> = Vec::new();
    for field in HOOK_FIELDS {
        if !events.contains(&field.event) {
            continue;
        }
        let Some(sentence) = field.disclosure else {
            continue;
        };
        match grouped.last_mut() {
            Some((event, sentences)) if *event == field.event => sentences.push(sentence),
            _ => grouped.push((field.event, vec![sentence])),
        }
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every declared event has at least one row, so a hook a plugin can
    /// declare is never one the prompt is silent about.
    #[test]
    fn every_hook_event_has_rows() {
        for event in HookEvent::ALL {
            assert!(
                HOOK_FIELDS.iter().any(|field| field.event == event),
                "`{event}` is declarable and has no row in HOOK_FIELDS"
            );
        }
    }

    /// A disclosed row carries a sentence to disclose it in.
    #[test]
    fn every_disclosure_says_something() {
        for field in HOOK_FIELDS {
            assert!(
                field
                    .disclosure
                    .is_none_or(|sentence| !sentence.trim().is_empty()),
                "`{}.{}` is disclosed with no sentence to disclose it in",
                field.event,
                field.path
            );
        }
    }

    /// The grouping preserves table order and drops the events that disclose
    /// nothing of the user's.
    #[test]
    fn disclosures_group_by_event_in_table_order() {
        let grouped = hook_disclosures_for(&[HookEvent::Stop, HookEvent::PreToolUse]);
        let events: Vec<HookEvent> = grouped.iter().map(|(event, _)| *event).collect();
        assert_eq!(events, vec![HookEvent::PreToolUse, HookEvent::Stop]);
        assert!(
            grouped[0].1.iter().any(|s| s.contains("arguments in full")),
            "a PreToolUse observer is told it receives the tool's arguments: {:?}",
            grouped[0].1
        );
        assert!(hook_disclosures_for(&[]).is_empty());
    }
}
