// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 Oxagen, Inc. Commercial licensing: licensing@oxagen.sh

//! Sub-agents: a bounded child turn with its own budget and its own
//! transcript, run to completion, returning only its summary to the parent
//! (#922).
//!
//! # The value is context economy
//!
//! A parent answering "which of these 40 files defines the retry policy"
//! reads all 40 results into its own history, where they stay for the rest
//! of the session and are re-sent on *every* subsequent step. A sub-agent
//! absorbs that cost in a transcript that is discarded and hands back a
//! paragraph. `stella fleet` fans work across processes; this is the other
//! axis, and the two compound.
//!
//! # Why the engine barely needed changing
//!
//! [`Engine`] holds no conversation state, so a child is a struct literal
//! over the parent's fields with four of them replaced. [`BudgetGuard`] is
//! `Copy` with pure arithmetic, so a child allowance is a *value*
//! ([`BudgetGuard::carve`]) rather than shared mutable state. Every I/O seam
//! is already a trait object behind a shared reference, so a restricted tool
//! set is [`ReadOnlyTools`] and nothing else.
//!
//! # The five contracts
//!
//! **Budget is carved, never separate.** The child's ceiling is
//! `min(requested, parent's remaining headroom)` — see
//! [`BudgetGuard::carve`]. A child therefore cannot spend a parent past a
//! configured cap even when the caller asks for more than is left, which is
//! what keeps `--spend-limit` a *hard* ceiling once turns nest. Spend settles
//! back into the parent exactly once, on every path including failure.
//! A carve with no room under an enforced cap refuses the spawn outright
//! rather than paying for the one model call that budget-checking-between-
//! steps would always let through.
//!
//! **Tools are read-only by default.** Write access is opt-in per spawn.
//! Beyond the obvious safety argument this is also the *fast* default: the
//! engine's speculation pump (`crate::speculation`) overlaps
//! speculation-safe read-only tool calls with the response still
//! streaming, so a read-only child hides most of its I/O behind
//! generation on every step.
//!
//! **Failure is data.** [`SubAgentOutcome`] is a value the parent reasons
//! about, never an error that kills the parent turn. A child that aborts on
//! its carve, its step cap, or loop detection still returns the last text it
//! produced — salvaged from the transcript being discarded — so paid work is
//! not thrown away with the context it lived in.
//!
//! **The report is capped, and the cap is enforced.** An unbounded summary
//! would cost the parent the context the child saved it.
//! [`SubAgentSpec::max_report_chars`] clamps what crosses back, and
//! `truncated` says so rather than hiding it.
//!
//! **Every seam the parent has, the child has** — except the one it must
//! not. This fork is built through [`Engine::assemble`], whose
//! [`TurnCapabilities`] has no `Default`, so a seam added later cannot reach
//! a child as an unexamined `None` (#3387). The per-`with_*` builders leave
//! each seam unset, which is how a hand-rolled verifier engine once dropped
//! all three. What the child carries:
//!
//! - The pause gate propagates. A child that ignored it would keep spending
//!   through a pause.
//! - The **soft stop** propagates, so "end this turn" ends the child too.
//! - Steering messages **do not**. [`TurnSteering::drain_steering`] is
//!   destructive by contract, so a child that inherited it would silently
//!   eat a message the user addressed to the parent. [`ChildSteering`] is
//!   the view that resolves this: stoppable, but never a message thief.
//!
//! # Event plane
//!
//! A child's events must be attributable without being mistaken for the
//! parent's stage boundaries. Rather than adding an agent field to every
//! [`AgentEvent`] case, one
//! [`SubAgentPhase::Started`]/[`Finished`](SubAgentPhase::Finished) bracket
//! carries the attribution and the child's own `Stage`/`Complete` (plus its
//! narration and its carve-scoped `BudgetTick`) are dropped at the boundary.
//! `stella_protocol::subagent_event` documents each drop and why;
//! [`forwards_to_parent`] is the executable form. `StepUsage` is forwarded —
//! it is the metering record, and dropping it is exactly how child cost
//! would vanish from `stella stats` and quietly falsify `$/resolved task`.
//!
//! Beside the event stream, a `SubagentStart`/`SubagentStop` shell hook rides
//! the same bracket, observe-only on `PostToolUse`'s posture: nothing it
//! prints can veto or rewrite a child. `CancelBracket`'s drop path does not
//! fire it, having no async context to spawn a subprocess from.
//!
//! **Four events are the exception** (#4383, #4624). `StepUsage`,
//! `UsageIncomplete`, `ToolStart` and `ToolResult` carry a `sub_agent_id`,
//! stamped by `child_sender`. The bracket cannot answer for them: independent
//! delegates are dispatched *concurrently*, so their events interleave on the
//! parent's one stream and no `Started`/`Finished` pair encloses any
//! particular call. Without the field a turn's whole cost reads as the lead's,
//! and `tool_calls` — which projects from the tool pair — cannot say which
//! child ran a call.
//!
//! The bracket survives cancellation (#1954): a caller that drops the
//! future mid-flight — a latency ceiling, a hard cancel — still gets a
//! `Finished` carrying the committed step count and cost (`CancelBracket`),
//! after the engine's own drop guards have emitted the abandoned call's
//! `UsageIncomplete { Cancelled }` envelope and settled the money.
//!
//! # Nesting
//!
//! [`SubAgentSpec::depth`] is checked against [`MAX_SUB_AGENT_DEPTH`] before
//! the first model call. There is no engine-level depth counter:
//! the one model-callable spawn surface (`stella-tools`' `delegate` tool) pins
//! `depth: 1`, and a child runs behind [`ReadOnlyTools`], which never
//! advertises that tool — so recursion is not reachable from a prompt. Any
//! further spawn surface MUST thread `parent_depth + 1` into the spec it
//! builds — that is the contract this cap enforces, and `depth` rides the
//! `Started` event so a violation is visible in any journal.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use stella_protocol::{
    AgentEvent, BuiltinLane, CompletionMessage, MessageRole, ModelCallRole, Provider,
    SubAgentPhase, SubAgentStatus, TurnLane,
};
use tokio::sync::mpsc::UnboundedSender;

use crate::budget::BudgetGuard;
use crate::bus::HookBus;
use crate::driver::capabilities::TurnCapabilities;
use crate::driver::{Engine, EngineConfig, HooksHandle, TurnOutcome};
use crate::event_sender::EventSender;
use crate::hooks::{HookPayload, HookSubAgentInfo, HookSubAgentResult, run_hooks};
use crate::ports::{ReadOnlyTools, ToolExecutor, TurnControls, TurnSteering};

/// How deep sub-agents may nest. A child of the top-level turn is depth 1.
///
/// Two, not one: a coordinator child that farms out its own searches is a
/// real shape. Beyond that the context saving is swamped by the per-child
/// prompt overhead, and the failure modes stop being debuggable.
pub const MAX_SUB_AGENT_DEPTH: u8 = 2;

/// Runs a sub-agent on behalf of a *tool*, which cannot build an [`Engine`]
/// of its own.
///
/// [`Engine::run_sub_agent`] needs a provider, a sleeper, a tool set and a
/// budget — all of which the engine holds by short-lived reference during the
/// turn a tool executes inside. This port is the inversion: the host (which
/// owns all four for real) implements it, a tool holds one behind an `Arc`,
/// and the two never have to name each other's lifetimes.
///
/// # Budget
///
/// An implementation carves the child from a **pool** it owns, not from the
/// caller's guard — the engine has that borrowed mutably for the whole turn.
/// The spend it charges must land in a [`SubAgentSpendLedger`] the executor
/// drains via [`ToolExecutor::drain_sub_agent_spend_usd`], which is what
/// folds it back into the parent at the next step boundary.
///
/// # Failure
///
/// Returns [`SubAgentOutcome`], never an error: a dispatcher that cannot run
/// anything at all (its host is gone, no provider is configured) reports
/// [`SubAgentOutcome::Refused`] so the model gets a tool result it can reason
/// about rather than the turn dying under it.
/// # Interruption
///
/// A dispatcher is session-scoped and the seams that stop a turn are
/// turn-scoped, so the two must be joined explicitly: an implementation is
/// expected to read the *current* turn's [`TurnControls`] at dispatch time
/// and hand them to the engine it builds, via [`Engine::with_turn_controls`].
/// Without that a paused session keeps spending inside a child, and a soft
/// stop ends the parent while the child runs on.
#[async_trait]
pub trait SubAgentDispatcher: Send + Sync {
    async fn dispatch(&self, spec: SubAgentSpec) -> SubAgentOutcome;
}

/// Dispatching through a handle a host still holds.
///
/// A session installs exactly one dispatcher and keeps an `Arc` to it, because
/// two of them would be two pools, two carves and two ledgers over the same
/// session. Anything else that wants to spend a child turn — the plugin
/// host's child-turn plane is the standing example — therefore has an
/// `Arc<dyn SubAgentDispatcher>` in hand and nothing to convert it into.
/// Without this impl each such caller writes the same one-method forwarding
/// newtype, which is a second place for the contract above to drift.
#[async_trait]
impl<D: SubAgentDispatcher + ?Sized> SubAgentDispatcher for std::sync::Arc<D> {
    async fn dispatch(&self, spec: SubAgentSpec) -> SubAgentOutcome {
        (**self).dispatch(spec).await
    }
}

impl<'a> Engine<'a> {
    /// Attach a turn's boundary controls in their owned form.
    ///
    /// The `&'a` on `controls` rather than on each port is what makes this
    /// usable from a session-scoped host: it holds the `Arc`s, hands out a
    /// borrow of the pair for as long as the engine it just built lives, and
    /// never has to name the lifetime of the turn the seams came from.
    ///
    /// Set on the *parent* engine, not the child's — [`Self::run_sub_agent`]
    /// propagates the gate as-is and narrows the steering to
    /// [`ChildSteering`], so this one call is what gives a child both the
    /// pause and the stop while keeping it from stealing the parent's queued
    /// messages.
    ///
    /// Absent seams are left absent rather than overwritten. An engine that
    /// already carries a per-turn `&dyn` gate keeps it when `controls` has
    /// none. So a gate the seam set bound stays bound. The two do not race.
    #[must_use]
    pub fn with_turn_controls(mut self, controls: &'a TurnControls) -> Self {
        if let Some(gate) = controls.gate.as_deref() {
            self.gate = Some(gate);
        }
        if let Some(steering) = controls.steering.as_deref() {
            self.steering = Some(steering);
        }
        self
    }
}

/// Sub-agent spend awaiting fold-in to a parent budget, in USD.
///
/// Written by whatever dispatches children, drained once per step-boundary
/// budget check through [`ToolExecutor::drain_sub_agent_spend_usd`]. Mirrors
/// `stella-store`'s `McpUsageLedger` shape and its drain-once discipline
/// for the same reason: charging the same dollars twice is worse than
/// charging them late.
pub type SubAgentSpendLedger = Arc<Mutex<f64>>;

/// Add a finished child's spend to the ledger, tolerating a poisoned lock —
/// accounting must never take down a tool call. (It may, however, arrive
/// late; that is what the drain-at-step-boundary contract is for.)
pub fn push_sub_agent_spend(ledger: &SubAgentSpendLedger, cost_usd: f64) {
    let mut total = ledger.lock().unwrap_or_else(|p| p.into_inner());
    *total += cost_usd;
}

/// Take everything recorded so far, leaving the ledger at zero.
pub fn drain_sub_agent_spend(ledger: &SubAgentSpendLedger) -> f64 {
    let mut total = ledger.lock().unwrap_or_else(|p| p.into_inner());
    std::mem::replace(&mut *total, 0.0)
}

/// What a parent asks a child to do, and the bounds it must respect.
///
/// Every bound has a finite default: a spec built with [`Default`] and only
/// `instruction` set is already safe to run. Nothing here is `Option` in the
/// "unbounded" sense except `budget_usd`, and that one is clamped by the
/// parent's headroom regardless (see [`BudgetGuard::carve`]).
#[derive(Debug, Clone)]
pub struct SubAgentSpec {
    /// Stable id for this child, unique within the parent turn. Rides both
    /// lifecycle events and the extension bus's ambient attribution.
    pub agent_id: String,
    /// The child's system prompt. `None` seeds no system message — the
    /// child then inherits nothing but its instruction, which is the right
    /// default for a task the parent describes in full.
    pub system_prompt: Option<String>,
    /// The task, seeded as the child's first user message.
    pub instruction: String,
    /// Hard cap on the child's model calls, or `None` for none.
    ///
    /// A research child gets one (`Default` sets it): its report is what the
    /// parent wanted, and a bounded search is the whole economy of the
    /// primitive. A child that *is* the work — a best-of-N candidate standing
    /// in for the parent's own turn — carries the parent's cap, which by
    /// default is none (`EngineConfig::max_steps`).
    ///
    /// The engine that runs the child holds it to that engine's own cap too.
    /// A child never takes more steps than its host may.
    pub max_steps: Option<usize>,
    /// Output-token cap per child call.
    pub max_output_tokens: Option<u32>,
    /// Sampling temperature for the child. `Some(0.0)` for anything whose
    /// output the parent will parse.
    pub temperature: Option<f32>,
    /// Hard cap on the characters that may cross back into the parent.
    /// This is the context-economy guarantee in mechanism form — see the
    /// module docs.
    pub max_report_chars: usize,
    /// Requested USD carve, clamped to the parent's remaining headroom.
    /// `None` requests the whole headroom, which is still bounded whenever
    /// the parent is.
    pub budget_usd: Option<f64>,
    /// Whether the child may mutate the workspace. `false` runs it behind
    /// [`ReadOnlyTools`], enforced at execution time rather than by prompt.
    pub write_access: bool,
    /// Attribution role for the child's model calls.
    ///
    /// A **receipt** label, and not a routing decision: it answers
    /// "what was this call for?" so a cost report can group by job. Which model
    /// serves the child is [`Self::seat`]'s question, and the two are kept
    /// apart because this enum is closed and core-owned while the set of jobs a
    /// plugin invents is neither.
    pub role: ModelCallRole,
    /// The name of the seat this child runs on, as its requester spelled it.
    ///
    /// **Opaque to the engine, by design.** A plugin declares the roles its
    /// process needs and sends a bare role name. The host writes the plugin
    /// half in front of it, so the value that reaches this field is a whole
    /// seat key, `<plugin-id>/<role>` — `"vera/verifier"`,
    /// `"acme-plan/planner"`. `stella-plugin`'s `seat_key` is the one place a
    /// key is built. The host then resolves the whole string against whatever
    /// model the *user* assigned to it under `[seats]`.
    ///
    /// Nothing in `stella-core` may branch on the contents of this string:
    /// the moment the engine knows that `"planner"` means planning, the set of
    /// processes a plugin can express is capped at the set core anticipated,
    /// which is the coupling the wrapper socket exists to remove. The engine
    /// does not split the key either. A half is something a screen shows, not
    /// something a lookup reads.
    ///
    /// `None` means "the requester named no seat", which every caller resolves
    /// to the session's own model. A `delegate` child carries `None`, and so
    /// does an unassigned seat, so a plugin that declares a `planner` role
    /// runs single-model until a user decides otherwise — the plugin describes
    /// its process, and whether that process is multi-model is the user's
    /// choice, never the plugin's and never core's.
    pub seat: Option<String>,
    /// Receipt turn slot. Context receipts key on
    /// `(execution_id, turn_instance, step, call_seq)` and every turn
    /// restarts `step` at 0, so a child sharing the parent's slot would
    /// silently overwrite the parent's manifests in the store.
    pub turn_instance: u32,
    /// Nesting depth of the child being spawned; `1` for a child of the
    /// top-level turn. See [`MAX_SUB_AGENT_DEPTH`].
    pub depth: u8,
    /// Compaction budget for the child's private transcript, in tokens.
    /// `None` inherits the parent's — the right default, since a child doing
    /// broad search needs no less room than the turn that spawned it.
    pub compaction_budget_tokens: Option<u64>,
    /// Reasoning-effort override for the child's model calls (#2682 — a
    /// forked skill's `effort:` frontmatter). `None` inherits the parent's.
    pub effort: Option<stella_protocol::ReasoningEffort>,
    /// Exact advertised tool names the child may see and execute (#2682 — a
    /// forked skill's `allowed-tools` grant, already resolved to concrete
    /// names by the caller). `None` leaves the surface unrestricted. This
    /// only ever narrows: it composes with [`ReadOnlyTools`] and with
    /// whatever policy layers the parent's tool stack already enforces, so a
    /// grant can never re-enable a tool something above denied.
    pub allowed_tools: Option<Vec<String>>,
}

impl Default for SubAgentSpec {
    fn default() -> Self {
        Self {
            agent_id: "sub-agent".to_string(),
            system_prompt: None,
            instruction: String::new(),
            // Enough for a real search-and-read task; small enough that a
            // confused child cannot become a work session.
            max_steps: Some(16),
            max_output_tokens: None,
            temperature: None,
            // ~2k tokens: a substantial paragraph plus a code excerpt, and
            // an order of magnitude below what the transcript it replaces
            // would have cost the parent on every later step.
            max_report_chars: 8_000,
            budget_usd: None,
            write_access: false,
            role: ModelCallRole::Worker,
            // No seat named → the session's own model, which is what every
            // child ran on before seats existed.
            seat: None,
            turn_instance: 0,
            depth: 1,
            compaction_budget_tokens: None,
            effort: None,
            allowed_tools: None,
        }
    }
}

impl SubAgentSpec {
    /// A read-only child with the given id and task — the common case.
    #[must_use]
    pub fn read_only(agent_id: impl Into<String>, instruction: impl Into<String>) -> Self {
        Self {
            agent_id: agent_id.into(),
            instruction: instruction.into(),
            ..Self::default()
        }
    }
}

/// The runtime seams a child needs that the parent [`Engine`] does not
/// already carry.
///
/// `provider` is separate because a child is very often served by a
/// *different* model than its parent — a cheap searcher, a cross-family
/// verifier — and taking it here keeps that a per-spawn decision instead of a
/// second engine the caller has to assemble.
#[derive(Clone, Copy)]
pub struct SubAgentHost<'a> {
    /// The provider serving the child's calls.
    pub provider: &'a dyn Provider,
    /// The extension bus, when the caller owns one. Its ambient agent id is
    /// set for the child's lifetime and restored to whatever it displaced on
    /// the way out, including on an unwind — see [`AgentAttribution`].
    pub bus: Option<&'a HookBus>,
}

impl<'a> SubAgentHost<'a> {
    /// A host with no extension bus attached.
    #[must_use]
    pub fn new(provider: &'a dyn Provider) -> Self {
        Self {
            provider,
            bus: None,
        }
    }

    /// Attach the extension bus that should attribute the child's events.
    #[must_use]
    pub fn with_bus(mut self, bus: &'a HookBus) -> Self {
        self.bus = Some(bus);
        self
    }
}

/// What the parent gets back. The only thing that may enter the parent's
/// transcript — everything the child read, called, and reasoned through is
/// gone by the time this exists.
#[derive(Debug, Clone, PartialEq)]
pub struct SubAgentReport {
    /// The child's answer, already clamped to
    /// [`SubAgentSpec::max_report_chars`].
    pub summary: String,
    /// Whether the clamp cut it. Never silent.
    pub truncated: bool,
    /// The child's total spend, already settled into the parent's guard.
    pub cost_usd: f64,
    /// Model calls the child made.
    pub steps: usize,
    /// Messages the child's private transcript grew by — the context the
    /// parent did not have to carry, and did not have to re-send on every
    /// step for the rest of the session.
    pub absorbed_messages: usize,
}

/// How a child turn ended. A typed result the parent reasons about — never
/// an `Err` that kills the parent turn.
#[derive(Debug, Clone, PartialEq)]
pub enum SubAgentOutcome {
    /// The child reached a final answer with no further tool calls.
    Completed(SubAgentReport),
    /// The child's turn aborted cleanly at a step boundary — its carve, its
    /// step cap, loop detection, exhausted retries. `report.summary` carries
    /// whatever text it had already produced, which may be empty.
    Incomplete {
        report: SubAgentReport,
        reason: String,
    },
    /// The child never ran: refused before its first model call. Cost is
    /// exactly zero.
    Refused { reason: String },
}

impl SubAgentOutcome {
    /// The report, on the two paths that produced one.
    #[must_use]
    pub fn report(&self) -> Option<&SubAgentReport> {
        match self {
            SubAgentOutcome::Completed(report) | SubAgentOutcome::Incomplete { report, .. } => {
                Some(report)
            }
            SubAgentOutcome::Refused { .. } => None,
        }
    }

    /// What the child spent — zero on a refusal, real on every other path.
    #[must_use]
    pub fn cost_usd(&self) -> f64 {
        self.report().map_or(0.0, |report| report.cost_usd)
    }

    /// The child's answer, or `""` when it never produced one. Convenience
    /// for a caller that treats partial work the same as complete work.
    #[must_use]
    pub fn summary(&self) -> &str {
        self.report().map_or("", |report| report.summary.as_str())
    }

    fn status(&self) -> SubAgentStatus {
        match self {
            SubAgentOutcome::Completed(_) => SubAgentStatus::Completed,
            SubAgentOutcome::Incomplete { .. } => SubAgentStatus::Incomplete,
            SubAgentOutcome::Refused { .. } => SubAgentStatus::Refused,
        }
    }

    fn reason(&self) -> Option<&str> {
        match self {
            SubAgentOutcome::Completed(_) => None,
            SubAgentOutcome::Incomplete { reason, .. } | SubAgentOutcome::Refused { reason } => {
                Some(reason.as_str())
            }
        }
    }
}

/// A child's view of the parent's [`TurnSteering`]: honors the soft stop,
/// never consumes the parent's queued messages.
///
/// [`TurnSteering::drain_steering`] is destructive by contract — "whatever
/// this returns WILL be injected, so the implementation owns dedup" — so a
/// child that inherited the parent's steering directly would swallow a
/// message the user wrote to the parent, with no way to get it back. The
/// stop flag is latched and non-destructive, so forwarding it is free and
/// keeps a child interruptible.
pub struct ChildSteering<'a> {
    parent: &'a dyn TurnSteering,
}

impl<'a> ChildSteering<'a> {
    #[must_use]
    pub fn new(parent: &'a dyn TurnSteering) -> Self {
        Self { parent }
    }
}

impl TurnSteering for ChildSteering<'_> {
    fn drain_steering(&self) -> Vec<String> {
        Vec::new()
    }

    fn soft_stop_requested(&self) -> bool {
        self.parent.soft_stop_requested()
    }
}

/// Sets the extension bus's ambient agent id for a child's lifetime and
/// restores what it displaced on drop.
///
/// A guard rather than a set/clear pair because the restore must survive the
/// child's turn future being dropped mid-flight — a hard cancel, a panic in
/// a tool — otherwise the parent's remaining events are attributed to a
/// child that is no longer running.
pub struct AgentAttribution<'a> {
    bus: Option<&'a HookBus>,
    /// The stack entry this guard owns, removed on drop.
    ///
    /// A token rather than the displaced value (#1853): restoring what was
    /// displaced is only correct while scopes nest strictly, and two sibling
    /// children overlap. Removing *this* entry leaves a later sibling's
    /// attribution standing and cannot resurrect an earlier one.
    token: Option<crate::bus::attribution::AttributionToken>,
}

impl<'a> AgentAttribution<'a> {
    /// Enter attribution for `agent_id`. A `None` bus makes this a no-op,
    /// so callers without an extension bus pay nothing.
    #[must_use]
    pub fn enter(bus: Option<&'a HookBus>, agent_id: &str) -> Self {
        let token = bus.map(|bus| bus.push_agent(agent_id.to_string()));
        Self { bus, token }
    }
}

impl Drop for AgentAttribution<'_> {
    fn drop(&mut self) {
        if let (Some(bus), Some(token)) = (self.bus, self.token.as_ref()) {
            bus.drop_agent(token);
        }
    }
}

/// Whether one of a child's events crosses into the parent's stream.
///
/// The drop set is small and each entry is justified in
/// `stella_protocol::subagent_event`'s module docs. Note the direction of
/// the default: this is a `matches!` deny-list, so a *new* [`AgentEvent`]
/// case forwards. That is deliberate — the failure mode of forwarding
/// something cosmetic is a redundant line in a HUD, while the failure mode
/// of dropping something is child spend silently vanishing from the
/// accounting. Fail toward visible.
#[must_use]
pub fn forwards_to_parent(event: &AgentEvent) -> bool {
    !matches!(
        event,
        // The parent (or the pipeline above it) is the sole authority for
        // stage boundaries and for the terminal event of a run.
        AgentEvent::Stage { .. }
            | AgentEvent::TurnComplete { .. }
            // The child's narration is a draft of its report; the report is
            // delivered exactly once, on `Finished`.
            | AgentEvent::Text { .. }
            | AgentEvent::TextDelta { .. }
            | AgentEvent::Reasoning { .. }
            // A tick reports the emitting guard's numbers, and the child's
            // guard holds the carve, not the session.
            | AgentEvent::BudgetTick { .. }
    )
}

/// Truncate to `max` characters on a char boundary, appending `…` when cut.
/// Returns whether it cut, because a clamped report must never look
/// exhaustive.
pub(crate) fn truncate_marked(s: &str, max: usize) -> (String, bool) {
    if s.chars().count() <= max {
        return (s.to_string(), false);
    }
    let cut: String = s.chars().take(max).collect();
    (format!("{cut}…"), true)
}

/// Truncate to `max` characters on a char boundary, appending `…` when cut.
pub(crate) fn truncate_chars(s: &str, max: usize) -> String {
    truncate_marked(s, max).0
}

/// Characters of the instruction carried on the `Started` event. The event
/// stream is journaled, so this is a display preview, never the prompt.
const INSTRUCTION_PREVIEW_CHARS: usize = 200;

impl Engine<'_> {
    /// Run a bounded child turn and return only its summary.
    ///
    /// See the module docs for the five contracts this upholds. `budget` is
    /// `&mut` because the child's spend settles into it before this returns —
    /// on every path, including a child that aborted.
    pub async fn run_sub_agent(
        &self,
        host: SubAgentHost<'_>,
        spec: &SubAgentSpec,
        budget: &mut BudgetGuard,
        events: &UnboundedSender<AgentEvent>,
    ) -> SubAgentOutcome {
        let events = EventSender::new(events.clone());
        self.run_sub_agent_with_sender(host, spec, budget, &events)
            .await
    }

    /// [`Self::run_sub_agent`] with a caller-supplied ordered event
    /// boundary, mirroring [`Engine::run_turn_with_sender`]: a paid
    /// `StepUsage` from the child cannot return to its engine before the
    /// caller's durability boundary has completed.
    pub async fn run_sub_agent_with_sender(
        &self,
        host: SubAgentHost<'_>,
        spec: &SubAgentSpec,
        budget: &mut BudgetGuard,
        events: &EventSender,
    ) -> SubAgentOutcome {
        let mut carve = budget.carve(spec.budget_usd);
        let instruction_preview = truncate_chars(&spec.instruction, INSTRUCTION_PREVIEW_CHARS);
        let _ = events.send(AgentEvent::SubAgent {
            phase: SubAgentPhase::Started {
                agent_id: spec.agent_id.clone(),
                instruction_preview: instruction_preview.clone(),
                budget_usd: carve.session_limit_usd(),
                write_access: spec.write_access,
                depth: spec.depth,
                // The same resolution `run_child_turn` hands the child's
                // engine, so the bracket records what the calls actually
                // ran at.
                effort: spec.effort.or(self.config.effort),
                // The requester's own word for this child's job, forwarded
                // untouched. The metering rows say only that some other
                // participant spent these calls; this bracket is where the
                // name lives, so a consumer reads what ran rather than a
                // spelling compiled into it.
                seat: spec.seat.clone(),
            },
        });
        let subagent_info = HookSubAgentInfo {
            agent_id: spec.agent_id.clone(),
            instruction_preview,
            depth: spec.depth,
        };
        self.run_subagent_hooks(
            HookPayload::subagent_start(self.config.cwd.clone(), subagent_info.clone())
                .with_session_context(self.config.session_context.as_ref()),
            events,
        )
        .await;
        // The committed tally, owned HERE rather than inside the child turn
        // so the cancel bracket below can report it after the turn future is
        // gone (#1954). Written by `child_sender` as each `StepUsage` passes
        // the boundary.
        let tally = Arc::new(CommittedTally::default());
        // Armed between `Started` and the normal `Finished`: a caller that
        // drops this future mid-flight (a latency ceiling, a hard cancel)
        // still owes the stream a balanced bracket, and only this frame can
        // pay it — the dropped turn future cannot. See `CancelBracket`.
        let mut bracket = CancelBracket {
            events: events.clone(),
            agent_id: spec.agent_id.clone(),
            tally: tally.clone(),
            armed: true,
        };

        // The one seam that reads `self.config.tool_timeout`. Its result
        // feeds `refusal()` first, then the child's own carve on every
        // other path.
        let deadline = bounded_by_ceiling(
            carve.task_deadline(),
            self.config.tool_timeout,
            self.sleeper.now(),
        );
        let outcome = match refusal(spec, &carve, &deadline) {
            Some(refusal) => SubAgentOutcome::Refused {
                reason: refusal.to_string(),
            },
            None => {
                let deadline = deadline.expect(
                    "refusal() returns Some for every Err case above; reaching here means Ok",
                );
                // Set here, on the carve the caller still owns, rather than
                // adding a parameter to `run_child_turn` for one field of a
                // struct it already receives.
                carve.set_task_deadline(deadline);
                self.run_child_turn(host, spec, carve, budget, events, &tally)
                    .await
            }
        };
        bracket.armed = false;

        let _ = events.send(AgentEvent::SubAgent {
            phase: SubAgentPhase::Finished {
                agent_id: spec.agent_id.clone(),
                status: outcome.status(),
                summary: outcome.summary().to_string(),
                truncated: outcome.report().is_some_and(|report| report.truncated),
                cost_usd: outcome.cost_usd(),
                steps: outcome.report().map_or(0, |report| report.steps),
                absorbed_messages: outcome
                    .report()
                    .map_or(0, |report| report.absorbed_messages),
                reason: outcome.reason().map(str::to_string),
            },
        });
        // Not fired on the cancel-drop path (`CancelBracket::drop`): that is
        // a `Drop` impl, and firing a hook there would mean spawning a
        // subprocess with no async context to await it in — the same "no I/O
        // in the engine" boundary this crate holds everywhere else. A
        // dropped child's own `Finished` event still reaches the transcript
        // (`CancelBracket`); only the observer hook is skipped for it.
        self.run_subagent_hooks(
            HookPayload::subagent_stop(
                self.config.cwd.clone(),
                subagent_info,
                HookSubAgentResult {
                    status: outcome.status(),
                    summary: outcome.summary().to_string(),
                    cost_usd: outcome.cost_usd(),
                    steps: outcome.report().map_or(0, |report| report.steps),
                },
            )
            .with_session_context(self.config.session_context.as_ref()),
            events,
        )
        .await;
        outcome
    }

    /// Run one `SubagentStart`/`SubagentStop` chain — observe-only, on
    /// [`PostToolUse`](crate::hooks::HookEvent::PostToolUse)'s posture
    /// rather than `PreToolUse`'s: the parent already decided to delegate,
    /// so nothing here may veto or rewrite the child. A failing hook is a
    /// diagnostic, never a block.
    async fn run_subagent_hooks(&self, payload: HookPayload, events: &EventSender) {
        let Some(handle) = self.hooks else {
            return;
        };
        let (hooks, runner) = handle.parts();
        let outcome = run_hooks(runner, Some(hooks), &payload).await;
        crate::driver::user_hooks::send_hook_messages(
            payload.event,
            &outcome.system_messages,
            Some(events),
        );
        if !outcome.diagnostics.is_empty() {
            let _ = events.send(AgentEvent::Error {
                message: format!(
                    "{} hook problem(s) (non-blocking): {}",
                    payload.event,
                    outcome.diagnostics.join("; ")
                ),
                retryable: true,
            });
        }
    }

    /// The child turn proper: build it, run it, settle it. Split out so
    /// [`Self::run_sub_agent_with_sender`] reads as the lifecycle it is —
    /// bracket, decide, bracket — with the engine assembly out of the way.
    async fn run_child_turn(
        &self,
        host: SubAgentHost<'_>,
        spec: &SubAgentSpec,
        mut carve: BudgetGuard,
        budget: &mut BudgetGuard,
        events: &EventSender,
        tally: &Arc<CommittedTally>,
    ) -> SubAgentOutcome {
        // Attribution is entered before anything the child could emit and
        // released by drop, so an unwind cannot leave the parent's later
        // events wearing the child's id.
        let _attribution = AgentAttribution::enter(host.bus, &spec.agent_id);

        // A skill's allowed-tools grant (#2682), enforced at execution time
        // like the read-only view below: a child scoped to a grant
        // structurally cannot see or call anything outside it. Layered
        // UNDER the read-only view so both restrictions intersect — order
        // is immaterial to the result, but the grant must wrap the parent's
        // full stack so operator policy below it still holds.
        let granted = spec
            .allowed_tools
            .as_deref()
            .map(|names| crate::ports::GrantedTools::new(self.tools, names));
        let grant_base: &dyn ToolExecutor = match &granted {
            Some(view) => view,
            None => self.tools,
        };
        // Read-only is enforced at execution time by the view, not by the
        // prompt: a child without write access structurally cannot mutate
        // the workspace even if it tries.
        let read_only = (!spec.write_access).then(|| ReadOnlyTools::new(grant_base));
        let tools: &dyn ToolExecutor = match &read_only {
            Some(view) => view,
            None => grant_base,
        };

        let child_steering = self.steering.map(ChildSteering::new);
        let steering = child_steering
            .as_ref()
            .map(|steering| steering as &dyn TurnSteering);

        let child = Engine::assemble(
            host.provider,
            tools,
            EngineConfig {
                max_output_tokens: spec.max_output_tokens,
                temperature: spec.temperature,
                // A forked skill's `effort:` override (#2682); absent, the
                // child thinks as hard as its parent does.
                effort: spec.effort.or(self.config.effort),
                // The host's cap binds the child as well. A caller that caps
                // a run's steps caps every agent in it, so a child asking for
                // more than its host may gets the host's cap.
                max_steps: tighter_step_cap(spec.max_steps, self.config.max_steps),
                turn_instance: spec.turn_instance,
                compaction_budget_tokens: spec
                    .compaction_budget_tokens
                    .unwrap_or(self.config.compaction_budget_tokens),
                // The one seam the child must NOT inherit. A sink is bound to a
                // session, and a child turn is not the session's turn — it runs
                // inside one of the parent's tool calls, while the parent's own
                // turn is mid-flight.
                //
                // Inheriting it is actively destructive in both directions:
                // every child step would overwrite the parent's resume point
                // with the CHILD's transcript, and the child reaching a terminal
                // outcome would call `discard` — retracting the parent's resume
                // point while the parent still needs it. A crash just after a
                // child finished would then find either nothing to resume from
                // or a conversation belonging to a different agent.
                //
                // A child is not separately resumable, and does not need to be:
                // its work is bounded, its result lands in the parent's
                // transcript, and a resumed parent re-runs the tool call like
                // any other. Giving children their own sink would need a session
                // identity per child, which nothing mints.
                checkpoint_sink: None,
                ..self.config.clone()
            },
            self.sleeper,
            // Every seam the parent has, the child has — and since #3387 that
            // is a claim the compiler checks. `TurnCapabilities` has no
            // `Default`, so a seam added to the engine later cannot reach this
            // fork as a silent `None`: this literal stops compiling until
            // somebody decides what a child does with it. That is the
            // difference between the decision below and the ones that used to
            // read identically to an oversight.
            TurnCapabilities {
                call_role: spec.role,
                // This fork is the subagent-fork lane, and now says so
                // (#3410). Naming it here is what lets a reader group a
                // child's turns apart from the parent's.
                lane: Some(TurnLane::Builtin(BuiltinLane::SubagentFork)),
                hooks: self.hooks.map(HooksHandle::parts),
                // The child's hooks route approvals the same way the parent's
                // do: a hook asking for a human is asking about the session's
                // workspace, whichever agent's call tripped it (#2684).
                hook_approvals: self.hook_approvals,
                // The drift map is keyed per model, so a cross-family child
                // learns its own model's drift without blending into the
                // parent's — and starts warm instead of cold.
                calibration: self.calibration,
                gate: self.gate,
                steering,
                // Not inherited: the re-query plane belongs to the session's own
                // turn. A child queries against ITS goal at dispatch (its prompt
                // is fresh by construction), and a parent-scoped plane answering
                // a child's signal would inject the parent's context into a
                // delegated transcript. Wiring children is its own decision.
                requery: None,
                // The child rides the parent's bus. A sub-agent's steps and model
                // calls are work the session really did — billed to it, visible
                // in its spend — so hiding them from an observer would make the
                // lifecycle stream disagree with the cost. `HookEvent` carries
                // `agent_id`, which is what lets a consumer tell parent work from
                // child work without a second bus.
                bus: self.bus,
                // A child's model calls are real observed outcomes for the same
                // provider — the breaker they feed is session state, like the
                // calibration map above (#2673).
                outcomes: self.outcomes,
                // NOT inherited: the child's provider is the spec's
                // explicit choice (possibly a pinned cross-family adapter), so a
                // mid-turn re-route is not the engine's call to make here — a
                // child that exhausts its ladder surfaces the failure into the
                // parent's tool result instead (#2679).
                fallback: None,
            },
        );
        // The provider-override cell is FRESH, and `assemble` is what makes it
        // so: it mints a new `OnceLock` per engine. Not shared
        // with the parent — the child's provider is the spec's explicit choice
        // (see `fallback` above), so the parent's latched replacement is not
        // the child's to inherit any more than the parent's resolver is.

        // The child's private transcript. It is a local: nothing outside
        // this function can observe it, and it is dropped on return. That
        // is the primitive's whole point, expressed as a scope.
        let mut messages = Vec::with_capacity(2 + spec.max_steps.unwrap_or(0) * 2);
        if let Some(system) = &spec.system_prompt {
            messages.push(CompletionMessage::system(system.clone()));
        }
        messages.push(CompletionMessage::user(spec.instruction.clone()));
        let seeded = messages.len();

        let child_events = child_sender(events.clone(), spec.agent_id.clone(), tally.clone());
        // `carve` already carries its task deadline: the caller derived it
        // from the ceiling and set it before this turn's engine was even
        // built (#4488), so a too-short ceiling never reaches this far.
        // The carve is handed to the turn through a guard that settles it on
        // DROP, not on return (#1850). `settle_child` used to be a statement
        // after the await, so any exit that was not a return skipped it: a
        // panic inside the child's turn unwound straight past, and dollars the
        // child had genuinely spent reached neither the parent's guard nor —
        // downstream of it — the session pool and the spend ledger.
        //
        // A drop guard is the only shape that covers every exit a future has.
        // The turn borrows the carve through it; whether it returns, unwinds,
        // or is dropped mid-flight by a cancelled parent, the fold-back has
        // already happened by the time anything below can observe the parent's
        // budget — the guard goes out of scope with this block.
        //
        // Settling before the report is unchanged and still deliberate: the
        // child's money is the parent's the moment the child stops, whatever
        // it stopped for.
        let turn = {
            let settle = SettleChildOnDrop {
                budget: &mut *budget,
                carve: &mut carve,
            };
            child
                .run_turn_with_sender(&mut messages, &mut *settle.carve, &child_events)
                .await
        };
        // The parent's own post-settlement numbers, since the child's ticks
        // were dropped at the boundary and a HUD would otherwise sit stale
        // for the whole child run.
        let _ = events.send(budget.tick_event(self.sleeper.now()));

        let absorbed_messages = messages.len().saturating_sub(seeded);
        let steps = tally.steps();
        let build = |text: &str| {
            let (summary, truncated) = truncate_marked(text.trim(), spec.max_report_chars);
            SubAgentReport {
                summary,
                truncated,
                cost_usd: carve.session_spent_usd(),
                steps,
                absorbed_messages,
            }
        };

        match turn {
            TurnOutcome::Completed { text, .. } => SubAgentOutcome::Completed(build(&text)),
            TurnOutcome::Aborted { reason, .. } => SubAgentOutcome::Incomplete {
                // Salvage: the child's last answer text is real, paid-for
                // work. Discarding it with the transcript would make an
                // abort strictly worse than never having spawned.
                report: build(last_assistant_text(&messages).unwrap_or_default()),
                reason,
            },
        }
    }
}

/// Folds a child's carve back into its parent's guard on **every** exit from
/// the child's turn — return, unwind, or the future being dropped.
///
/// `settle_child` used to be a statement after the `await`, which covers
/// exactly one of those three. A panic inside the child's turn unwound past
/// it, and dollars the child had genuinely spent reached neither the parent's
/// guard nor, downstream of it, the session pool and the spend ledger — while
/// the CLI dispatcher's own comment claimed settling happened "on every path"
/// (#1850).
///
/// A guard rather than a `catch_unwind` at the call site because the money is
/// this function's to account for: a caller that forgot to catch would lose it
/// again, and there are three callers.
struct SettleChildOnDrop<'a, 'c> {
    budget: &'a mut BudgetGuard,
    carve: &'c mut BudgetGuard,
}

impl Drop for SettleChildOnDrop<'_, '_> {
    fn drop(&mut self) {
        self.budget.settle_child(self.carve);
    }
}

/// Why a sub-agent spawn is refused. A typed value, not a hand-built
/// `String`, per AGENTS.md's typed-errors rule. Every option here is
/// checked before the child's engine is built, so a refusal costs exactly
/// zero (see [`SubAgentOutcome::Refused`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubAgentRefusal {
    /// [`SubAgentSpec::depth`] exceeds [`MAX_SUB_AGENT_DEPTH`].
    DepthExceeded { depth: u8, max: u8 },
    /// The parent's enforced budget cap has no headroom left to carve a
    /// child from.
    NoBudgetHeadroom,
    /// `ceiling` leaves no working time once [`CEILING_RESERVE`] is
    /// subtracted. [`bounded_by_ceiling`] refuses rather than clamp the
    /// deadline to "now".
    CeilingTooShort {
        ceiling: std::time::Duration,
        reserve: std::time::Duration,
    },
}

impl std::fmt::Display for SubAgentRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SubAgentRefusal::DepthExceeded { depth, max } => {
                write!(f, "nesting depth {depth} exceeds the maximum of {max}")
            }
            SubAgentRefusal::NoBudgetHeadroom => write!(
                f,
                "no budget headroom left in the parent's enforced cap — refused before spending"
            ),
            SubAgentRefusal::CeilingTooShort { ceiling, reserve } => write!(
                f,
                "ceiling {ceiling:?} leaves no working time once its {reserve:?} reserve is \
                 subtracted — refused rather than handing the child a deadline of \"now\""
            ),
        }
    }
}

impl std::error::Error for SubAgentRefusal {}

/// Why this spawn must not start, if it must not. Checked before the first
/// model call so a refusal costs exactly nothing.
///
/// `deadline` is [`bounded_by_ceiling`]'s result. The caller computes it
/// once and hands it in; this function only decides whether to refuse.
fn refusal(
    spec: &SubAgentSpec,
    carve: &BudgetGuard,
    deadline: &Result<Option<std::time::Instant>, SubAgentRefusal>,
) -> Option<SubAgentRefusal> {
    if spec.depth > MAX_SUB_AGENT_DEPTH {
        return Some(SubAgentRefusal::DepthExceeded {
            depth: spec.depth,
            max: MAX_SUB_AGENT_DEPTH,
        });
    }
    if let Err(refusal) = deadline {
        return Some(*refusal);
    }
    if !carve.is_viable_carve() {
        return Some(SubAgentRefusal::NoBudgetHeadroom);
    }
    None
}

/// What a child has actually *committed*: one model call counted, and its
/// cost added, as each `StepUsage` crosses the boundary.
///
/// It lives outside the child turn because that is the only place it survives
/// a cancel (#1954). When a caller drops the turn future the outcome never
/// exists, and this is the sole committed record [`CancelBracket`] can close
/// the bracket with — which is also why the two numbers travel as one type:
/// a bracket that reported a step count without the cost that produced it
/// would be half an answer.
#[derive(Default)]
struct CommittedTally {
    steps: AtomicUsize,
    cost_usd: Mutex<f64>,
}

impl CommittedTally {
    /// Record one committed model call.
    fn observe(&self, cost_usd: f64) {
        self.steps.fetch_add(1, Ordering::Relaxed);
        *self.cost_usd.lock().unwrap_or_else(|p| p.into_inner()) += cost_usd;
    }

    fn steps(&self) -> usize {
        self.steps.load(Ordering::Relaxed)
    }

    fn cost_usd(&self) -> f64 {
        *self.cost_usd.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// What a child must keep in hand after its deadline trips: abort at the step
/// boundary, assemble the report, close the bracket (#4488).
///
/// The number's requirement is only that it be strictly positive and small
/// against the ceiling, so the child always reaches its own deadline before
/// the engine's dispatch ceiling reaches the tool. Thirty seconds is generous
/// for work that is pure local computation with no model call left in it.
///
/// A ceiling at or under this reserve is refused outright, not clamped to
/// a deadline of "now". See [`bounded_by_ceiling`].
const CEILING_RESERVE: std::time::Duration = std::time::Duration::from_secs(30);

/// The wall clock this child may spend, given what it inherited and the
/// dispatch ceiling its whole run sits under.
///
/// # The defect this closes (#4488)
///
/// The delegate's ceiling is `EngineConfig::tool_timeout` (15 minutes), and
/// the per-call bound underneath it is `model_timeout` — which measures
/// **silence**, not elapsed time. So a stream that dribbles a fragment every
/// few seconds re-arms the idle bound forever, consumes the entire ceiling
/// with one call, and is abandoned by `execute_with_repair` with nothing
/// salvaged: the child never got to decide anything, because nothing inside it
/// knew what its outer ceiling was.
///
/// A task deadline is what the engine already bounds a dispatch by
/// (`step::deadline_bounded_generation`, #2021), and it is a wall clock rather
/// than an idle gap — so deriving one from the ceiling makes the child see its
/// own limit first and report the call as timed out. The reserve is what keeps
/// "first" true rather than a coin flip at the same instant.
///
/// The tighter of the two always wins, so a parent already racing a deadline
/// never hands a child more time than the parent itself has.
///
/// # Refusing a too-short ceiling
///
/// On its own, `now + ceiling.saturating_sub(CEILING_RESERVE)` floors at
/// exactly `now` once `ceiling` falls to or below the reserve. A child
/// given that deadline aborts having done no work. Nothing then tells that
/// apart from a model that just declined to answer. `ceiling <=
/// CEILING_RESERVE` is refused instead — the one way this function can
/// fail — so the parent sees a one-line reason before any child spawns.
fn bounded_by_ceiling(
    inherited: Option<std::time::Instant>,
    ceiling: Option<std::time::Duration>,
    now: std::time::Instant,
) -> Result<Option<std::time::Instant>, SubAgentRefusal> {
    let from_ceiling = match ceiling {
        Some(ceiling) if ceiling <= CEILING_RESERVE => {
            return Err(SubAgentRefusal::CeilingTooShort {
                ceiling,
                reserve: CEILING_RESERVE,
            });
        }
        Some(ceiling) => Some(now + ceiling.saturating_sub(CEILING_RESERVE)),
        None => None,
    };
    Ok(match (inherited, from_ceiling) {
        (Some(inherited), Some(from_ceiling)) => Some(inherited.min(from_ceiling)),
        (only, None) | (None, only) => only,
    })
}

/// The child's event sender: drops what must not cross ([`forwards_to_parent`]),
/// stamps whose call each metering record was, and tallies committed model
/// calls — count and cost — on the way past.
///
/// Tallying here rather than from the turn outcome is what makes the numbers
/// truthful on an abort too — `StepUsage` is emitted per committed call, so a
/// child that died on step 5 of 16 reports 5. See [`CommittedTally`] for why
/// it is also the only record that survives a cancel.
///
/// # Why the id is stamped here (#4383, #4624)
///
/// This is the one place that knows *which* child an event belongs to. The
/// `Started`/`Finished` bracket was designed as the whole attribution
/// mechanism and is enough for everything a *reader* does with it, but the
/// engine dispatches independent delegates concurrently: several children's
/// events interleave on the parent's one stream, and no bracket pair encloses
/// any particular call. So a projection that has to attribute one row cannot
/// use the bracket at all.
///
/// Four events carry the id for that reason. The two metering records
/// (#4383), because a `(role, model)` cost census read a five-way fan-out as
/// ninety of the lead's own calls; and the two tool records (#4624), because
/// `tool_calls` — the table that answers "what did this turn actually do" —
/// projects from them, and a delegate's rows were indistinguishable from the
/// lead's. Every other forwarded event keeps the bracket as its only
/// attribution.
///
/// **The innermost sender wins.** A grandchild's event passes this closure
/// once per level on its way up; the first stamp is the grandchild's own, and
/// the levels above leave it alone. A cost question is about who spent it, not
/// about who delegated to whoever spent it.
fn child_sender(parent: EventSender, agent_id: String, tally: Arc<CommittedTally>) -> EventSender {
    EventSender::from_fn(move |mut event| {
        if let AgentEvent::StepUsage { cost_usd, .. } = &event {
            tally.observe(*cost_usd);
        }
        if let AgentEvent::StepUsage { sub_agent_id, .. }
        | AgentEvent::UsageIncomplete { sub_agent_id, .. }
        | AgentEvent::ToolStart { sub_agent_id, .. }
        | AgentEvent::ToolResult { sub_agent_id, .. } = &mut event
            && sub_agent_id.is_none()
        {
            *sub_agent_id = Some(agent_id.clone());
        }
        if forwards_to_parent(&event) {
            parent.send(event)
        } else {
            Ok(())
        }
    })
}

/// Balances the `Started`/`Finished` bracket when a caller drops the
/// sub-agent future mid-flight — a latency ceiling, a hard cancel (#1954).
///
/// The bracket contract ("delivered exactly once, on `Finished`") used to
/// hold only on paths that returned: a dropped future left `Started` open
/// forever, so every ceiling-bearing caller had to forge its own `Finished` —
/// and could only guess `steps: 0`, because the committed-call count lived
/// inside the dropped turn. Owning the close here, in the primitive, is the
/// same argument that moved the goal verifier onto [`Engine::run_sub_agent`]:
/// the next caller with a ceiling inherits the fix instead of repeating the
/// bug.
///
/// Drop order does the sequencing: the in-flight turn future — declared
/// after this guard — drops first, so the engine's own `CancelUsageGuard`
/// has already emitted the `UsageIncomplete { Cancelled }` envelope for the
/// abandoned call and `SettleChildOnDrop` has already folded the money back
/// by the time this closes the bracket. This guard therefore reports only
/// what was **committed** ([`CommittedTally`], as `child_sender` recorded it);
/// the in-flight call's usage rides its own envelope, never a guess here.
struct CancelBracket {
    events: EventSender,
    agent_id: String,
    tally: Arc<CommittedTally>,
    /// True between `Started` and the normal `Finished`; the completion path
    /// disarms before emitting its own bracket, so this never double-closes.
    armed: bool,
}

impl Drop for CancelBracket {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let _ = self.events.send(AgentEvent::SubAgent {
            phase: SubAgentPhase::Finished {
                agent_id: self.agent_id.clone(),
                status: SubAgentStatus::Incomplete,
                summary: String::new(),
                truncated: false,
                cost_usd: self.tally.cost_usd(),
                steps: self.tally.steps(),
                // The transcript died with the future; 0 is the honest floor,
                // not a claim that the child absorbed nothing.
                absorbed_messages: 0,
                reason: Some(
                    "cancelled: the caller dropped this sub-agent mid-flight; \
                     committed steps and cost only — the abandoned call's usage \
                     rides its own incomplete-usage envelope"
                        .to_string(),
                ),
            },
        });
    }
}

/// The lower of a child's step cap and its host's. `None` is no cap, so
/// either side's cap wins over it.
fn tighter_step_cap(child: Option<usize>, host: Option<usize>) -> Option<usize> {
    match (child, host) {
        (Some(child), Some(host)) => Some(child.min(host)),
        (child, host) => child.or(host),
    }
}

/// The last assistant text in a transcript, for salvaging an aborted child's
/// work. Skips empty assistant turns (a step that only called tools).
fn last_assistant_text(messages: &[CompletionMessage]) -> Option<&str> {
    messages
        .iter()
        .rev()
        .filter(|message| message.role == MessageRole::Assistant)
        .map(|message| message.content.trim())
        .find(|content| !content.is_empty())
}

#[cfg(test)]
pub(crate) mod tests;
