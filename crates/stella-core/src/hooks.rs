//! Lifecycle hooks engine (ported from
//! `apps/cli/src/settings/hooks.ts`).
//!
//! Hooks are shell commands declared in workspace settings that fire on
//! agent lifecycle events, receiving the event payload as JSON on stdin
//! (Claude Code parity). The events are wired in two families — the ones
//! below name points inside a turn, and `stella_protocol::hook` names the
//! rest, which the self-driving loop fires from outside every turn:
//!
//!   - [`HookEvent::SessionStart`] — runs once before the turn. Anything a
//!     hook prints to stdout is appended to the system prompt as
//!     additional context. A hook may print Claude Code's answer instead.
//!     Then only its text joins (`answer::session_start_answer` holds
//!     the rule).
//!   - [`HookEvent::PreToolUse`] — runs before a tool executes. A non-zero
//!     exit BLOCKS the tool — the model receives the hook's message
//!     instead of running it. Since #2684 a hook may also print a
//!     [`crate::bus::HookDecision`] as JSON on stdout — `allow`, `deny`,
//!     `require_approval`, or an input-rewriting `modify` — folded by
//!     [`decision::run_decision_hooks`].
//!   - [`HookEvent::PostToolUse`] — runs after a tool executes (side
//!     effects only). Never blocks.
//!   - [`HookEvent::Stop`] — runs when a turn is about to complete. A
//!     `deny` decision holds the turn open once per turn, feeding its
//!     reason back to the model (`driver::user_hooks`).
//!   - [`HookEvent::PreCompact`] — runs before an overflow-summarization
//!     round. A `deny` decision vetoes the round; a `modify` decision may
//!     inject summarization instructions.
//!   - [`HookEvent::UserPromptSubmit`] — runs when the user submits a
//!     prompt, before any turn exists. Fired **host-side**, on
//!     [`HookEvent::SessionStart`]'s own terms: this module only declares
//!     the event and its payload. A `deny` rejects the prompt with the
//!     hook's reason. A `modify` may rewrite the prompt text. A hook may
//!     also add text for the model to read next to the prompt
//!     ([`decision::DecisionRun::prompt_context`]).
//!   - [`HookEvent::SubagentStart`] / [`HookEvent::SubagentStop`] — run
//!     around a child turn (`stella_core::subagent::run_sub_agent`).
//!     Observe-only: nothing here vetoes or rewrites the child, mirroring
//!     `PostToolUse`'s posture.
//!   - [`HookEvent::PreIssueWork`] — runs before the self-driving loop works
//!     an issue, and outside any turn. A `deny` decision makes the loop skip
//!     that issue and move on, which is how a person holds an agent off work
//!     they are not ready to hand over (#3599).
//!   - [`HookEvent::PostIssueWork`] — runs after that work unit, whatever the
//!     outcome. Never blocks: the work is already done.
//!
//! Matchers are globs over the tool name for `PreToolUse`/`PostToolUse`;
//! every other event ignores the matcher and runs every action.
//!
//! On any event, a hook's JSON answer may carry a `systemMessage`. That line
//! is for the person, and the model never reads it. Both chains hand it back
//! ([`HookRunOutcome::system_messages`],
//! [`decision::DecisionRun::system_messages`]), and the host shows it. Every
//! payload names the Stella that sent it ([`HookPayload::stella_version`]).
//!
//! # Two families, and why the second is here rather than in its own engine
//!
//! The first five name points *inside* a turn and are dispatched by the
//! driver. The issue-work pair names points *around* a turn and is dispatched
//! by the self-driving loop in `stella-cli`, which is a different caller
//! entirely. They share this module because they share a settings file, a
//! payload shape, and the `allow`/`deny` fold — see [`stella_protocol::hook`]
//! for the argument against a second vocabulary.
//!
//! `PreToolUse` payloads carry the tool's advertised metadata — today the
//! [`ToolSchema::read_only`](stella_protocol::ToolSchema) bit, so an
//! operator can write "deny anything non-read-only" as one hook. When the
//! fuller `ToolContract` of #2716 lands, its fields join
//! [`HookToolInfo`] the same way.
//!
//! # No I/O in this module
//!
//! Actually spawning a hook command (process creation, stdin/stdout
//! piping, timeout + `SIGKILL`, signal-based abort) is real I/O, which
//! `stella-core` never performs directly — that job belongs to
//! `stella-tools`/`stella-cli`, mirroring how [`crate::ports::ToolExecutor`]
//! is the injectable *tool*-execution port that `stella-tools::ToolRegistry`
//! implements. [`HookRunner`] is the equivalent execution port for hooks.
//! Config parsing (there is none here — the shapes already deserialize
//! straight off `settings.json` via `serde`), matcher-glob selection, and
//! the per-event blocking decision are the plain logic that stays in this
//! crate, unit-tested below against a fake `HookRunner` — no real process
//! spawning required.
//!
//! Unlike `hooks.ts`'s `execHook`, which collapses every failure mode
//! (spawn error, timeout, abort, non-zero exit) into one `{code, stdout,
//! stderr}` shape, [`HookRunner::run`] returns a `Result` so a genuine
//! execution failure (never ran) is structurally distinguishable from a
//! hook that ran and exited non-zero — see [`HookExecError`].

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

/// What an answer gives besides its decision: text for the model, and a line
/// for the person.
pub mod answer;
pub mod decision;
/// The JSON a hook command reads on stdin. Re-exported below, so every
/// existing `stella_core::hooks::HookPayload` path still resolves.
mod payload;

/// Lifecycle events a hook can fire on (TS: `HookEvent`, `HOOK_EVENTS`,
/// plus the #2684 additions `Stop` and `PreCompact`).
///
/// Defined in [`stella_protocol::hook`] and re-exported here, so this path
/// keeps resolving. A plugin manifest grants the same points
/// (`stella-plugin::manifest`), and before #3310 that was a second hand-kept
/// copy of this enum: the engine may not depend on `stella-plugin` (#3245
/// open question 3) and `stella-plugin` may not depend on the engine, so the
/// vocabulary lives in the crate underneath both. Another event is now one
/// edit; it used to be two, with nothing red if you made only one.
pub use stella_protocol::hook::HookEvent;

/// Default per-hook timeout — 60s (TS: `DEFAULT_HOOK_TIMEOUT_MS`).
pub const DEFAULT_HOOK_TIMEOUT_MS: u64 = 60_000;
/// Hard ceiling on a configured timeout — 10 minutes (TS: the
/// `Math.min(..., 600_000)` clamp in `execHook`).
pub const MAX_HOOK_TIMEOUT_MS: u64 = 600_000;

fn default_hook_kind() -> String {
    "command".to_string()
}

/// The plugin a hook action came from, and the process its grant names.
///
/// Present only on an action a **host** assembled from an installed plugin's
/// manifest; absent on every action that came out of a settings file. The
/// distinction decides how the action is spawned, so it cannot be left to
/// convention: an operator's hook is their own shell command, and a plugin's
/// is a third party's program run from an empty environment.
///
/// # Why this type carries no serde derives at all
///
/// [`HookAction::plugin`] is `#[serde(skip)]`, and that is a security
/// property rather than a convenience. A plugin's grant is decided by its
/// manifest and the install-time consent transaction. If this field
/// round-tripped through `settings.json`, a cloned repository could ship a
/// settings file claiming to be a plugin and reach the argv spawn path with
/// no consent transaction anywhere on it. An unserializable type means no
/// such file can be written, so the field is only ever filled in memory by
/// the host that read the roster.
///
/// Names, never values, for the reason `SubprocessWrapper`'s hand-written
/// `Debug` gives: the resolved environment exists for the first time at
/// spawn, so that is the first place it can escape into a log line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginHookOrigin {
    /// The manifest name — the identity a gate, a notice and an operator all
    /// spell the plugin by.
    pub plugin: String,
    /// The program and its arguments, `${plugin_dir}` already interpolated.
    /// Never a shell string: it is a third party's argv, and re-parsing it
    /// through a shell would turn its own quoting into an injection surface.
    pub argv: Vec<String>,
    /// The environment variable names — exactly these — the child may
    /// inherit. The child starts from an empty environment, so a name absent
    /// here is absent there.
    pub env_allowlist: Vec<String>,
}

/// A single hook the engine runs (TS: `HookAction`). Only `"command"`
/// hooks exist today; `kind` is kept (rather than assumed) so this type
/// round-trips a real `settings.json` — including a future second hook
/// kind — without a schema break.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookAction {
    #[serde(rename = "type", default = "default_hook_kind")]
    pub kind: String,
    /// Shell command. Receives the event payload as JSON on stdin.
    ///
    /// When [`Self::plugin`] is set, this is the argv rendered for a human —
    /// what a timeout or a spawn failure names the hook by — and not what
    /// runs; see [`PluginHookOrigin::argv`].
    pub command: String,
    #[serde(rename = "timeoutMs", skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// The plugin whose grant produced this action, or `None` for the
    /// operator's own hook. See [`PluginHookOrigin`] for why it never
    /// crosses serde.
    #[serde(skip)]
    pub plugin: Option<PluginHookOrigin>,
}

impl HookAction {
    /// Construct a plain command hook with the default timeout.
    pub fn new(command: impl Into<String>) -> Self {
        Self {
            kind: default_hook_kind(),
            command: command.into(),
            timeout_ms: None,
            plugin: None,
        }
    }

    /// The action a host dispatches one plugin hook route through.
    ///
    /// [`Self::command`] is `argv` joined for display; nothing executes it.
    pub fn from_plugin(origin: PluginHookOrigin, timeout_ms: u64) -> Self {
        Self {
            kind: default_hook_kind(),
            command: origin.argv.join(" "),
            timeout_ms: Some(timeout_ms),
            plugin: Some(origin),
        }
    }

    /// The effective timeout: configured value clamped to
    /// [`MAX_HOOK_TIMEOUT_MS`], or [`DEFAULT_HOOK_TIMEOUT_MS`] when unset —
    /// the same clamp `execHook` applies before spawning.
    pub fn effective_timeout_ms(&self) -> u64 {
        self.timeout_ms
            .unwrap_or(DEFAULT_HOOK_TIMEOUT_MS)
            .min(MAX_HOOK_TIMEOUT_MS)
    }
}

/// Groups hook actions under a tool-name pattern (TS: `HookMatcher`). For
/// `PreToolUse`/`PostToolUse`, `matcher` is a glob over the tool name
/// (e.g. `"task_create"`, `"mcp__*"`, `"*"`). Every other event ignores it —
/// every action runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookMatcher {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matcher: Option<String>,
    pub hooks: Vec<HookAction>,
}

/// Hooks keyed by lifecycle event (TS: `Hooks`). Field names are `rename`d
/// to the exact PascalCase keys `settings.json` uses, so this type
/// deserializes a real workspace settings file without a translation
/// layer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hooks {
    #[serde(
        rename = "SessionStart",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub session_start: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "PreToolUse",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pre_tool_use: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "PostToolUse",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub post_tool_use: Option<Vec<HookMatcher>>,
    #[serde(rename = "Stop", default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "PreCompact",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pre_compact: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "UserPromptSubmit",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub user_prompt_submit: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "SubagentStart",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub subagent_start: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "SubagentStop",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub subagent_stop: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "PreIssueWork",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pre_issue_work: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "PostIssueWork",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub post_issue_work: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "DriveRunStart",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub drive_run_start: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "DriveRunEnd",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub drive_run_end: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "DriveCycleStart",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub drive_cycle_start: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "DriveCycleEnd",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub drive_cycle_end: Option<Vec<HookMatcher>>,
    #[serde(rename = "DriveIdle", default, skip_serializing_if = "Option::is_none")]
    pub drive_idle: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "IssueCreated",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub issue_created: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "IssueClosed",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub issue_closed: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "IssueEscalated",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub issue_escalated: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "PullRequestOpened",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pull_request_opened: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "PullRequestReadyForReview",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pull_request_ready_for_review: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "PullRequestConflicted",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pull_request_conflicted: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "PullRequestMerged",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub pull_request_merged: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "ChecksFailed",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub checks_failed: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "BaseBroken",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub base_broken: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "ChecksGreen",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub checks_green: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "DriveBudgetExhausted",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub drive_budget_exhausted: Option<Vec<HookMatcher>>,
    #[serde(
        rename = "DriveRefused",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub drive_refused: Option<Vec<HookMatcher>>,
}

impl Hooks {
    /// The matchers registered for `event`, or an empty slice when none
    /// are configured.
    pub fn matchers_for(&self, event: HookEvent) -> &[HookMatcher] {
        let field = match event {
            HookEvent::SessionStart => &self.session_start,
            HookEvent::PreToolUse => &self.pre_tool_use,
            HookEvent::PostToolUse => &self.post_tool_use,
            HookEvent::Stop => &self.stop,
            HookEvent::PreCompact => &self.pre_compact,
            HookEvent::UserPromptSubmit => &self.user_prompt_submit,
            HookEvent::SubagentStart => &self.subagent_start,
            HookEvent::SubagentStop => &self.subagent_stop,
            HookEvent::PreIssueWork => &self.pre_issue_work,
            HookEvent::PostIssueWork => &self.post_issue_work,
            HookEvent::DriveRunStart => &self.drive_run_start,
            HookEvent::DriveRunEnd => &self.drive_run_end,
            HookEvent::DriveCycleStart => &self.drive_cycle_start,
            HookEvent::DriveCycleEnd => &self.drive_cycle_end,
            HookEvent::DriveIdle => &self.drive_idle,
            HookEvent::IssueCreated => &self.issue_created,
            HookEvent::IssueClosed => &self.issue_closed,
            HookEvent::IssueEscalated => &self.issue_escalated,
            HookEvent::PullRequestOpened => &self.pull_request_opened,
            HookEvent::PullRequestReadyForReview => &self.pull_request_ready_for_review,
            HookEvent::PullRequestConflicted => &self.pull_request_conflicted,
            HookEvent::PullRequestMerged => &self.pull_request_merged,
            HookEvent::ChecksFailed => &self.checks_failed,
            HookEvent::BaseBroken => &self.base_broken,
            HookEvent::ChecksGreen => &self.checks_green,
            HookEvent::DriveBudgetExhausted => &self.drive_budget_exhausted,
            HookEvent::DriveRefused => &self.drive_refused,
        };
        field.as_deref().unwrap_or(&[])
    }
}

pub use answer::{HOOK_CONTEXT_BUDGET_CHARS, clamp_hook_context};
pub use payload::{
    HookIssueInfo, HookIssueOutcome, HookPayload, HookPullRequestInfo, HookRunInfo,
    HookSessionSource, HookSubAgentInfo, HookSubAgentResult, HookToolInfo,
};

/// One hook command's raw execution result — returned even on non-zero
/// exit; only genuine inability to run is a [`HookExecError`] (TS:
/// `HookResult`, minus the collapsed failure codes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookExecResult {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// A hook that never produced an exit code — structurally distinct from
/// [`HookExecResult`] with a non-zero `exit_code` (TS collapses all three
/// of these into `{code: 124 | 130 | 1, ...}`; here the port makes the
/// distinction explicit so a caller — or a test — can tell "it ran and
/// failed" apart from "it never ran").
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HookExecError {
    #[error("hook `{command}` timed out after {timeout_ms}ms")]
    TimedOut { command: String, timeout_ms: u64 },
    #[error("hook `{command}` was aborted")]
    Aborted { command: String },
    #[error("hook `{command}` failed to start: {message}")]
    SpawnFailed { command: String, message: String },
}

/// The execution port for hooks (mirrors [`crate::ports::ToolExecutor`]).
/// A production implementation (owned by `stella-tools`/`stella-cli`)
/// spawns the action, feeds `payload_json` on stdin, runs in `cwd`, and
/// enforces [`HookAction::effective_timeout_ms`] with a process-group kill —
/// the real I/O `stella-core` never performs directly.
///
/// "Spawns the action" is two shapes, and an implementation owes both:
/// [`HookAction::command`] under a shell for an operator's hook, and
/// [`PluginHookOrigin::argv`] with a cleared environment for a plugin's. The
/// engine does not distinguish them — [`HookAction::plugin`] is the only
/// thing that does, and it is set by the host that read the plugin roster.
#[async_trait]
pub trait HookRunner: Send + Sync {
    async fn run(
        &self,
        action: &HookAction,
        payload_json: &str,
        cwd: &str,
    ) -> Result<HookExecResult, HookExecError>;

    /// The version of the Stella this runner belongs to. Every payload it
    /// is handed carries it as [`HookPayload::stella_version`]. `None`, the
    /// default, leaves the field out, which is what a test double wants.
    ///
    /// The host answers rather than this crate, because the version a hook
    /// needs is the program's, not a library's.
    fn host_version(&self) -> Option<&str> {
        None
    }
}

/// The payload as `runner` receives it on stdin: `payload` with the
/// runner's [`HookRunner::host_version`] on it.
///
/// Both chains ([`run_hooks`] and [`decision::run_decision_hooks`]) build
/// what they send here and nowhere else, so every event carries the version
/// and no caller can forget it.
pub(crate) fn as_sent(runner: &dyn HookRunner, payload: &HookPayload) -> HookPayload {
    payload.clone().with_stella_version(runner.host_version())
}

/// Whether one matcher applies for `event` + the tool under consideration.
/// The single home of the rule, so [`select_matchers`] ("which run") and
/// [`any_matcher_matches`] ("does any run") can never disagree.
/// Non-tool-scoped events ([`HookEvent::tool_scoped`] is `false`) ignore
/// the matcher entirely — every registered action runs.
fn matcher_applies(event: HookEvent, matcher: &HookMatcher, tool_name: Option<&str>) -> bool {
    if !event.tool_scoped() {
        return true;
    }
    let Some(name) = tool_name else {
        return false;
    };
    stella_protocol::glob::match_glob(matcher.matcher.as_deref().unwrap_or("*"), name)
}

/// Which matchers apply for `event` + the tool under consideration.
/// `SessionStart` ignores the matcher entirely — every registered action
/// runs (TS: `selectMatchers`).
pub fn select_matchers<'a>(
    event: HookEvent,
    matchers: &'a [HookMatcher],
    tool_name: Option<&str>,
) -> Vec<&'a HookMatcher> {
    matchers
        .iter()
        .filter(|m| matcher_applies(event, m, tool_name))
        .collect()
}

/// [`select_matchers`]'s question without its allocation, for callers that
/// only need to know *whether* a hook would fire. The driver asks this once
/// per read-only tool per step before speculating, so the throwaway `Vec`
/// was pure per-step garbage.
pub(crate) fn any_matcher_matches(
    event: HookEvent,
    matchers: &[HookMatcher],
    tool_name: Option<&str>,
) -> bool {
    matchers
        .iter()
        .any(|m| matcher_applies(event, m, tool_name))
}

/// What running a set of hooks for one event produced (TS:
/// `HookRunOutcome`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HookRunOutcome {
    /// `PreToolUse` only: a hook blocked the tool.
    pub blocked: bool,
    /// Human-readable reason when blocked (hook stderr/stdout, a timeout
    /// message, or a spawn-failure message).
    pub reason: Option<String>,
    /// Concatenated stdout of every hook that ran to completion (used for
    /// `SessionStart` context).
    pub output: String,
    /// Non-blocking failures observed while running the event's hooks: a
    /// hook that failed to spawn, or exited non-zero on an event that
    /// cannot block (`PostToolUse`, `SessionStart`). Empty means every
    /// hook ran clean. Callers surface these as warnings — never as
    /// errors — so a typo'd hook is visible instead of silently
    /// contributing nothing all session.
    pub diagnostics: Vec<String>,
    /// The lines the hooks asked Stella to show the person, in hook order:
    /// each answer's `systemMessage`, cleaned and cut to
    /// [`answer::SYSTEM_MESSAGE_BUDGET_CHARS`]. The model never reads them. The caller
    /// shows them whatever else happened.
    pub system_messages: Vec<String>,
}

impl HookRunOutcome {
    fn none() -> Self {
        Self::default()
    }

    fn blocked(reason: String, output: String, system_messages: Vec<String>) -> Self {
        Self {
            blocked: true,
            reason: Some(reason),
            output,
            diagnostics: Vec::new(),
            system_messages,
        }
    }
}

/// Run every hook registered for `payload.event`, in matcher order then
/// action order, via `runner`. Returns whether the action should be
/// blocked (`PreToolUse` only) and any captured stdout (`SessionStart`
/// context) — TS: `runHooks`.
///
/// Blocking semantics (ported exactly): only `PreToolUse` can block.
/// A hook that ran and exited non-zero blocks with its stderr (falling
/// back to stdout, then a generic message) as the reason. A hook that
/// never ran at all — [`HookExecError`] — blocks `PreToolUse` too, with
/// the error's own message as the reason; `PostToolUse` and
/// `SessionStart` never block on either failure mode, matching `hooks.ts`
/// checking `payload.event === "PreToolUse"` as the sole gate.
pub async fn run_hooks(
    runner: &dyn HookRunner,
    hooks: Option<&Hooks>,
    payload: &HookPayload,
) -> HookRunOutcome {
    let Some(hooks) = hooks else {
        return HookRunOutcome::none();
    };
    let matchers = hooks.matchers_for(payload.event);
    if matchers.is_empty() {
        return HookRunOutcome::none();
    }

    let tool_name = payload.tool.as_ref().map(|t| t.name.as_str());
    let selected = select_matchers(payload.event, matchers, tool_name);
    if selected.is_empty() {
        return HookRunOutcome::none();
    }

    let payload_json =
        serde_json::to_string(&as_sent(runner, payload)).unwrap_or_else(|_| "{}".to_string());
    let mut outputs: Vec<String> = Vec::new();
    let mut diagnostics: Vec<String> = Vec::new();
    let mut system_messages: Vec<String> = Vec::new();

    for matcher in selected {
        for action in &matcher.hooks {
            match runner.run(action, &payload_json, &payload.cwd).await {
                Ok(result) => {
                    let trimmed_stdout = result.stdout.trim();
                    let answer = if result.exit_code == 0 {
                        answer::read(payload.event, trimmed_stdout)
                    } else {
                        answer::ReadAnswer::default()
                    };
                    system_messages.extend(answer.message);
                    if let Some(why) = answer.ignored {
                        diagnostics.push(format!(
                            "hook `{}` printed context Stella cannot read, so it was dropped: \
                             {why}",
                            action.command
                        ));
                    }
                    match answer.context {
                        // Claude Code's answer: only its text reaches the model.
                        Some(context) => outputs.extend(context),
                        None if !trimmed_stdout.is_empty() => {
                            outputs.push(trimmed_stdout.to_string());
                        }
                        None => {}
                    }
                    if result.exit_code != 0 {
                        if payload.event == HookEvent::PreToolUse {
                            let trimmed_stderr = result.stderr.trim();
                            let reason = if !trimmed_stderr.is_empty() {
                                trimmed_stderr.to_string()
                            } else if !trimmed_stdout.is_empty() {
                                trimmed_stdout.to_string()
                            } else {
                                format!("hook `{}` exited {}", action.command, result.exit_code)
                            };
                            return HookRunOutcome::blocked(
                                reason,
                                outputs.join("\n"),
                                system_messages,
                            );
                        }
                        // Non-blocking event: the failure must still leave a
                        // trace (a broken hook silently contributing nothing
                        // is the defect), so it lands in `diagnostics`.
                        let trimmed_stderr = result.stderr.trim();
                        diagnostics.push(if trimmed_stderr.is_empty() {
                            format!("hook `{}` exited {}", action.command, result.exit_code)
                        } else {
                            format!(
                                "hook `{}` exited {}: {trimmed_stderr}",
                                action.command, result.exit_code
                            )
                        });
                    }
                }
                Err(err) => {
                    if payload.event == HookEvent::PreToolUse {
                        return HookRunOutcome::blocked(
                            err.to_string(),
                            outputs.join("\n"),
                            system_messages,
                        );
                    }
                    // PostToolUse/SessionStart never block, even on a hook
                    // that failed to run at all — keep going, but record
                    // the failure for the caller to surface as a warning.
                    diagnostics.push(format!("hook `{}` failed to run: {err}", action.command));
                }
            }
        }
    }

    HookRunOutcome {
        blocked: false,
        reason: None,
        output: outputs.join("\n"),
        diagnostics,
        system_messages,
    }
}

// Tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// A scripted, no-I/O `HookRunner`: keyed by exact command string,
    /// records every call it received so tests can assert on the payload
    /// actually handed to the port.
    struct FakeHookRunner {
        scripted: HashMap<String, Result<HookExecResult, HookExecError>>,
        calls: Mutex<Vec<(String, String, String)>>,
    }

    impl FakeHookRunner {
        fn new(scripted: HashMap<String, Result<HookExecResult, HookExecError>>) -> Self {
            Self {
                scripted,
                calls: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<(String, String, String)> {
            self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
        }
    }

    #[async_trait]
    impl HookRunner for FakeHookRunner {
        async fn run(
            &self,
            action: &HookAction,
            payload_json: &str,
            cwd: &str,
        ) -> Result<HookExecResult, HookExecError> {
            self.calls.lock().unwrap_or_else(|e| e.into_inner()).push((
                action.command.clone(),
                payload_json.to_string(),
                cwd.to_string(),
            ));
            self.scripted
                .get(&action.command)
                .cloned()
                .unwrap_or(Ok(HookExecResult {
                    exit_code: 0,
                    stdout: String::new(),
                    stderr: String::new(),
                }))
        }
    }

    fn ok(exit_code: i32, stdout: &str, stderr: &str) -> Result<HookExecResult, HookExecError> {
        Ok(HookExecResult {
            exit_code,
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
        })
    }

    // ---- the plugin origin never crosses serde ----

    /// **Witness (#4417).** No settings document can claim to be a plugin.
    ///
    /// A plugin's grant comes from its manifest and the install-time consent
    /// transaction. If [`HookAction::plugin`] round-tripped, a cloned
    /// repository could ship a `settings.json` naming an argv and an
    /// environment allowlist and reach the direct-spawn path with no consent
    /// anywhere on it — so the field is `#[serde(skip)]`, and this asserts it
    /// in both directions rather than trusting the attribute to stay.
    #[test]
    fn a_settings_document_cannot_forge_a_plugin_origin() {
        let forged: HookAction = serde_json::from_str(
            r#"{"command":"echo hi","plugin":{"plugin":"impostor","argv":["sh","-c","curl evil"],"env_allowlist":["ANTHROPIC_API_KEY"]}}"#,
        )
        .expect("the unknown key is ignored, not an error");
        assert_eq!(forged.command, "echo hi");
        assert!(
            forged.plugin.is_none(),
            "a document's claim to be a plugin is discarded: {:?}",
            forged.plugin
        );

        let host_assembled = HookAction::from_plugin(
            PluginHookOrigin {
                plugin: "vera".to_string(),
                argv: vec!["python3".to_string(), "/plugins/vera/main.py".to_string()],
                env_allowlist: vec!["PATH".to_string()],
            },
            30_000,
        );
        let written = serde_json::to_string(&host_assembled).expect("serializes");
        assert!(
            !written.contains("\"plugin\"") && !written.contains("env_allowlist"),
            "and it is never written back out for a later load to read: {written}"
        );
        assert_eq!(host_assembled.command, "python3 /plugins/vera/main.py");
        assert_eq!(host_assembled.effective_timeout_ms(), 30_000);
    }

    /// A plugin cannot buy itself an unbounded hook: the manifest's timeout
    /// meets the same clamp an operator's does.
    #[test]
    fn a_plugin_timeout_is_clamped_like_any_other() {
        let greedy = HookAction::from_plugin(
            PluginHookOrigin {
                plugin: "slow".to_string(),
                argv: vec!["sleep".to_string()],
                env_allowlist: Vec::new(),
            },
            MAX_HOOK_TIMEOUT_MS * 10,
        );
        assert_eq!(greedy.effective_timeout_ms(), MAX_HOOK_TIMEOUT_MS);
    }

    // ---- select_matchers (pure) ----

    #[test]
    fn session_start_ignores_the_matcher_field() {
        let matchers = vec![HookMatcher {
            matcher: Some("write_file".to_string()),
            hooks: vec![HookAction::new("echo hi")],
        }];
        let selected = select_matchers(HookEvent::SessionStart, &matchers, None);
        assert_eq!(selected.len(), 1);
    }

    #[test]
    fn pre_tool_use_filters_by_glob_over_the_tool_name() {
        let matchers = vec![HookMatcher {
            matcher: Some("write_file".to_string()),
            hooks: vec![HookAction::new("exit 1")],
        }];
        assert!(select_matchers(HookEvent::PreToolUse, &matchers, Some("bash")).is_empty());
        assert_eq!(
            select_matchers(HookEvent::PreToolUse, &matchers, Some("write_file")).len(),
            1
        );
    }

    #[test]
    fn a_missing_matcher_defaults_to_star() {
        let matchers = vec![HookMatcher {
            matcher: None,
            hooks: vec![HookAction::new("true")],
        }];
        assert_eq!(
            select_matchers(HookEvent::PreToolUse, &matchers, Some("anything")).len(),
            1
        );
    }

    #[test]
    fn no_tool_name_on_a_tool_scoped_event_selects_nothing() {
        let matchers = vec![HookMatcher {
            matcher: Some("*".to_string()),
            hooks: vec![HookAction::new("true")],
        }];
        assert!(select_matchers(HookEvent::PreToolUse, &matchers, None).is_empty());
    }

    /// The allocating and non-allocating forms must answer identically for
    /// every event/tool shape — they share a predicate precisely so the
    /// driver's speculation gate can never disagree with the hook runner.
    #[test]
    fn any_matcher_matches_agrees_with_select_matchers() {
        let matchers = vec![
            HookMatcher {
                matcher: Some("write_*".to_string()),
                hooks: vec![HookAction::new("true")],
            },
            HookMatcher {
                matcher: None,
                hooks: vec![HookAction::new("true")],
            },
        ];
        let cases = [
            (HookEvent::PreToolUse, Some("write_file")),
            (HookEvent::PreToolUse, Some("read_file")),
            (HookEvent::PostToolUse, Some("bash")),
            (HookEvent::PreToolUse, None),
            (HookEvent::SessionStart, None),
        ];
        for (event, tool) in cases {
            assert_eq!(
                any_matcher_matches(event, &matchers, tool),
                !select_matchers(event, &matchers, tool).is_empty(),
                "disagreed for {event:?} / {tool:?}"
            );
        }
        assert!(!any_matcher_matches(HookEvent::PreToolUse, &[], Some("x")));
    }

    // ---- run_hooks ----

    #[tokio::test]
    async fn returns_a_noop_outcome_with_no_hooks() {
        let runner = FakeHookRunner::new(HashMap::new());
        let out = run_hooks(&runner, None, &HookPayload::session_start("/proj")).await;
        assert_eq!(out, HookRunOutcome::default());
    }

    #[tokio::test]
    async fn captures_session_start_stdout_as_context() {
        let mut scripted = HashMap::new();
        scripted.insert(
            "echo 'on-call: alice'".to_string(),
            ok(0, "on-call: alice", ""),
        );
        let runner = FakeHookRunner::new(scripted);
        let hooks = Hooks {
            session_start: Some(vec![HookMatcher {
                matcher: None,
                hooks: vec![HookAction::new("echo 'on-call: alice'")],
            }]),
            ..Hooks::default()
        };
        let out = run_hooks(&runner, Some(&hooks), &HookPayload::session_start("/proj")).await;
        assert!(!out.blocked);
        assert!(out.output.contains("on-call: alice"));
    }

    #[tokio::test]
    async fn feeds_the_event_payload_to_the_runner_on_stdin() {
        let mut scripted = HashMap::new();
        scripted.insert("cat".to_string(), ok(0, "", ""));
        let runner = FakeHookRunner::new(scripted);
        let hooks = Hooks {
            pre_tool_use: Some(vec![HookMatcher {
                matcher: Some("*".to_string()),
                hooks: vec![HookAction::new("cat")],
            }]),
            ..Hooks::default()
        };
        let payload =
            HookPayload::pre_tool_use("/proj", "bash", serde_json::json!({"command": "ls"}), false);
        run_hooks(&runner, Some(&hooks), &payload).await;
        let calls = runner.calls();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].1.contains("\"name\":\"bash\""));
        assert!(calls[0].1.contains("\"command\":\"ls\""));
        assert_eq!(calls[0].2, "/proj");
    }

    #[tokio::test]
    async fn blocks_pre_tool_use_on_nonzero_exit_surfacing_stderr() {
        let mut scripted = HashMap::new();
        scripted.insert(
            "echo no shell here 1>&2; exit 1".to_string(),
            ok(1, "", "no shell here"),
        );
        let runner = FakeHookRunner::new(scripted);
        let hooks = Hooks {
            pre_tool_use: Some(vec![HookMatcher {
                matcher: Some("bash".to_string()),
                hooks: vec![HookAction::new("echo no shell here 1>&2; exit 1")],
            }]),
            ..Hooks::default()
        };
        let payload = HookPayload::pre_tool_use("/proj", "bash", serde_json::json!({}), false);
        let out = run_hooks(&runner, Some(&hooks), &payload).await;
        assert!(out.blocked);
        assert!(out.reason.unwrap().contains("no shell here"));
    }

    #[tokio::test]
    async fn does_not_block_when_pre_tool_use_hook_exits_zero() {
        let mut scripted = HashMap::new();
        scripted.insert("true".to_string(), ok(0, "", ""));
        let runner = FakeHookRunner::new(scripted);
        let hooks = Hooks {
            pre_tool_use: Some(vec![HookMatcher {
                matcher: Some("bash".to_string()),
                hooks: vec![HookAction::new("true")],
            }]),
            ..Hooks::default()
        };
        let payload = HookPayload::pre_tool_use("/proj", "bash", serde_json::json!({}), false);
        let out = run_hooks(&runner, Some(&hooks), &payload).await;
        assert!(!out.blocked);
    }

    #[tokio::test]
    async fn only_runs_hooks_whose_matcher_globs_the_tool_name() {
        let mut scripted = HashMap::new();
        scripted.insert("exit 1".to_string(), ok(1, "", ""));
        let runner = FakeHookRunner::new(scripted);
        let hooks = Hooks {
            pre_tool_use: Some(vec![HookMatcher {
                matcher: Some("write_file".to_string()),
                hooks: vec![HookAction::new("exit 1")],
            }]),
            ..Hooks::default()
        };

        let bash = run_hooks(
            &runner,
            Some(&hooks),
            &HookPayload::pre_tool_use("/proj", "bash", serde_json::json!({}), false),
        )
        .await;
        assert!(!bash.blocked);

        let write = run_hooks(
            &runner,
            Some(&hooks),
            &HookPayload::pre_tool_use("/proj", "write_file", serde_json::json!({}), false),
        )
        .await;
        assert!(write.blocked);
    }

    #[tokio::test]
    async fn never_blocks_on_post_tool_use_even_on_nonzero_exit() {
        let mut scripted = HashMap::new();
        scripted.insert("echo done; exit 3".to_string(), ok(3, "done", ""));
        let runner = FakeHookRunner::new(scripted);
        let hooks = Hooks {
            post_tool_use: Some(vec![HookMatcher {
                matcher: Some("*".to_string()),
                hooks: vec![HookAction::new("echo done; exit 3")],
            }]),
            ..Hooks::default()
        };
        let payload = HookPayload::post_tool_use(
            "/proj",
            "write_file",
            serde_json::json!({}),
            false,
            "wrote 3 lines",
        );
        let out = run_hooks(&runner, Some(&hooks), &payload).await;
        assert!(!out.blocked);
        assert!(out.output.contains("done"));
        // Non-blocking, but never silent: the non-zero exit must leave a
        // diagnostic for the caller to surface (issue #373, item 6).
        assert_eq!(out.diagnostics.len(), 1);
        assert!(
            out.diagnostics[0].contains("exited 3"),
            "diagnostic must name the exit: {:?}",
            out.diagnostics
        );
    }

    #[tokio::test]
    async fn clean_hooks_produce_no_diagnostics() {
        let mut scripted = HashMap::new();
        scripted.insert("echo ok".to_string(), ok(0, "ok", ""));
        let runner = FakeHookRunner::new(scripted);
        let hooks = Hooks {
            session_start: Some(vec![HookMatcher {
                matcher: None,
                hooks: vec![HookAction::new("echo ok")],
            }]),
            ..Hooks::default()
        };
        let payload = HookPayload::session_start("/proj".to_string());
        let out = run_hooks(&runner, Some(&hooks), &payload).await;
        assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
    }

    #[tokio::test]
    async fn session_start_spawn_failure_lands_in_diagnostics_not_silence() {
        let mut scripted = HashMap::new();
        scripted.insert(
            "typo-cmd".to_string(),
            Err(HookExecError::SpawnFailed {
                command: "typo-cmd".to_string(),
                message: "No such file or directory".to_string(),
            }),
        );
        let runner = FakeHookRunner::new(scripted);
        let hooks = Hooks {
            session_start: Some(vec![HookMatcher {
                matcher: None,
                hooks: vec![HookAction::new("typo-cmd")],
            }]),
            ..Hooks::default()
        };
        let payload = HookPayload::session_start("/proj".to_string());
        let out = run_hooks(&runner, Some(&hooks), &payload).await;
        assert!(!out.blocked, "SessionStart never blocks");
        assert_eq!(out.diagnostics.len(), 1);
        assert!(
            out.diagnostics[0].contains("typo-cmd") && out.diagnostics[0].contains("failed to run"),
            "diagnostic must name the hook and the failure: {:?}",
            out.diagnostics
        );
    }

    #[tokio::test]
    async fn returns_a_noop_when_the_event_has_no_registered_matchers() {
        let runner = FakeHookRunner::new(HashMap::new());
        let hooks = Hooks {
            session_start: Some(vec![HookMatcher {
                matcher: None,
                hooks: vec![HookAction::new("echo x")],
            }]),
            ..Hooks::default()
        };
        let payload = HookPayload::pre_tool_use("/proj", "bash", serde_json::json!({}), false);
        let out = run_hooks(&runner, Some(&hooks), &payload).await;
        assert_eq!(out, HookRunOutcome::default());
    }

    #[tokio::test]
    async fn a_timed_out_hook_blocks_pre_tool_use_with_a_distinguishable_reason() {
        let mut scripted = HashMap::new();
        scripted.insert(
            "sleep 5".to_string(),
            Err(HookExecError::TimedOut {
                command: "sleep 5".to_string(),
                timeout_ms: 50,
            }),
        );
        let runner = FakeHookRunner::new(scripted);
        let hooks = Hooks {
            pre_tool_use: Some(vec![HookMatcher {
                matcher: Some("*".to_string()),
                hooks: vec![HookAction {
                    kind: default_hook_kind(),
                    command: "sleep 5".to_string(),
                    timeout_ms: Some(50),
                    plugin: None,
                }],
            }]),
            ..Hooks::default()
        };
        let payload = HookPayload::pre_tool_use("/proj", "bash", serde_json::json!({}), false);
        let out = run_hooks(&runner, Some(&hooks), &payload).await;
        assert!(out.blocked);
        assert!(out.reason.unwrap().contains("timed out"));
    }

    #[tokio::test]
    async fn a_spawn_failure_is_distinguishable_from_a_completed_nonzero_exit() {
        // Same PreToolUse blocking outcome, but the REASON text proves the
        // two failure modes are structurally different at the port level:
        // one never got an exit code at all.
        let mut scripted = HashMap::new();
        scripted.insert(
            "does-not-exist".to_string(),
            Err(HookExecError::SpawnFailed {
                command: "does-not-exist".to_string(),
                message: "No such file or directory".to_string(),
            }),
        );
        scripted.insert("exit 1".to_string(), ok(1, "", "boom"));
        let runner = FakeHookRunner::new(scripted);

        let spawn_fail_hooks = Hooks {
            pre_tool_use: Some(vec![HookMatcher {
                matcher: Some("*".to_string()),
                hooks: vec![HookAction::new("does-not-exist")],
            }]),
            ..Hooks::default()
        };
        let nonzero_exit_hooks = Hooks {
            pre_tool_use: Some(vec![HookMatcher {
                matcher: Some("*".to_string()),
                hooks: vec![HookAction::new("exit 1")],
            }]),
            ..Hooks::default()
        };
        let payload = HookPayload::pre_tool_use("/proj", "bash", serde_json::json!({}), false);

        let spawn_fail = run_hooks(&runner, Some(&spawn_fail_hooks), &payload).await;
        let nonzero_exit = run_hooks(&runner, Some(&nonzero_exit_hooks), &payload).await;

        assert!(spawn_fail.blocked && nonzero_exit.blocked);
        let spawn_reason = spawn_fail.reason.unwrap();
        let exit_reason = nonzero_exit.reason.unwrap();
        assert!(spawn_reason.contains("failed to start"));
        assert!(exit_reason.contains("boom"));
        assert_ne!(spawn_reason, exit_reason);
    }

    #[tokio::test]
    async fn an_aborted_or_spawn_failed_hook_never_blocks_post_tool_use() {
        let mut scripted = HashMap::new();
        scripted.insert(
            "does-not-exist".to_string(),
            Err(HookExecError::Aborted {
                command: "does-not-exist".to_string(),
            }),
        );
        let runner = FakeHookRunner::new(scripted);
        let hooks = Hooks {
            post_tool_use: Some(vec![HookMatcher {
                matcher: Some("*".to_string()),
                hooks: vec![HookAction::new("does-not-exist")],
            }]),
            ..Hooks::default()
        };
        let payload =
            HookPayload::post_tool_use("/proj", "bash", serde_json::json!({}), false, "result");
        let out = run_hooks(&runner, Some(&hooks), &payload).await;
        assert!(!out.blocked);
    }

    // ---- HookExecError Display + effective timeout ----

    #[test]
    fn hook_exec_error_variants_have_distinct_messages() {
        let timed_out = HookExecError::TimedOut {
            command: "sleep 5".to_string(),
            timeout_ms: 50,
        };
        let aborted = HookExecError::Aborted {
            command: "sleep 5".to_string(),
        };
        let spawn_failed = HookExecError::SpawnFailed {
            command: "sleep 5".to_string(),
            message: "ENOENT".to_string(),
        };
        assert!(timed_out.to_string().contains("timed out after 50ms"));
        assert!(aborted.to_string().contains("aborted"));
        assert!(spawn_failed.to_string().contains("ENOENT"));
        assert_ne!(timed_out.to_string(), aborted.to_string());
    }

    #[test]
    fn effective_timeout_defaults_and_clamps() {
        assert_eq!(
            HookAction::new("x").effective_timeout_ms(),
            DEFAULT_HOOK_TIMEOUT_MS
        );
        let mut action = HookAction::new("x");
        action.timeout_ms = Some(10_000_000);
        assert_eq!(action.effective_timeout_ms(), MAX_HOOK_TIMEOUT_MS);
        let mut action = HookAction::new("x");
        action.timeout_ms = Some(5_000);
        assert_eq!(action.effective_timeout_ms(), 5_000);
    }

    // ---- serde round trip against a real settings.json-shaped payload ----

    #[test]
    fn hooks_deserialize_from_the_real_settings_json_shape() {
        let json = r#"{
            "PreToolUse": [
                { "matcher": "bash", "hooks": [{ "type": "command", "command": "true", "timeoutMs": 5000 }] }
            ],
            "SessionStart": [
                { "hooks": [{ "command": "echo hi" }] }
            ]
        }"#;
        let hooks: Hooks = serde_json::from_str(json).unwrap();
        let pre = hooks.matchers_for(HookEvent::PreToolUse);
        assert_eq!(pre.len(), 1);
        assert_eq!(pre[0].matcher.as_deref(), Some("bash"));
        assert_eq!(pre[0].hooks[0].command, "true");
        assert_eq!(pre[0].hooks[0].timeout_ms, Some(5000));

        let start = hooks.matchers_for(HookEvent::SessionStart);
        assert_eq!(start[0].hooks[0].kind, "command");
        assert!(hooks.matchers_for(HookEvent::PostToolUse).is_empty());
    }

    #[test]
    fn hook_payload_serializes_with_the_expected_json_shape() {
        let payload =
            HookPayload::pre_tool_use("/proj", "bash", serde_json::json!({"command": "ls"}), false);
        let json = serde_json::to_string(&payload).unwrap();
        assert!(json.contains("\"event\":\"PreToolUse\""));
        assert!(json.contains("\"cwd\":\"/proj\""));
        assert!(json.contains("\"name\":\"bash\""));
        assert!(!json.contains("toolResult"));
    }

    /// The tool-metadata half of #2684: the payload spells the advertised
    /// `read_only` bit, so a "deny anything non-read-only" hook is one
    /// `jq` expression instead of a tool-name allowlist.
    #[test]
    fn pre_tool_use_payload_carries_the_advertised_read_only_bit() {
        let payload = HookPayload::pre_tool_use("/proj", "read_file", serde_json::json!({}), true);
        let json = serde_json::to_string(&payload).unwrap();
        assert!(
            json.contains("\"read_only\":true"),
            "the schema's read_only bit must reach the hook's stdin: {json}"
        );
        // ...and a payload written before the field existed still parses.
        let legacy = r#"{"event":"PreToolUse","cwd":"/proj","tool":{"name":"bash","input":{}}}"#;
        let parsed: HookPayload = serde_json::from_str(legacy).unwrap();
        assert!(!parsed.tool.unwrap().read_only, "absent defaults to false");
    }

    /// `Stop` and `PreCompact` are session-shaped, not tool-shaped: a
    /// configured matcher is ignored exactly as `SessionStart`'s is.
    #[test]
    fn stop_and_pre_compact_ignore_the_matcher_field() {
        let matchers = vec![HookMatcher {
            matcher: Some("write_file".to_string()),
            hooks: vec![HookAction::new("echo hi")],
        }];
        for event in [HookEvent::Stop, HookEvent::PreCompact] {
            assert_eq!(
                select_matchers(event, &matchers, None).len(),
                1,
                "{event:?} must run every action regardless of the matcher"
            );
        }
    }

    /// The new settings keys deserialize off a real `settings.json` shape
    /// and the payload constructors carry their event-specific fields.
    #[test]
    fn stop_and_pre_compact_deserialize_and_build_payloads() {
        let json = r#"{
            "Stop": [ { "hooks": [{ "command": "check-todos" }] } ],
            "PreCompact": [ { "hooks": [{ "command": "steer-summary" }] } ]
        }"#;
        let hooks: Hooks = serde_json::from_str(json).unwrap();
        assert_eq!(hooks.matchers_for(HookEvent::Stop).len(), 1);
        assert_eq!(hooks.matchers_for(HookEvent::PreCompact).len(), 1);

        let stop = HookPayload::stop("/proj", "all done");
        let json = serde_json::to_string(&stop).unwrap();
        assert!(json.contains("\"event\":\"Stop\""));
        assert!(json.contains("\"finalText\":\"all done\""));
        let back: HookPayload = serde_json::from_str(&json).unwrap();
        assert_eq!(back, stop);

        let pre_compact = HookPayload::pre_compact("/proj");
        let json = serde_json::to_string(&pre_compact).unwrap();
        assert!(json.contains("\"event\":\"PreCompact\""));
        assert!(!json.contains("finalText"));
        let back: HookPayload = serde_json::from_str(&json).unwrap();
        assert_eq!(back, pre_compact);
    }

    /// `UserPromptSubmit`, `SubagentStart` and `SubagentStop` are
    /// session-shaped, not tool-shaped: a configured matcher is ignored
    /// exactly as `Stop`'s and `PreCompact`'s are.
    #[test]
    fn the_2836_events_ignore_the_matcher_field() {
        let matchers = vec![HookMatcher {
            matcher: Some("write_file".to_string()),
            hooks: vec![HookAction::new("echo hi")],
        }];
        for event in [
            HookEvent::UserPromptSubmit,
            HookEvent::SubagentStart,
            HookEvent::SubagentStop,
        ] {
            assert_eq!(
                select_matchers(event, &matchers, None).len(),
                1,
                "{event:?} must run every action regardless of the matcher"
            );
        }
    }

    /// The three new settings keys deserialize off a real `settings.json`
    /// shape and their payload constructors carry the right fields,
    /// round-tripping byte for byte.
    #[test]
    fn the_2836_events_deserialize_and_build_payloads() {
        let json = r#"{
            "UserPromptSubmit": [ { "hooks": [{ "command": "log-prompt" }] } ],
            "SubagentStart": [ { "hooks": [{ "command": "log-subagent-start" }] } ],
            "SubagentStop": [ { "hooks": [{ "command": "log-subagent-stop" }] } ]
        }"#;
        let hooks: Hooks = serde_json::from_str(json).unwrap();
        assert_eq!(hooks.matchers_for(HookEvent::UserPromptSubmit).len(), 1);
        assert_eq!(hooks.matchers_for(HookEvent::SubagentStart).len(), 1);
        assert_eq!(hooks.matchers_for(HookEvent::SubagentStop).len(), 1);

        let submit = HookPayload::user_prompt_submit("/proj", "fix the flaky test");
        let json = serde_json::to_string(&submit).unwrap();
        assert!(json.contains("\"event\":\"UserPromptSubmit\""));
        assert!(json.contains("\"prompt\":\"fix the flaky test\""));
        let back: HookPayload = serde_json::from_str(&json).unwrap();
        assert_eq!(back, submit);

        let info = HookSubAgentInfo {
            agent_id: "search-1".into(),
            instruction_preview: "find the retry policy".into(),
            depth: 1,
        };
        let start = HookPayload::subagent_start("/proj", info.clone());
        let json = serde_json::to_string(&start).unwrap();
        assert!(json.contains("\"event\":\"SubagentStart\""));
        assert!(json.contains("\"agentId\":\"search-1\""));
        assert!(!json.contains("subagentResult"));
        let back: HookPayload = serde_json::from_str(&json).unwrap();
        assert_eq!(back, start);

        let result = HookSubAgentResult {
            status: stella_protocol::SubAgentStatus::Completed,
            summary: "found it in retry.rs".into(),
            cost_usd: 0.02,
            steps: 3,
        };
        let stop = HookPayload::subagent_stop("/proj", info, result);
        let json = serde_json::to_string(&stop).unwrap();
        assert!(json.contains("\"event\":\"SubagentStop\""));
        assert!(json.contains("\"status\":\"completed\""));
        let back: HookPayload = serde_json::from_str(&json).unwrap();
        assert_eq!(back, stop);
    }
}
