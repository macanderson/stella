//! The model-call attempt ladder and its wait-recovery (#2677, #2742): drive
//! `retry_with_backoff_observed` for one step, and when a failure whose cure
//! is waiting — sustained rate limiting, or a 529 overload brownout — outlives
//! the inline ladder, park the turn — chunked engine-side sleeps bounded by
//! the task deadline's real headroom — instead of aborting
//! a run that still has budget to spend (#2667 measured exactly that loss:
//! 7 attempts burned in 15s with 880s of budget left). A child module of
//! `driver` (the `settlement.rs` pattern) so the engine internals stay
//! reachable without growing `driver.rs` past the size gate.
//!
//! The decision arithmetic — when a park is affordable, how long it waits —
//! is pure and lives in [`crate::retry`] (`plan_park`); this module owns
//! the effects: the per-attempt usage envelopes, the
//! `TurnParked`/`TurnWoken` span and per-chunk keep-alive narration, the
//! soft-stop check that ends a multi-minute wait early, and the
//! exhausted-ladder breaker feedback. The terminal event pair itself is
//! emitted by `Engine::settle_model_call_failure`, which may first recover
//! the turn instead — forced compaction for a context overflow (#2680), a
//! provider fallback for an exhausted ladder or a spent compaction ladder
//! (#2679, #2770) — or settle it as no failure at all, when the park ended
//! because a person pressed Esc (#2743). The park honors AGENTS.md #6's spirit the
//! same way `driver/waiting.rs` does: the wait sits between model attempts,
//! never mid-tool, and the budget's deadline bounds it from the outside.

use stella_protocol::{AgentEvent, ProviderError};

use super::{
    CompletionResultAlias, Engine, ModelCallFailure, RetryAttemptFn, SpeculationFuture, lifecycle,
};
use crate::budget::BudgetGuard;
use crate::bus;
use crate::event_sender::EventSender;
use crate::retry::{ParkDirective, ParkSupervisor, RetryOutcome, retry_with_backoff_observed};
use crate::step::CancelUsageGuard;

/// Absolute ceiling on the parked waiting one model call may accumulate,
/// deadline or no deadline — six hours, matching the reset-aware extension
/// the comparator lineage allows its unattended rate-limit retries. Without
/// this, a deadline-less interactive session against a hard-down provider
/// would park forever; with it, the session narrates its waits for six hours
/// and then surfaces the provider's own error.
pub const MAX_PARKED_WAIT_MS: u64 = 6 * 60 * 60 * 1000;

/// Wall clock a park must leave unspent under a task deadline: waking with
/// less than this left means the retried call itself would be aborted at the
/// next safe boundary, so the wait would spend the budget and buy nothing.
const PARK_DEADLINE_RESERVE_MS: u64 = 30_000;

/// The engine's [`ParkSupervisor`]: allowance from the budget guard's task
/// deadline (capped by [`MAX_PARKED_WAIT_MS`]), the `TurnParked`/`TurnWoken`
/// span plus per-chunk keep-alive narration on the event stream, and the
/// soft-stop latch as the early exit — a park must not make Esc wait out a
/// provider brownout.
///
/// The narration is class-neutral and defers to the parked
/// error's own rendered `reason`: since #2742 a park opens for a 429 *or* a
/// 529, and a fixed "rate limited" prefix would have mislabelled half of
/// them.
struct RateLimitPark<'e, 'a> {
    engine: &'e Engine<'a>,
    budget: &'e BudgetGuard,
    events: &'e EventSender,
    /// Set when [`Self::park_tick`] ended a park because the soft-stop latch
    /// was set. Read once the ladder returns, to tell a turn a person stopped
    /// from one the provider failed (#2743).
    ///
    /// The supervisor is the only thing that knows *why* it aborted, and it
    /// is engine-side, so recording the answer here is what keeps
    /// [`ParkDirective`] a bare instruction and `crate::retry` free of the
    /// steering latch it must not learn about.
    soft_stopped: bool,
}

impl ParkSupervisor for RateLimitPark<'_, '_> {
    fn wait_allowance_ms(&mut self, waited_ms: u64) -> u64 {
        let cap = MAX_PARKED_WAIT_MS.saturating_sub(waited_ms);
        match self.budget.deadline_remaining(self.engine.sleeper.now()) {
            Some(remaining) => {
                let remaining_ms = u64::try_from(remaining.as_millis()).unwrap_or(u64::MAX);
                cap.min(remaining_ms.saturating_sub(PARK_DEADLINE_RESERVE_MS))
            }
            None => cap,
        }
    }

    fn park_opened(&mut self, planned_ms: u64, chunk_ms: u64, reason: &str) {
        let deadline_secs = planned_ms.div_ceil(1000);
        let _ = self.events.send(AgentEvent::TurnParked {
            description: format!("provider backing off {deadline_secs}s ({reason})"),
            poll_interval_secs: chunk_ms / 1000,
            deadline_secs,
        });
        self.engine
            .emit_lifecycle(bus::names::AGENT_TURN_PARKED, || {
                lifecycle::turn_parked_payload(chunk_ms / 1000, deadline_secs)
            });
    }

    fn park_tick(&mut self, waited_ms: u64, planned_ms: u64) -> ParkDirective {
        if self
            .engine
            .steering
            .is_some_and(|steering| steering.soft_stop_requested())
        {
            self.soft_stopped = true;
            return ParkDirective::Abort;
        }
        // The per-chunk keep-alive (#2677): a multi-minute wait announces
        // its liveness at chunk cadence so no observer of the stream reads
        // the parked turn as a dead one. Suppressed on the first tick — the
        // `TurnParked` span-open just above it already said everything this
        // would.
        if waited_ms > 0 {
            let _ = self.events.send(AgentEvent::Text {
                text: format!(
                    "\n⏳ Still backing off — waited {}s of {}s before the next attempt.\n",
                    waited_ms / 1000,
                    planned_ms.div_ceil(1000),
                ),
            });
        }
        ParkDirective::Continue
    }

    // The waited duration already reached the wire through the keep-alive
    // ticks; the span close carries only the chunk count, mirroring
    // `driver/waiting.rs`'s poll accounting.
    fn park_closed(&mut self, _waited_ms: u64, chunks: u64, aborted: bool) {
        let reason = if aborted {
            "soft_stop"
        } else {
            "retry_window_elapsed"
        };
        let _ = self.events.send(AgentEvent::TurnWoken {
            reason: reason.to_string(),
            polls_used: chunks,
        });
        self.engine
            .emit_lifecycle(bus::names::AGENT_TURN_WOKEN, || {
                lifecycle::turn_woken_payload(reason, chunks)
            });
    }
}

impl<'a> Engine<'a> {
    /// Drive one step's attempt ladder to a committed completion or a clean
    /// failure. Owns everything between "the attempt closure exists" and
    /// "a result committed": the cancellation usage guard, the per-attempt
    /// incompleteness envelopes, the parked rate-limit recovery above, and —
    /// on exhaustion — the breaker feedback plus the withheld
    /// [`ModelCallFailure`] that `Engine::settle_model_call_failure` either
    /// recovers (overflow compaction, provider fallback — #2680, #2679) or
    /// surfaces as the terminal `RetriesExhausted` + `Error` pair. Returns
    /// the instant the ladder started (the committed call's duration axis)
    /// alongside the outcome.
    pub(super) async fn drive_attempt_ladder<'f>(
        &self,
        attempt: RetryAttemptFn<'f>,
        attempt_in_flight: std::sync::Arc<std::sync::atomic::AtomicBool>,
        budget: &BudgetGuard,
        events: &EventSender,
    ) -> Result<
        (
            std::time::Instant,
            RetryOutcome<(CompletionResultAlias, SpeculationFuture<'f>)>,
        ),
        ModelCallFailure,
    > {
        let call_started = self.sleeper.now();
        // Armed for exactly the interval where a paid attempt may be in
        // flight: a caller-side hard cancel that drops this future mid-await
        // still leaves one content-free `Cancelled` envelope behind.
        // Disarmed on BOTH normal exits — a success reports through its
        // `StepUsage`, and a terminal failure's attempts already reported
        // through the per-attempt observer below. The shared latch narrows
        // "in flight" to the dispatch itself: a drop landing in a backoff
        // sleep (or a parked wait) emits nothing, because the failed attempt
        // before the sleep already reported its own envelope.
        let mut cancel_guard = CancelUsageGuard {
            events: events.clone(),
            role: self.call_role,
            provider: self.active_provider().id().to_string(),
            model: self
                .active_provider()
                .model()
                .unwrap_or(stella_protocol::UNKNOWN_MODEL)
                .to_string(),
            started: call_started,
            sleeper: self.sleeper,
            armed: true,
            attempt_in_flight,
        };
        let incomplete_events = events.clone();
        // Every failed attempt's reason, accumulated through the observer:
        // retry.rs returns retry history only for calls that COMMIT, so on
        // exhaustion this is the sole record of the doomed attempts
        // (receipts spec §6.3 — RetriesExhausted). A std Mutex, never held
        // across an await and contention-free — the observer runs serially
        // within this call.
        let attempt_reasons: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        // The newest failed attempt's own latency. The caller may re-run the
        // step after a refusal, and this is its forecast for that re-run
        // (`driver::step_pace`). A Mutex for the same reason as above.
        let last_attempt = std::sync::Mutex::new(std::time::Duration::ZERO);
        let mut park = RateLimitPark {
            engine: self,
            budget,
            events,
            soft_stopped: false,
        };
        // Bound rather than matched in place, so the future holding
        // `&mut park` is dropped before the soft-stop answer is read below.
        let ladder = retry_with_backoff_observed(
            &self.config.retry_policy,
            self.sleeper,
            attempt,
            // Per-attempt duration (retry.rs times each dispatch
            // individually): the failed call's own latency, never
            // cumulative across earlier attempts or backoff sleeps.
            |attempt, error, attempt_duration| {
                *last_attempt.lock().unwrap_or_else(|p| p.into_inner()) = attempt_duration;
                attempt_reasons
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .push(error.to_string());
                let _ = incomplete_events.send(AgentEvent::UsageIncomplete {
                    role: self.call_role,
                    provider: self.active_provider().id().to_string(),
                    // The ACTIVE provider's model, re-read per attempt: a
                    // fallback swap (`driver::model_fallback`) can land
                    // between attempts, and the row must name what this
                    // attempt actually called (#2831).
                    model: self
                        .active_provider()
                        .model()
                        .unwrap_or(stella_protocol::UNKNOWN_MODEL)
                        .to_string(),
                    reason: stella_protocol::UsageIncompleteReason::ProviderError,
                    duration_ms: attempt_duration.as_millis() as u64,
                    retries: Some(attempt.saturating_sub(1)),
                    // Whatever the adapter salvaged from the dying stream.
                    // This observer is the only place it can be read: retry.rs
                    // returns history only for calls that COMMIT, so a doomed
                    // attempt's accounting reaches the wire here or nowhere.
                    partial: error.partial_usage().copied(),
                    sub_agent_id: None,
                    task_id: None,
                });
            },
            &mut park,
        )
        .await;
        let soft_stopped = park.soft_stopped;
        match ladder {
            Ok(outcome) => {
                cancel_guard.disarm();
                // Call-outcome feedback (#2673): a committed step closes the
                // routing circuit breaker's window for this provider.
                if let Some(outcomes) = self.outcomes {
                    outcomes.record_success(self.active_provider().id());
                }
                Ok((call_started, outcome))
            }
            Err(error) => {
                cancel_guard.disarm();
                let reasons =
                    std::mem::take(&mut *attempt_reasons.lock().unwrap_or_else(|p| p.into_inner()));
                // The park ended because a person pressed Esc, so `error` is
                // the parked rate limit or overload the wait was going to
                // outlast — a fact about the provider, not the reason the
                // turn is ending (#2743). Reported as a failure it
                // misclassified a user decision in telemetry, and gave a
                // mid-park Esc a different ending from a step-boundary one.
                // Checked before the breaker below for the same reason: this
                // ladder did not exhaust, so it is no evidence of ill health.
                if soft_stopped {
                    return Err(ModelCallFailure::SoftStopped);
                }
                let refused_after = *last_attempt.lock().unwrap_or_else(|p| p.into_inner());
                // A context overflow is withheld from the terminal events and
                // the breaker: the caller may still recover it, and an
                // oversized request is the engine's accounting miss, not
                // provider ill-health (`driver::overflow_recovery`, #2680).
                if matches!(error, ProviderError::ContextOverflow { .. }) {
                    return Err(ModelCallFailure::ContextOverflow {
                        message: error.to_string(),
                        attempt_reasons: reasons,
                        refused_after,
                    });
                }
                // Withheld for the same reason the overflow above is: an
                // output ceiling the account cannot fund is the engine's ask
                // being too large, not provider ill-health, and the caller
                // may still repair it by asking for less
                // (`driver::output_budget_recovery`).
                if let ProviderError::OutputBudgetExceeded {
                    affordable_output_tokens,
                    ..
                } = &error
                {
                    return Err(ModelCallFailure::OutputBudgetExceeded {
                        message: error.to_string(),
                        attempt_reasons: reasons,
                        refused_after,
                        affordable_output_tokens: *affordable_output_tokens,
                    });
                }
                // Whether the FINAL attempt's error is of a retryable class,
                // forwarded onto the eventual terminal events. `false` means
                // every attempt (typically just one — see
                // `retry_with_backoff_observed`, which bails on the first
                // non-retryable error) was doomed from the start, not
                // exhausted by an actual retry loop (#926).
                let retryable = error.is_retryable();
                // Call-outcome feedback (#2673): an exhausted ladder is the
                // signal the router's circuit breaker trips on. Fed HERE,
                // before settlement, so a fallback resolution that follows
                // (`driver::model_fallback`, #2679) already routes around
                // this failure.
                if let Some(outcomes) = self.outcomes {
                    outcomes.record_failure(self.active_provider().id());
                }
                // The terminal event pair (`RetriesExhausted`, `Error`) is
                // withheld, exactly as the overflow arm above withholds its
                // own: the caller may still continue the turn on a fallback
                // provider, and an observer must not tear down a session
                // that is about to recover. `Engine::settle_model_call_failure`
                // emits the pair when no fallback fires.
                Err(ModelCallFailure::Exhausted {
                    message: error.to_string(),
                    attempt_reasons: reasons,
                    retryable,
                })
            }
        }
    }
}
