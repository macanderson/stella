//! The one list every per-case fact about [`AgentEvent`] expands from.
//!
//! [`AgentEvent::type_tag`], [`KNOWN_TYPE_TAGS`] and [`SIGNAL_CONSUMERS`] are
//! all generated here from a single table. Keeping them in one place is
//! not tidiness — it is what makes two whole classes of bug unrepresentable
//! rather than merely tested for:
//!
//! - A tag missing from [`KNOWN_TYPE_TAGS`] would silently demote every event
//!   carrying it to [`AgentEvent::Unknown`] — data loss with no error.
//! - A case with no declared consumer would be a signal nobody reads, the
//!   shape that cost four `solved_then_timeout` runs before #2661 (#2701).
//!
//! Both are now `E0004`: the generated `match` is exhaustive, so adding a
//! case without adding a row here fails `cargo build -p stella-protocol`.
//!
//! # Why this is its own module (#2730)
//!
//! It used to live in `event.rs`, and the consumer postures could not be added
//! there: that file sat 35 lines under the 1500-line ratchet with no baseline
//! entry, and the postures are worth roughly a hundred. The ledger therefore
//! shipped as a hand-maintained table in [`consumers`] enforced by a *test*
//! ([`super::consumers::audit_ledger`]), which was strictly weaker. Splitting
//! the table out is what let the enforcement move from `cargo test` to
//! `cargo build`.
//!
//! [`consumers`]: super::consumers
//!
//! # Adding a case
//!
//! Add a row below. The compiler will not let you skip it, and it will not let
//! you skip the posture either — but a posture is a **claim**, so read
//! [`ConsumerPosture`] before choosing one. There is no value meaning "not my
//! problem": [`ConsumerPosture::Unclassified`] is a debt under a down-only
//! ratchet ([`super::consumers::MAX_UNCLASSIFIED`]), and it will refuse to grow.
//!
//! Then propagate the case to every downstream matcher — the table alone is
//! not enough:
//!
//! **Compile-enforced** — also exhaustive, so they will not build until you add
//! an arm; but each break surfaces one crate at a time (CI stops at the first
//! failing crate), which is exactly how #415's case reached `main` before
//! breaking two crates on separate days — the then-existing `stella-pipeline`
//! (#421; that crate was deleted from the workspace in #3865, and its
//! `replay::event_signature` matcher went with it) then `stella-tui` (#422):
//!   - `stella-tui` `model::Model::apply`
//!   - `stella-tui` `textline::event_line`
//!   - `stella-tui` `deck::trace_of`
//!   - `stella-cli` `diag_bridge::DomainBridge::observe` — a record, a tally,
//!     or nothing. Listed since #3616, which found it by being
//!     stopped by the compiler rather than by reading this list.
//!
//! **Silent** — wildcard / `matches!` arms the compiler CANNOT catch, so a new
//! case falls through to a default and is wrong only at runtime. These are
//! the real trap; audit them by hand:
//!   - `stella-tui` `deck::event_intensity` and `deck::status_from_event`: give
//!     the case an intensity / agent status if it should register on the
//!     fleet deck; `transcript_build::note_kind` gives it a `NoteKind` tier.
//!
//! The same duty applies to the other exhaustively-matched cross-crate enums
//! this pattern warns about (`ToolOutput`, `BudgetOutcome`).
//!
//! Note that none of this is about *wire* safety any more — an older reader
//! survives your new case via [`AgentEvent::Unknown`]. It is about this
//! workspace's own renderers staying complete.

use super::AgentEvent;
use super::consumers::{ConsumerPosture, SignalConsumers, Surface};

/// Expands the case table into the tag mapping, the known-tag list, and the
/// signal-consumer ledger.
///
/// Each row is `Variant => "wire_tag", <posture>, <surfaces>;`. The `expr`
/// fragments are evaluated in const context, so a posture that is not
/// const-constructible is a compile error rather than a lazily-initialized
/// surprise.
macro_rules! agent_event_tags {
    ($($variant:ident => $tag:literal, $posture:expr, $surfaces:expr;)*) => {
        impl AgentEvent {
            /// The stable discriminant tag for this event — identical to the
            /// string `serde` writes as the `"type"` field on the stream-json
            /// wire. Allocation-free, so logs, metrics, and tests can name an
            /// event without serializing it.
            ///
            /// For [`AgentEvent::Unknown`] this returns the *preserved
            /// original* tag, not a placeholder — an unrecognized event still
            /// reports truthfully what it was on the wire.
            ///
            /// Which means the return value is no longer drawn from a closed
            /// set: an `Unknown` tag is arbitrary, unbounded, externally
            /// authored text. Grouping, indexing, or labelling a metric by
            /// this string is safe only against [`KNOWN_TYPE_TAGS`] — bucket
            /// anything outside it as one `unknown` cohort rather than letting
            /// a foreign stream drive cardinality.
            #[must_use]
            pub fn type_tag(&self) -> &str {
                match self {
                    $(AgentEvent::$variant { .. } => $tag,)*
                    AgentEvent::Unknown { event_type, .. } => event_type.as_str(),
                }
            }
        }

        /// Every `"type"` tag this build decodes into a typed case.
        ///
        /// The deserializer's forward-compat fallback keys off exactly this
        /// list: a tag present here must parse into its case or fail loudly;
        /// a tag absent from it becomes [`AgentEvent::Unknown`]. Consumers can
        /// also use it to detect that a stream came from a newer stella.
        pub const KNOWN_TYPE_TAGS: &[&str] = &[$($tag,)*];

        /// The signal-consumer ledger: what reads each event.
        ///
        /// Generated from the same table as [`KNOWN_TYPE_TAGS`], so it is total
        /// over the cases by construction. Re-exported as
        /// [`super::consumers::SIGNAL_CONSUMERS`], which is where its types and
        /// the remaining semantic checks live.
        pub const SIGNAL_CONSUMERS: &[SignalConsumers] = &[
            $(SignalConsumers {
                type_tag: $tag,
                posture: $posture,
                surfaces: $surfaces,
            },)*
        ];
    };
}

// The #4501 census, which drove [`ConsumerPosture::Unclassified`] to zero by
// reading each remaining row's consumers instead of leaving them unaudited.
// Three consumers recur below and are described once here instead of in
// thirty rows:
//
// - The **Observatory** selects `event_type` by name in four places, and a
//   row claiming `Surface::Observatory` appears in at least one:
//   `journal.rs::entries` (the transcript), `sessions.rs`'s
//   `TENDENCY_EVENT_TYPES` (the behavioural fold), `db.rs::recall_timings`,
//   and `sent_context.rs::journal_payloads`.
// - **`stella-serve`**'s `observe/tally.rs::TallyFold::observe` folds ten
//   cases into the `TurnTally` on each settle record — the counts a host
//   reads to tell a wedged turn from a waiting one. That is the arm
//   `Surface::Serve` names.
// - **`stella-cli/src/diag_bridge.rs`** writes a diagnostic record for nearly
//   every case. Recording is not deciding, so it earns no posture on its
//   own; a row whose only readers are the bridge and exhaustive interactive mode
//   renderers is `RecordedOnly`.
agent_event_tags! {
    // The run owner's stage boundaries. `Surfaced` on both axes: the
    // Observatory's journal query names the tag, and serve's tally counts
    // `StageScope::Run` boundaries as its progress axis. Nothing branches on
    // it — the stage has already changed by the time this announces it.
    Stage => "stage",
        ConsumerPosture::Surfaced,
        &[Surface::Observatory, Surface::Serve];
    // Exemplar — `Surfaced`. Assistant prose has no behavioral consumer by
    // design: the engine does not branch on what the model said in English.
    Text => "text",
        ConsumerPosture::Surfaced,
        &[Surface::Observatory];
    // The streaming preview. `Behavioral`: both durable writers refuse it —
    // `spawn_renderer` skips the store write and `stella-store`'s
    // `SessionJournal::write` skips the journal line — because the step's
    // `Text` event carries the same bytes in full. Delete either branch and
    // every answer doubles on disk, and the delta-coalescing runs tear into
    // per-token flushes.
    TextDelta => "text_delta",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/agent/persistence.rs::spawn_renderer",
        },
        &[];
    // `Behavioral`: `ReasoningRun::admit` folds consecutive fragments into one
    // block before the store write, so a page of thought costs one row instead
    // of tens of thousands (#3969). The Observatory selects the tag and
    // re-joins whatever fragments did land (`journal.rs::coalesce_reasoning`).
    Reasoning => "reasoning",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/agent/persistence/reasoning_run.rs::ReasoningRun::admit",
        },
        &[Surface::Observatory];
    // The other half of the `tool_result` row below: `project_event` opens the
    // `tool_calls` row that the result settles, so severing this leaves every
    // call unrecorded and every result orphaned. Also folded into the turn
    // facts a wrapper plugin judges (`stella-cli/src/turn_facts.rs`).
    //
    // Since #5039 it carries a `task_id`, and `stella-store`'s
    // `task_ledger::task_events` selects on it: this is one of the six cases
    // a task's evidence ledger is a selection over (SPEC 7.1). That reader
    // does not change the posture — the projection above already earned it —
    // but it is why the field exists, so it is named here rather than left
    // for someone to rediscover.
    ToolStart => "tool_start",
        ConsumerPosture::Behavioral {
            site: "stella-store/src/tool_calls.rs::project_event",
        },
        &[Surface::Observatory, Surface::Serve];
    // Exemplar — `Behavioral`. Projected into the store's `tool_calls` table
    // in the same transaction that records the event.
    //
    // Worth stating what is *not* the consumer here, because the intuitive
    // answer is wrong and the mistake is instructive: loop detection does not
    // read this signal. It reads the transcript
    // (`stella-core/src/driver/loop_evidence.rs::recent_call_records` over
    // `CompletionMessage`s), which is a different plane that happens to carry
    // the same facts. Citing it here would have described a dependency that
    // does not exist — and severing the event would not have been caught.
    //
    // `Surface::Serve` joined the row in the #4501 census: the tally reads
    // `output.is_error()` off this event for its `tools_failed` count, which
    // makes it a selecting arm the same way `tool_start` is.
    //
    // It carries a `task_id` since #5039 and is selected by it, exactly as
    // `tool_start` is — see that row.
    ToolResult => "tool_result",
        ConsumerPosture::Behavioral {
            site: "stella-store/src/tool_calls.rs::project_event",
        },
        &[Surface::Observatory, Surface::Serve];
    // `Behavioral`: the CGP trace recorder resolves the discarded call as
    // `Rejected`, so its tool pairing stays truthful — the I/O ran and the
    // model never saw it. Both Observatory lists select the tag, and serve's
    // tally counts it rather than re-deriving discarded work.
    SpeculationDiscarded => "speculation_discarded",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/arena.rs::observe",
        },
        &[Surface::Observatory, Surface::Serve];
    // `Behavioral`: the reflection digest's friction fold records each attempt
    // and its reason, which is what `Priority::Friction` selects on when a
    // lesson is mined into memory. The retry itself is the engine's decision;
    // `site` names the consumer that keeps it.
    Retry => "retry",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/memory/reflection/digest.rs::TurnFriction::observe",
        },
        &[Surface::Observatory, Surface::Serve];
    // `Surfaced`: the message was already injected at the step boundary by the
    // time this echoes it, so a host learns *when* it landed and nothing
    // decides on it. The Observatory's tendencies fold names the tag.
    Steered => "steered",
        ConsumerPosture::Surfaced,
        &[Surface::Observatory];
    // The park pair (#1471, #1857). `Surfaced`: serve's tally counts spans,
    // wakes, polls and licensed seconds, which is what keeps its `stages`
    // progress axis correct — a host reading a stalled turn can tell a
    // wait it asked for from a hang. Both tags sit in the Observatory's journal
    // query. The park loop itself runs on `stella-core::driver::waiting`, so
    // these events report it and never drive it.
    TurnParked => "turn_parked",
        ConsumerPosture::Surfaced,
        &[Surface::Observatory, Surface::Serve];
    TurnWoken => "turn_woken",
        ConsumerPosture::Surfaced,
        &[Surface::Observatory, Surface::Serve];
    // `Behavioral`: the friction fold records the pattern, its repeat count and
    // whether the loop aborted the turn, which is what a mined lesson cites.
    // The engine's own abort is decided in `stella-core`'s loop detection, so
    // `site` names the reflection consumer.
    LoopDetected => "loop_detected",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/memory/reflection/digest.rs::TurnFriction::observe",
        },
        &[Surface::Observatory, Surface::Serve];
    // `Surfaced`: the budget guard has already refused the call by the time
    // this reports the refusal (`stella-core/src/driver.rs`). The Observatory's
    // tendencies fold names the tag.
    BudgetDenied => "budget_denied",
        ConsumerPosture::Surfaced,
        &[Surface::Observatory];
    // `Behavioral`, same fold as `retry`: a doomed sequence reports its whole
    // run at once, and the friction entry carries the last reason — which is
    // the sentence a mined lesson quotes when a turn died on retries.
    RetriesExhausted => "retries_exhausted",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/memory/reflection/digest.rs::TurnFriction::observe",
        },
        &[Surface::Observatory, Surface::Serve];
    // `Surfaced`: the authorization bus emits a content-free record after the
    // decision is made (`stella-core/src/bus.rs`), so the deny has already
    // happened. The Observatory's tendencies fold names the tag.
    PolicyDecision => "policy_decision",
        ConsumerPosture::Surfaced,
        &[Surface::Observatory];
    // `Behavioral`: `journal_preimages` indexes each rewrite by content digest,
    // which is how a reconstructed transcript resolves a compacted block back
    // to its bytes and how the digest check over it can pass. Selected by the
    // Observatory's tendencies fold and by its sent-context view.
    Compaction => "compaction",
        ConsumerPosture::Behavioral {
            site: "stella-store/src/reconstruct.rs::journal_preimages",
        },
        &[Surface::Observatory];
    // `Behavioral`: reflection settlement strips the sub-turn's own ticks and
    // re-emits one from the session guard, so the remaining budget on the wire
    // is the session's. Drop that consumer and a nested report's ceiling
    // reaches the caller as if it were the session's.
    //
    // `Surface::Interactive`: the status bar reads two HUD fields that only
    // this tag sets. One is the deadline cell. The other is the count of
    // refused figures beside the spend (`views/status_bar.rs::spend_cell`).
    // Drop the tick and the bar calls a short total whole.
    BudgetTick => "budget_tick",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/agent/budget.rs::settle_reflection_budget",
        },
        &[Surface::Interactive];
    // The metering record. `Behavioral`: `persist_event_detailed` writes the
    // per-call usage row every cost, cache and token figure is later read
    // from, and carries `complete` up into the execution's accounting bit.
    // Serve's tally counts it as the turn's model calls.
    //
    // Since #5039 a second fold reads it: `stella-store`'s
    // `task_ledger::session_task_costs` sums the rows carrying one `task_id`
    // into SPEC 7.1's per-task cost line. That fold is the *only* answer to
    // "what did task 3 cost" — a turn can span several tasks, so no other
    // field on this event can be grouped by to get it.
    StepUsage => "step_usage",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/agent/persistence.rs::persist_event_detailed",
        },
        &[Surface::Serve];
    // An attempt that died and produced no usage frame, which is a different
    // fact from a `step_usage` with `complete: false` (#4147). `Behavioral`:
    // the same persistence hop carries it into `usage_complete`, and
    // `settle_reflection_budget` counts it as accounting having happened. The
    // Observatory's tendencies fold names the tag.
    //
    // Its `task_id` (#5039) is what keeps a per-task cost truthful: the fold in
    // `stella-store`'s `task_ledger` counts these rows separately, so a task
    // whose spend cannot be fully accounted for reports a lower bound and
    // says which it is, rather than a confident total that is quietly short.
    UsageIncomplete => "usage_incomplete",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/agent/persistence.rs::persist_event_detailed",
        },
        &[Surface::Observatory];
    // Audited out of the `#2703` backlog by `#3977`, and demoted from `Behavioral`
    // by `#3911`. The consumer it named was the reflection digest's
    // `per_goal_round`, which split a goal arc's single journal at each verdict
    // and labelled every segment from this event's own `round`. That fold
    // existed because the built-in goal loop drove its rounds inside
    // `stella-core` and left the door one undivided stream. `stella goal` binds
    // a wrapper plugin, so every round is its own `run_turn` with its own
    // journal, and the driver numbers each ledger as it folds it
    // (`TurnFriction::in_round`) — from what it has already driven, never from
    // this event.
    //
    // `stella-serve`'s `drive_goal` still emits one per round of a served goal
    // run. Nothing branches on it: interactive mode renders every case by
    // construction (see `Surface`'s doc), the offline HTML export in
    // `stella-cli/src/export/transcript.rs` reads the recorded stream rather
    // than selecting cases, and no `Surface` chooses this tag — the
    // Observatory's journal query (`journal.rs`) and its
    // `TENDENCY_EVENT_TYPES` (`sessions.rs`) both name explicit `event_type`
    // lists that omit `goal_verdict`. `stella-cli/src/diag_bridge.rs` emits a
    // diagnostic record, which is recording, not deciding. So the posture is
    // the one `Proof` and `Verdict` beside it carry.
    GoalVerdict => "goal_verdict",
        ConsumerPosture::RecordedOnly { issue: "#3790" },
        &[];
    // Audited out of the #2703 backlog by #3916. `Surfaced` rather than
    // `Behavioral`: the swap has already happened in
    // `stella-core/src/driver/model_fallback.rs::attempt_provider_fallback`
    // by the time this is sent — the event announces the decision, it does
    // not carry it, so deleting every consumer would change what a human
    // sees and nothing the engine does. The Observatory is a genuinely
    // selecting surface: `sessions.rs`'s journal query names
    // `provider_fallback` in its explicit `event_type` list, counts it, and
    // renders it as a warn chip. `stella-cli/src/diag_bridge.rs` also
    // branches to a diagnostic record, which is recording, not deciding.
    ProviderFallback => "provider_fallback",
        ConsumerPosture::Surfaced,
        &[Surface::Observatory];
    // `Behavioral`: `TurnFacts::observe` folds these into the `changed_files`
    // a wrapper plugin's verdict rule reads (#3552). Before that tap existed
    // the field was always empty, and a wrapper gating on "did this turn touch
    // anything" graded every run as untouched. The Observatory's journal query
    // names the tag. The event's contract is unchanged by the posture:
    // observability, never evidence (#2873).
    //
    // Its `task_id` (#5039) is selected by `stella-store`'s
    // `task_ledger::task_events` and inherits that same contract: the tag
    // says which task was running when the change was measured, which is no
    // more an attribution of authorship than the row it rides on.
    //
    // `Surface::Interactive`: the Files tab reads it too, and not by the
    // exhaustive `Model::apply` match alone — `model/file_state.rs`'s
    // `touch_file` keeps the per-path diff history the tab renders, and
    // nothing else feeds that history.
    FileChange => "file_change",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/turn_facts.rs::TurnFacts::observe",
        },
        &[Surface::Observatory, Surface::Interactive];
    // `Behavioral`: the deck's forwarder holds the run's `Stage(Execute)`
    // boundary until the first event that is not a recall, so a turn's recall
    // renders ahead of the stage it opens. The Observatory's recall-timings
    // view reads latency, frame count and token cost off the same event.
    ContextRecall => "context_recall",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/command_deck/forwarder.rs::spawn_forwarder",
        },
        &[Surface::Observatory];
    // `RecordedOnly`: a memory write announces itself and nothing reads the
    // announcement — the diagnostic bridge records one, interactive mode's textline
    // renders a line by exhaustive match, and no Observatory query names the
    // tag. Wiring a real consumer (a memory-pressure view, or a reflection
    // input) is what #4501 leaves open here.
    //
    // #5039 gave it a `task_id` — it is SPEC 7.1's "graph writes", the third
    // of the three things a task's evidence ledger lists — and
    // `stella-store`'s `task_ledger::task_events` selects it by that tag. The
    // posture is NOT raised for it. That query is a reader, not
    // a branch: deleting it changes what a person can look up and nothing the
    // engine does, which is precisely the line `ConsumerPosture::Behavioral`
    // draws. `Surfaced` is unavailable for a different reason — `Surface` is
    // a closed set of two, and the task ledger is neither of them. So the gap
    // #4501 names is still open, and saying otherwise would put the first
    // false statement in this ledger.
    ContextWrite => "context_write",
        ConsumerPosture::RecordedOnly { issue: "#4501" },
        &[];
    // One memory, by name, where `context_write` gives a count.
    // `Behavioral`: the deck resolves
    // a highlighted memory row back to this event's `memory_id` and `text` to
    // send `WorkspaceInput::RejectMemory`, which tombstones the memory so the
    // reflection loop stops re-learning it. Delete the consumer and `x` sends
    // nothing — a rejection a reader makes stops reaching the learner, which
    // is what #5032 was filed about.
    MemoryLogged => "memory_logged",
        ConsumerPosture::Behavioral {
            site: "stella-tui/src/deck_ui/memory.rs::selected_memory",
        },
        &[];
    // A memory gained instruction authority. `RecordedOnly`: the transcript
    // renders one line and the diagnostic bridge records one, and nothing
    // branches on it — no Observatory query names the tag and no engine
    // decision reads it. #5230 is where wiring a consumer, or declaring that
    // recording is the intended end state, is being decided.
    MemoryPromoted => "memory_promoted",
        ConsumerPosture::RecordedOnly { issue: "#5230" },
        &[];
    // A workspace skill entered the turn's context. `RecordedOnly`: the deck
    // folds it to `TranscriptEntry::Skill` and draws SPEC 6.3's `✦ skill`
    // head, which is the only place a user learns which skill fired and what
    // it cost — and interactive mode is precisely what `Surface` omits, so
    // claiming `Surfaced` here would be the euphemism this ledger strips out.
    // #5229 is where the Observatory query that would earn it is decided.
    SkillInjected => "skill_injected",
        ConsumerPosture::RecordedOnly { issue: "#5229" },
        &[];
    // A context receipt. `Behavioral`: `persist_event_detailed` writes the
    // `context_blocks` row that the Observatory's block registry and
    // `stella-store`'s preimage reconstruction both resolve against — and the
    // gap preimage that only ever exists in that row.
    BlockRegistered => "block_registered",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/agent/persistence.rs::persist_event_detailed",
        },
        &[];
    // What one model call was compiled from. `Behavioral`: the same
    // persistence hop writes the manifest row, which is what a step's receipts
    // and its parallel tool calls join against by `(turn_instance, step,
    // call_seq)`.
    StepManifest => "step_manifest",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/agent/persistence.rs::persist_event_detailed",
        },
        &[];
    // The verification pair, post-rail (#3790). Neither row is `Unclassified`
    // debt: the consumers are known and named below; what remains undecided —
    // whether a verification plugin re-emits these cases — is a producer
    // question the plugin wire contract (#3511) settles, not an audit gap.
    //
    // `Proof`'s only production emitter was `stella-pipeline`, and that crate
    // has since left the tree (#3865), so no plugin-less run produces it —
    // confirmed rather than predicted by #3881, which decided all three of the
    // extraction's producerless surfaces together. What consumes
    // it today is the deck's traces tab
    // (`stella-tui/src/deck/classify.rs::proof_trace`), the offline transcript
    // export (`stella-cli/src/export/transcript.rs`), and a debug-level diag
    // record — all readers of the recorded stream, none of them a selecting
    // surface in [`Surface`]'s sense (interactive mode renders every case by
    // construction, so it is not listable).
    Proof => "proof",
        ConsumerPosture::RecordedOnly { issue: "#3790" },
        &[];
    // `Verdict` additionally folds the session model's verification state
    // (`stella-tui/src/model.rs`) into the one-line textline verdict — still
    // rendering, still no branch, still no selecting surface. `RecordedOnly`
    // is about this crate's readers, not about whether anything writes.
    // `stella-cli`'s `wrapper_plugin::run_wrapped` publishes one per wrapped
    // run, on every door that binds a plugin — `run`, `goal` and `fleet`. It
    // converts `stella_runtime::wrapper::DispatchReport` rather than
    // re-deriving a verdict, a different producer than the verification
    // plugin #3790 anticipated. `fleet` sends it on the attempt's open
    // channel; `run` and `goal` append it to the last round's row, whose
    // channel has already closed by the time a verdict exists
    // (`stella-cli/src/turn_row.rs`).
    Verdict => "verdict",
        ConsumerPosture::RecordedOnly { issue: "#3790" },
        &[];
    // The verdict's per-gate breakdown (SPEC 8.1). `Surfaced` since #5261: the
    // Observatory's journal query names the tag and lifts the board's failing
    // and undecided rows, so a gate failure is legible to a reader of a
    // recorded stream rather than only to someone who was sitting at the
    // terminal when it happened.
    //
    // Not `Behavioral`, and the distinction is the one this ledger exists to
    // keep. Nothing branches on the board: the deck folds it into a transcript
    // entry and paints it, and its `l` / `r` keys read the folded entry rather
    // than this event — a key that claims a keystroke is a UI decision, not
    // something the engine does, the same line `ContextWrite`'s row draws.
    //
    // `TENDENCY_EVENT_TYPES` still omits it, which is correct: a tendency is a
    // shape read across many runs, and a verdict is about one.
    GateBoard => "gate_board",
        ConsumerPosture::Surfaced,
        &[Surface::Observatory];
    // `Behavioral`, and the producer is the deck's own plan gate since #4594:
    // `command_deck/task_tap/plan_gate.rs` raises the board as a proposal on
    // the first `task_start` and parks the call on the driver's answer. So the
    // event means *a decision is pending on this plan*, which is what lets the
    // three surfaces that read it that way stay true — the deck's
    // `WaitingInput` status, the fleet dashboard's `Blocked` row, and the
    // rail's `pending approval`.
    //
    // The site below is the older consumer and still branches: the forwarder
    // seeds an empty board from the proposal's steps, which is how a proposal
    // arriving AHEAD of a board (a wrapper plugin's `scope` stage) gets ids
    // that resolve when the first `task_start` lands. `seed_from_plan` no-ops
    // on a board that already has rows, so the host path — where the board IS
    // the proposal — passes through it untouched.
    ScopeReview => "scope_review",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/command_deck/forwarder.rs::spawn_forwarder",
        },
        &[];
    // `RecordedOnly`: the hunk gate's decision is already made when this
    // reports it, and the readers are the diagnostic bridge and interactive mode's
    // exhaustive textline. No Observatory query names the tag. Whether a
    // review surface should select it is what #4501 leaves open here.
    HunkReview => "hunk_review",
        ConsumerPosture::RecordedOnly { issue: "#4501" },
        &[];
    // `Behavioral`, and the one row where interactive mode is the consumer rather than
    // a renderer. `Model::apply` latches `pending_ask_user`, and
    // `stella-tui/src/deck_ui/gates.rs::handle_focused_gates` reads that latch
    // to claim the next digit or `⏎` for the answer card. Sever the arm and
    // the question is unanswerable: the gate's channel
    // (`stella-cli/src/command_deck/mid_turn_ask.rs`, which blocks on the
    // answer rather than on this event) never receives a reply and the turn
    // sits there until the session is killed.
    //
    // `Surface::Interactive`: `handle_focused_gates` is exactly the
    // narrower, tag-specific claim that surface names — it exists only
    // because `pending_ask_user` is set, not because `Model::apply` happens
    // to reach every case.
    AskUser => "ask_user",
        ConsumerPosture::Behavioral {
            site: "stella-tui/src/model.rs::Model::apply (latches pending_ask_user)",
        },
        &[Surface::Interactive];
    // The media pair (#4454). `RecordedOnly` because #4448 removed
    // `stella-media` and left these with zero producers in this tree: they are
    // kept as the wire contract an out-of-tree media MCP surface would speak,
    // and removing them is a protocol break for anyone replaying a recording
    // that carries the tag. Interactive mode's textline still renders both by
    // exhaustive match. #4454 settled keep over retire, and
    // `AgentEvent::MediaProgress`'s doc comment carries the argument: this
    // stream has no version number to retire them at, so a dropped tag reads
    // to a replaying consumer as version skew that never happened.
    MediaProgress => "media_progress",
        ConsumerPosture::RecordedOnly { issue: "#4454" },
        &[];
    MediaComplete => "media_complete",
        ConsumerPosture::RecordedOnly { issue: "#4454" },
        &[];
    // The delivery artifacts. `Behavioral`: the calibration fold attaches every
    // commit and PR a session records after a pass to that pass, and settles
    // the unproven ones when the PR carries a terminal CI status — an
    // unproven pass whose PR failed CI is counted as a false positive. That
    // number is what the verifier's calibration report is.
    Commit => "commit",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/calibration.rs::calibration",
        },
        &[];
    Pr => "pr",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/calibration.rs::calibration",
        },
        &[];
    // `RecordedOnly`: the board's authority is `stella-core`'s `TaskBoard`,
    // which `command_deck/task_tap.rs` snapshots into this event after each
    // `task_*` call, and the durable `tasks` rows are written from that same
    // board rather than from the stream. What reads the event is the deck —
    // a transcript entry and the active-task elapsed/cost anchor
    // (`stella-tui/src/deck.rs`) — which is rendering, by exhaustive match. A
    // cross-session consumer (replay rebuilding a board from the journal) is
    // what #4501 leaves open here.
    TaskUpdate => "task_update",
        ConsumerPosture::RecordedOnly { issue: "#4501" },
        &[];
    // `Surfaced`, not `RecordedOnly` — this row named a still-open gap;
    // the readers below close it. The delegation itself is driven by
    // `stella-core::subagent`'s dispatcher and this reports its phases. The
    // deck's own per-case match (`deck.rs`'s derived-counters block, not the
    // exhaustive `Model::apply`) stamps a start/finish bracket from them into
    // `delegate_clocks`, and the SUB-AGENTS overlay
    // (`views/subagents/rows.rs::delegates_of`, also a per-case filter rather
    // than the exhaustive transcript match) reads both that clock and the
    // `TranscriptEntry::SubAgent` bracket to list every `delegate` child.
    // Rendering is the whole of it — nothing branches on the phase, only what
    // a human sees does — which is `Surfaced`, not `Behavioral`, by this
    // module's own test. The controllable sub-session lanes are a separate
    // mechanism and do not ride this case.
    SubAgent => "sub_agent",
        ConsumerPosture::Surfaced,
        &[Surface::Interactive];
    // The delivery decision (#2942). `Surfaced` rather than `RecordedOnly`
    // because the observatory's journal query was widened to select it in the
    // same change — a reader asking "did this candidate's work land?" gets the
    // answer in the transcript instead of joining `verdict` timestamps against
    // a `file_change` burst by hand.
    //
    // NOT `Behavioral`. Nothing branches on it, and claiming
    // otherwise would put a false statement in the ledger: the pipeline's own
    // decision is the typed `pipeline::delivery::Delivery` value this event is
    // a projection of, so severing the event changes what a reader sees and
    // nothing about what the engine does.
    //
    // The posture is about consumption and stays true; the *producer* is gone.
    // `Pipeline::deliver_winner` left with `stella-pipeline` (#3865), so no run
    // in this workspace emits this case. #3881 decided to keep it rather
    // than retire it — recorded journals carry the tag, and a best-of-N wrapper
    // plugin reporting a delivery over the socket is what a re-homed producer
    // would look like. The case's own doc carries the argument.
    CandidateDelivery => "candidate_delivery",
        ConsumerPosture::Surfaced,
        &[Surface::Observatory];
    // `Behavioral`, twice over in the session journal. `unsettled_prompts`
    // treats a non-retryable error as a settle, so resume does not return an
    // already-failed prompt to the front of the queue; `is_transition` fsyncs
    // the record, because a power cut must not take back the fact that the
    // turn failed. A retryable error settles nothing, which is what the
    // `retryable: false` pattern is doing there.
    Error => "error",
        ConsumerPosture::Behavioral {
            site: "stella-store/src/journal.rs::unsettled_prompts",
        },
        &[];
    // The engine's per-turn ending (#3379). `Behavioral`: the diagnostic
    // bridge drains its in-flight tool-call retention map on it, because that
    // is a *turn* obligation — a call still awaiting a result when a turn ends
    // will never get one — and doing it only on the run's `RunComplete` carried
    // one turn's stale entries into the next.
    //
    // The session journal is a second behavioral consumer: it classifies this
    // as a transition, which is what makes it flush durably instead of
    // buffering — the signal decides persistence timing, not just content.
    //
    // Not claiming the run owners as a third behavioral site:
    // `RunEnding` observes this event to author `RunComplete`, but it branches on
    // nothing — severing the signal would change what it reports, not what it
    // does.
    TurnComplete => "turn_complete",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/diag_bridge.rs::DomainBridge::observe",
        },
        &[Surface::Observatory];
    // The run's terminator — the only event that means "nothing more is
    // coming" (#3379). Behavioral rather than merely surfaced: it is what
    // ends a recording, settles the deck's terminal state, and closes the
    // stream-json evidence file.
    RunComplete => "run_complete",
        ConsumerPosture::Behavioral {
            site: "stella-cli/src/arena.rs::observe (run terminator, latches SessionOutcome::Completed)",
        },
        &[Surface::Observatory];
    // What a turn's steering budgets refused. `RecordedOnly`: the deck folds
    // it to `TranscriptEntry::SteeringDropped` and draws the refusal beside
    // the turn that paid for it, which is the only place a user learns a
    // matching skill lost its seat. It earns `Surfaced` once an Observatory
    // query names it, which is the same door `SkillInjected` waits at.
    SteeringDropped => "steering_dropped",
        ConsumerPosture::RecordedOnly { issue: "#5229" },
        &[];
    // What the trust gate held back (#2302's harness half, #3616). `Surfaced`
    // and not `Behavioral`: nothing in the engine branches on it — the
    // steering was already withheld by the time this says so — and rendering
    // is exactly the realized value. The observatory journal names it in its
    // own whitelist, so the claim below is checkable rather than decorative,
    // and interactive mode renders it the way it renders every case.
    SteeringWithheld => "steering_withheld",
        ConsumerPosture::Surfaced,
        &[Surface::Observatory];
    // A hook's line for the person. `RecordedOnly`, on `SteeringDropped`'s
    // terms: the deck folds it to `TranscriptEntry::HookMessage` and the
    // plain door prints it on stderr, both through the exhaustive matchers
    // `Surface` leaves out. Nothing branches on it, and no selecting surface
    // names it yet.
    HookMessage => "hook_message",
        ConsumerPosture::RecordedOnly { issue: "#6830" },
        &[];
}
