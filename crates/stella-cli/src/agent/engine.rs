//! Engine tuning and pipeline provider wiring.
//!
//! `EngineConfig` construction per agent kind, and the role->provider
//! resolution for pipeline runs. Every wiring failure here is soft: an
//! unroutable role rides the worker provider, so configuration can never
//! turn a runnable pipeline into an error.

use stella_core::hooks::{HookPayload, HookSessionSource};

use super::*;

/// EngineConfig for the session's agent: defaults + the workspace root as
/// hook `cwd`, with the agent's `agent_engine_config` tuning applied —
/// temperature and max_tokens override the engine defaults only when set (the
/// "Include" contract), effort/reasoning/params land verbatim (they default to
/// `None` anyway).
///
/// `catalog_ref` is the `(provider_id, model_id)` the catalog-based clamps
/// below (context-window compaction budget, reasoning capability) are
/// computed against — the model the calls actually land on, which is
/// `cfg.provider.id`/`cfg.model_id`.
///
/// It stays a parameter rather than being read off `cfg` because the two can
/// legitimately differ, and #276 is the record of what it costs when they are
/// conflated: a call routed to a smaller-context or non-reasoning model still
/// got the session model's clamps, which is the wire-shape/400 class #273
/// exists to warn about. The role that used to diverge here was the worker's;
/// the ones that will diverge again are plugin-declared seats, which
/// resolve their own model through [`crate::agent::seats`].
fn tuned_engine_config(cfg: &Config, catalog_ref: (&str, &str)) -> EngineConfig {
    let (provider_id, model_id) = catalog_ref;
    let (session_context, checkpoint_sink) = cfg.durability.engine_binding();
    let mut engine = EngineConfig {
        cwd: cfg.workspace_root.display().to_string(),
        // Every role gets the same turn budget: the deadline it guards is the
        // process's, not one agent's, so a worker that declines a continuation
        // while a verifier spends the remaining time past it would defeat the
        // point. `None` unless `--turn-timeout` was given.
        turn_budget: cfg.turn_timeout,
        // Phase 2 (#713): the adaptive-context lifecycle switch, off by
        // default. Read here rather than at each receipt site so every engine
        // this session builds — default, worker, verifier — agrees on it.
        lifecycle_enabled: crate::memory::session_lifecycle_enabled(&cfg.workspace_root),
        // Durability for every role of the SESSION'S OWN turn — the deck's
        // lead turn and its pipeline, worker and verifier alike. This is the
        // single place an engine is tuned in this crate, so attaching it here
        // is what stops a role being left out.
        //
        // It covers the roles that run one at a time, and deliberately not the
        // lanes that run *beside* the lead turn. `SessionDurability` is one
        // cell keyed on one session record, so a lane that inherits this sink
        // is a second writer of one resume point, not a second resume point:
        // its steps overwrite the lead's transcript and its terminal path
        // `discard`s the lead's point while the lead still needs it. Two doors
        // reach that hazard and each is closed at its own end — a dispatched
        // sub-agent by `stella_core::subagent` (which strips the sink it is
        // handed), and a deck sub-session by `subsession_engine_config_for`
        // (which the engine crate cannot see, because a sub-session assembles
        // an engine for itself rather than being reached through
        // `run_sub_agent`).
        //
        // A fleet worker is the third door and is closed the same way: it never
        // binds this handle either, and `crate::fleet_cmd::durability` mints it
        // one of its own keyed on the attempt's claim holder, re-keyed onto the
        // config through `subsession_engine_config_for` below (#3232).
        //
        // `None` while the session has not bound its durable location — a
        // command with no turn to checkpoint, or a driver that has not yet
        // resolved its session record. That is not a silent downgrade: it is
        // what stops `persist_checkpoint` from serializing a whole transcript
        // per step only to discard it.
        checkpoint_sink,
        session_context,
        // What this session already learned its providers will fund (#3307).
        // Attached here for the same reason `lifecycle_enabled` is read here —
        // this is the one place an engine is tuned in this crate, so every role
        // the session builds shares one view of the account paying for all of
        // them, and none is left re-learning a refused ceiling by paying its
        // own 402.
        //
        // Deliberately NOT stripped for sub-agents, candidates or sub-sessions,
        // which is the opposite of `checkpoint_sink` above. That handle is one
        // session record and a second writer corrupts it; this one is one
        // account balance, and a second reader is exactly the point.
        session_output_ceilings: Some(cfg.output_ceilings.clone()),
        ..EngineConfig::default()
    };
    // Compaction must fire BEFORE the provider's context window overflows:
    // the engine default (150k) exceeds some catalog windows (deepseek-chat
    // is 128k), where provider-side overflow would land before compaction
    // ever triggered. The window only ever LOWERS the budget — 3/4 leaves
    // headroom for the estimator's error band plus the next step's output.
    // A settings override lands FIRST so the clamp applies to it too: an
    // operator can shape context handling per arm (#1285), never schedule a
    // provider-side overflow.
    if let Some(settings) = &cfg.engine_settings
        && let Some(budget) = settings.compaction_budget_tokens
    {
        engine.compaction_budget_tokens = budget;
    }
    // What the model itself can write, once the catalog has answered — kept
    // so the per-model override below can be clamped to it rather than
    // trusted to be sane. `None` means the catalog has no ceiling for this
    // row, which is the case the seed and provider discovery exist to make
    // rare (#1290).
    let mut model_ceiling: Option<u32> = None;
    if let Ok(entry) = stella_model::catalog::Catalog::current().resolve_for(provider_id, model_id)
    {
        let window = entry.context_window as u64;
        if window > 0 {
            engine.compaction_budget_tokens = engine
                .compaction_budget_tokens
                .min(window.saturating_mul(3) / 4);
        }
        // The model's own completion ceiling replaces the global default,
        // in BOTH directions. `EngineConfig::default()` carries one 16384 for
        // every model on every provider and its own comment called per-model
        // caps the eventual refinement; this is that refinement, and the data
        // has been on the model card the whole time.
        //
        // Raising matters where the work is long: a comparator on the same
        // model, same API and same effort spent 45,001–64,000 output tokens
        // finishing tasks whose Stella runs ended at the cap with no tool
        // call. Lowering matters too — a row whose ceiling is below 16384 was
        // being asked for more than the provider will serve.
        //
        // Settings still win: this lands before the `engine_settings` block,
        // so an explicit `params.max_tokens` overrides it.
        if let Some(ceiling) = entry.max_output_tokens.filter(|c| *c > 0) {
            engine.max_output_tokens = Some(ceiling);
            model_ceiling = Some(ceiling);
        }
    }
    if let Some(settings) = &cfg.engine_settings {
        // The operator's deliberate per-model cap (`[models.output_caps]`),
        // between the model's own ceiling above and the per-agent tuning
        // below. That ordering is the whole design: the DEFAULT is always the
        // model's maximum, and spending less than it is something someone has
        // to ask for by name. Nothing here can make the default lower.
        //
        // Clamped to the model's ceiling rather than obeyed blindly. Asking
        // for more than the model can write is not a bigger answer, it is a
        // provider-side rejection on every step — and the operator who typed
        // an extra digit meant "as much as possible", which is what the
        // catalog number already is. Clamping grants that; forwarding it
        // breaks the run. When the ceiling is unknown the entry is honored
        // as written: there is nothing to clamp against, and refusing it
        // would leave the engine's global default in place, which is lower
        // than anything the operator would have been typing here.
        if let Some(cap) = settings.model_output_cap(provider_id, model_id) {
            engine.max_output_tokens = Some(match model_ceiling {
                Some(ceiling) => cap.min(ceiling),
                None => cap,
            });
        }
        let tuning = crate::engine_config::tuning_for(settings);
        if tuning.temperature.is_some() {
            engine.temperature = tuning.temperature;
        }
        if tuning.max_output_tokens.is_some() {
            engine.max_output_tokens = tuning.max_output_tokens;
        }
        engine.effort = tuning.effort;
        engine.reasoning = tuning.reasoning;
        engine.params = tuning.params;
        // The output cap's partner ceiling, and it is set here rather than
        // per-role for the reason the turn budget is: what it bounds belongs to
        // the process, not to one agent. A verifier left on the default while the
        // worker's cap tripled would stop first on exactly the runs the raise
        // was for.
        //
        // `0` disables the backstop (`None`), restoring the unbounded await.
        // That is spelled rather than refused because it is the only way to say
        // "no ceiling" in a field whose absence already means "the default" —
        // and the two are genuinely different requests.
        if let Some(secs) = settings.model_timeout_secs {
            engine.model_timeout = (secs > 0).then(|| std::time::Duration::from_secs(secs));
        }
        // `0` disables the retention pass (the same "0 opts out" convention
        // as `model_timeout_secs` above), restoring pure budget-triggered
        // compaction.
        if let Some(steps) = settings.tool_result_horizon_steps {
            engine.tool_result_horizon_steps = (steps > 0).then_some(steps as usize);
        }
    }
    // `--max-output-tokens`, last and therefore highest (#1290). It outranks
    // both settings surfaces because it is the most specific thing anyone can
    // say — this invocation, right now — and because it is what an operator
    // reaches for when a CONFIGURED value is the thing going wrong. A flag
    // that a settings file could quietly beat would be useless in exactly
    // that moment.
    //
    // Applies to every role for the same reason the turn budget does: what it
    // bounds is the process's spend, not one agent's. Capping the worker while
    // a verifier kept the model's full ceiling would move the cost rather than
    // reduce it.
    //
    // Clamped to the model's own ceiling, like the per-model setting. The flag
    // is the likeliest of the three to carry a fat-fingered digit — it is
    // typed fresh each run, with no file to review it — and over-asking is not
    // a longer answer, it is a rejection on every step that bills the round
    // trip and needs another call to retry.
    if let Some(cap) = cfg.max_output_tokens {
        engine.max_output_tokens = Some(match model_ceiling {
            Some(ceiling) => cap.min(ceiling),
            None => cap,
        });
    }
    // `--max-steps`, opt-in. A turn has no step cap by default (ADR 0031), so
    // this only ever adds one, and only when the invocation asked. Every role,
    // for the reason the turn budget is: a lane left uncapped beside a capped
    // lead would spend past the bound its caller set.
    if let Some(cap) = cfg.max_steps {
        engine.max_steps = Some(cap);
    }
    // Capability clamp: a catalog-confirmed non-reasoning model must not
    // carry effort/reasoning onto the wire — providers reject or silently
    // ignore them, and both outcomes are worse than omitting the fields
    // (the auto modes set effort for every role without knowing the
    // model). Unknown capability passes through: the provider stays the
    // authority.
    if crate::engine_config::model_supports_reasoning(provider_id, model_id) == Some(false) {
        engine.effort = None;
        engine.reasoning = None;
    }
    engine
}

/// EngineConfig for a session's default (interactive/step-loop) agent.
pub(crate) fn engine_config_for(cfg: &Config) -> EngineConfig {
    tuned_engine_config(cfg, (cfg.provider.id, &cfg.model_id))
}

/// [`engine_config_for`] for a deck sub-session (`crate::subsession`) — the
/// session's own tuning, with the checkpoint sink re-keyed to `durability`
/// instead of the lead's `cfg.durability`.
///
/// A sub-session is a real engine session dispatched *because* the lead is
/// mid-turn, so the two run at once. Both are built from the same `Config`, and
/// [`crate::durability::SessionDurability`] is an `Arc` cell keyed on one
/// session record — so inheriting `cfg.durability` (what `engine_config_for`
/// attaches) would make the lane a second writer of the lead's one resume
/// point, not a second resume point: every lane step would overwrite the
/// lead's transcript and the lane's terminal path would `discard` the lead's
/// point while the lead still needs it. `stella_core::subagent` names the same
/// damage for a dispatched child reached through `run_sub_agent`; a
/// sub-session reaches it through a different door — it assembles a full
/// engine session of its own, not a child, so the engine crate never sees a
/// parent to strip the sink from.
///
/// The fix here is to re-key, not strip: `durability` is the lane's OWN
/// handle, bound by the caller (`crate::subsession::run_worker`) to its own
/// journal key (`subsession::lane_journal_key`), so its steps
/// checkpoint into their own ref namespace and can never collide with the
/// lead's, or with a sibling lane's (#3233).
///
/// A fleet attempt takes the same seam for the same reason (#3232). Its
/// handle is minted by `crate::fleet_cmd::durability` under the attempt's
/// claim holder, so N workers of one wave hold N records over one workspace —
/// which `stella_store::work_journal` establishes is sound: separate ref
/// namespaces, separate `GIT_INDEX_FILE`, sharing only the object store. The
/// name still says "sub-session" because that is the door that first needed
/// it; what the function does is re-key a config onto a handle that is not the
/// one on the `Config`, and both callers want exactly that.
pub(crate) fn subsession_engine_config_for(
    cfg: &Config,
    durability: &crate::durability::SessionDurability,
) -> EngineConfig {
    let (session_context, checkpoint_sink) = durability.engine_binding();
    EngineConfig {
        checkpoint_sink,
        session_context,
        ..engine_config_for(cfg)
    }
}

/// [`engine_config_for`], with the prove-it completion gate (#2663) switched
/// by the turn's execution kind: a headless `"run"` turn is graded on its
/// result and must prove a mutation before its declaration stands; a
/// `"chat"` turn is conversational and keeps the ungated shape. Keyed on the
/// same `kind` string `begin_execution` records, so the gate and the
/// telemetry cannot disagree about which mode a turn ran in.
///
/// The only caller is `stella run`'s raw one-shot path (`agent.rs`), so
/// #3381's default flip (every door raw by default) widened this gate's
/// *population* — a plain `stella run` with no flags now reaches it, not only
/// an explicit `--no-pipeline` — without changing the gate's own logic.
/// `goal`'s and `fleet`'s raw rounds build their `EngineConfig` from
/// [`engine_config_for`] directly (`agent/goal.rs`, `fleet_cmd.rs`) and never
/// call this function at all, on either side of the flip — the `"goal"`/
/// `"fleet"` `kind` strings `begin_execution` records for those doors would
/// fail the `== "run"` match here even if they did, so extending the gate to
/// them is a distinct, undone change, not a consequence of this one.
pub(crate) fn engine_config_for_kind(cfg: &Config, kind: &str) -> EngineConfig {
    let mut engine = engine_config_for(cfg);
    engine.completion_gate = kind == "run";
    engine
}

/// Fire `SessionStart` hooks once and return their stdout — the additional
/// session context `stella_core::hooks` documents. `None` when no hooks are
/// configured or they printed nothing. Called once per session by each
/// driver, never per turn.
///
/// This is the single owner of `SessionStart` firing (#2674). The engine
/// deliberately has no method for it: every driver fires hooks here, while
/// assembling the system prompt — before any `Engine` exists — and the
/// diagnostics below must reach stderr, which the no-I/O engine cannot do.
/// `stella-parity`'s `hooks.lifecycle` row pins that no second owner grows
/// back.
///
/// What the hooks asked to show the person (`systemMessage`) goes to `show`,
/// once, before this returns. It never joins the context.
async fn session_start_hook_context(
    cfg: &Config,
    durability: &crate::durability::SessionDurability,
    source: Option<HookSessionSource>,
    show: ShowHookMessage<'_>,
) -> Option<String> {
    let hooks = cfg.hooks.as_ref()?;
    let mut payload = HookPayload::session_start(cfg.workspace_root.display().to_string())
        .with_session_context(durability.session_context().as_ref());
    if let Some(source) = source {
        payload = payload.with_session_source(source);
    }
    let outcome = stella_core::hooks::run_hooks(&HostHookRunner, Some(hooks), &payload).await;
    // A SessionStart hook that failed stays non-fatal, but must not vanish:
    // without this line a typo'd hook silently contributes no context all
    // session and nothing ever says why (issue #373, item 6).
    for diagnostic in &outcome.diagnostics {
        eprintln!("  ! SessionStart {diagnostic}");
    }
    for message in &outcome.system_messages {
        show(message.as_str());
    }
    (!outcome.output.is_empty()).then_some(outcome.output)
}

/// Where a door shows the person a line a hook sent them: a hook's
/// `systemMessage`. The model never reads it.
///
/// Each door picks its own. `stella run` and interactive mode write to the
/// terminal ([`show_hook_message_on_stderr`], [`show_hook_message_inline`]).
/// The deck puts a notice in its transcript, because a line written to the
/// terminal under a full-screen view is lost.
pub(crate) type ShowHookMessage<'a> = &'a (dyn Fn(&str) + Send + Sync);

/// One line on stderr: `stella: <message>`. For `stella run` and every door
/// with no screen of its own. Never stdout, so a JSON run still prints one
/// document there.
pub(crate) fn show_hook_message_on_stderr(message: &str) {
    eprintln!("stella: {message}");
}

/// A notice line in interactive mode's transcript, in the style of its own
/// notes.
pub(crate) fn show_hook_message_inline(message: &str) {
    use colored::Colorize;
    println!("  {} {message}", "▸".dimmed());
}

/// The line that ends a cut `SessionStart` context. It counts toward
/// [`stella_core::hooks::HOOK_CONTEXT_BUDGET_CHARS`], so a cut context is
/// never longer than the cap.
const SESSION_HOOK_CONTEXT_TRUNCATED: &str =
    "\n[… SessionStart hook output truncated at the session-context budget …]";

/// Head-clamp hook output to [`stella_core::hooks::HOOK_CONTEXT_BUDGET_CHARS`]
/// with a visible marker — the same posture as every other budgeted prompt
/// section: the truncation is stated in-band, never silent. Output at the cap
/// passes whole. Longer output keeps its head and ends with the marker, and
/// the two together fill the cap exactly.
///
/// Every other system-prompt section has a budget (memories 16k, exploration
/// index 2k, records 2k). This one had none, so a hook that cats a log file
/// inflated every model call for the whole session, inside the cached prefix,
/// where the write premium bills it again on any miss.
///
/// The cap is the one `UserPromptSubmit` context uses: 10,000 chars, the cap
/// Claude Code puts on the text a hook adds for the model. It was 4,000 here,
/// so a hook written for Claude Code lost the rest of its text. The cost is
/// that the cached prefix can now carry up to 10,000 chars of hook text, still
/// bounded and still byte-stable for the session.
pub(crate) fn clamp_hook_context(context: &str) -> String {
    stella_core::hooks::clamp_hook_context(context, SESSION_HOOK_CONTEXT_TRUNCATED)
}

/// Append any `SessionStart` hook context to an assembled system prompt.
/// The result is still byte-stable for the session: hooks fire once, here,
/// and the prompt never changes afterwards.
///
/// Byte-stable for the session is the guarantee; byte-stable *across*
/// sessions is the hook author's side of the bargain. Output that differs
/// per run — a timestamp, a `git status`, a branch SHA — rewrites the whole
/// cached prefix on every new session, which is exactly the
/// `CacheCause::PrefixInstability` the cache panel diagnoses. The clamp
/// bounds the cost of that mistake; it cannot remove it.
///
/// A hook's `systemMessage` goes to stderr. A door with a screen of its own
/// passes where it goes instead ([`with_session_hook_context_shown`]).
pub(crate) async fn with_session_hook_context(system_prompt: String, cfg: &Config) -> String {
    with_session_hook_context_shown(system_prompt, cfg, &show_hook_message_on_stderr).await
}

/// [`with_session_hook_context`], with a hook's `systemMessage` sent to
/// `show`.
pub(crate) async fn with_session_hook_context_shown(
    system_prompt: String,
    cfg: &Config,
    show: ShowHookMessage<'_>,
) -> String {
    with_session_hook_context_for(system_prompt, cfg, &cfg.durability, show).await
}

/// [`with_session_hook_context_shown`] for a session bound to `durability`,
/// not to `cfg`'s own: a fleet worker or a deck lane.
pub(crate) async fn with_session_hook_context_for(
    system_prompt: String,
    cfg: &Config,
    durability: &crate::durability::SessionDurability,
    show: ShowHookMessage<'_>,
) -> String {
    SessionStartContext(session_start_hook_context(cfg, durability, None, show).await)
        .appended_to(system_prompt)
}

/// What `SessionStart` hooks printed for one session. It is captured when the
/// session begins and appended to the system prompt once that prompt exists.
///
/// `stella run` needs the two halves apart. Claude Code, interactive mode and the
/// deck each fire `SessionStart` before the first `UserPromptSubmit`, so a
/// recorder sees the session open before its first prompt. `stella run`
/// cannot assemble its system prompt that early, because the prompt reads the
/// tool registry and the workspace rules, and those are built only after the
/// prompt hook has let the prompt through. So the door fires the hooks first,
/// holds their output here, and appends it later. The bytes are the ones
/// [`with_session_hook_context`] appends: the same header and the same clamp,
/// and [`session_start_hook_context`] is still the only code that fires the
/// event.
#[must_use = "the hooks have run; dropping this loses what they printed for the system prompt"]
pub(crate) struct SessionStartContext(Option<String>);

impl SessionStartContext {
    /// Fire `SessionStart` for a door that knows how its session began.
    /// `stella run` says `startup` or `resume`, so a recorder can tell a
    /// continued session from a new one.
    ///
    /// A hook's `systemMessage` goes to stderr as the hooks finish, ahead of
    /// anything the run prints after.
    pub(crate) async fn fire(cfg: &Config, source: HookSessionSource) -> Self {
        Self(
            session_start_hook_context(
                cfg,
                &cfg.durability,
                Some(source),
                &show_hook_message_on_stderr,
            )
            .await,
        )
    }

    /// Append the captured output to an assembled system prompt under
    /// [`SESSION_HOOK_CONTEXT_HEADER`], clamped by [`clamp_hook_context`]. A
    /// session whose hooks printed nothing keeps its prompt as it was.
    pub(crate) fn appended_to(self, mut system_prompt: String) -> String {
        if let Some(context) = self.0 {
            system_prompt.push_str(SESSION_HOOK_CONTEXT_HEADER);
            system_prompt.push_str(&clamp_hook_context(&context));
        }
        system_prompt
    }
}

/// The hook-context section's opening bytes, named for the reason
/// [`crate::agent::prompt::SESSION_ENVIRONMENT_HEADER`] is: it is the last
/// marker `crate::agent::prompt::provenance` splits a reconstructed prompt on,
/// and a reworded heading here would relabel a span in every inspector.
pub(crate) const SESSION_HOOK_CONTEXT_HEADER: &str =
    "\n\nSession context (from SessionStart hooks):\n";

/// A prompt the `UserPromptSubmit` hooks let through, and what they added
/// for the model to read beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SubmittedPrompt {
    /// What the turn runs with: the prompt as typed, or a hook's `modify`
    /// rewrite.
    pub(crate) text: String,
    /// The context the hooks added, Claude Code's
    /// `hookSpecificOutput.additionalContext`. `stella-core` has already
    /// folded the chain and clamped it
    /// ([`stella_core::hooks::decision::DecisionRun::prompt_context`]).
    /// `None` when no hook added any.
    pub(crate) context: Option<String>,
}

impl SubmittedPrompt {
    /// A prompt no hook judged: one a resumed run does not submit, or one
    /// with no hooks configured.
    pub(crate) fn as_typed(prompt: &str) -> Self {
        Self {
            text: prompt.to_string(),
            context: None,
        }
    }

    /// The user message that carries the hook context, or `None` when the
    /// hooks added none. It goes directly ahead of the prompt's own message.
    ///
    /// The context rides the user turn, not the system prompt, for two
    /// reasons. Claude Code puts it there, beside the prompt it was computed
    /// for. And the system prompt must stay byte-stable for the whole session
    /// (it is the cached prefix), while this text can change with every
    /// prompt. A message of its own keeps the prompt's message exactly what
    /// was typed. That is the message a session title, a recall query, and a
    /// transcript read as the prompt. It also uses the shape the recall block
    /// already uses, a user message just ahead of the prompt, so every
    /// provider adapter already sends it. On the Anthropic API the two
    /// consecutive user messages form one user turn with two text blocks:
    /// the context, then the prompt.
    pub(crate) fn context_message(&self) -> Option<CompletionMessage> {
        self.context.as_deref().map(|context| {
            CompletionMessage::user(format!("{PROMPT_HOOK_CONTEXT_HEADER}{context}"))
        })
    }

    /// The messages this prompt opens its turn with: the hook context when
    /// there is any, then the prompt, with its `@` mentions and attachments
    /// resolved under `root`.
    pub(crate) fn messages_in(&self, root: &std::path::Path) -> Vec<CompletionMessage> {
        let mut messages: Vec<CompletionMessage> = self.context_message().into_iter().collect();
        messages.push(crate::attachments::user_message_in(
            self.text.as_str(),
            root,
        ));
        messages
    }
}

/// The opening bytes of the message that carries a prompt's hook context.
/// It works like [`SESSION_HOOK_CONTEXT_HEADER`], one event later: it names
/// the event the text came from, so the model reads it as context the
/// workspace's hooks supplied, not as words the person typed.
///
/// It is plain English, not a bracketed engine marker
/// (`stella_core::engine_markers::ENGINE_MARKERS`). The text comes from the
/// operator's own hooks, speaking for the person's turn, which is where
/// Claude Code places it. An engine marker would also have to be taught in
/// both static system prompts, which would rewrite every session's cached
/// prefix, including sessions that run no hooks.
pub(crate) const PROMPT_HOOK_CONTEXT_HEADER: &str =
    "Prompt context (from UserPromptSubmit hooks):\n";

/// Whether `message` carries a prompt's hook context
/// ([`SubmittedPrompt::context_message`]). The recall block reads this so it
/// lands ahead of the context and the prompt, and never between them.
pub(crate) fn is_prompt_hook_context(message: &CompletionMessage) -> bool {
    message.role == stella_protocol::MessageRole::User
        && message.tool_results.is_empty()
        && message.content.starts_with(PROMPT_HOOK_CONTEXT_HEADER)
}

/// Fire `UserPromptSubmit` hooks for one prompt the user is about to send.
/// This runs before any turn is built. No `Engine` exists yet, so this is
/// where the event fires, not `driver::user_hooks`.
///
/// `Ok` is what the turn should run with: the caller's prompt as-is or a
/// hook's `modify` rewrite, plus any context the hooks added for the model
/// ([`SubmittedPrompt`]). The caller puts both in the turn, through
/// [`SubmittedPrompt::messages_in`] or [`SubmittedPrompt::context_message`].
/// `Err(reason)` means a hook denied it. The caller must reject the prompt,
/// show `reason` to whoever typed it, and build no turn at all. This is the
/// same fail-closed posture `PreToolUse` takes, one step earlier: a hook that
/// never ran, or exited non-zero, is also a deny, through the shared
/// [`resolve_precedence`] ladder.
///
/// A `require_approval` decision is denied too, the same way `PreToolUse`
/// answers one with no [`ApprovalRoute`] attached: this call site is
/// host-side and has no route to park on yet.
///
/// A hook's `systemMessage` goes to stderr, whatever the hooks decide. On a
/// deny it is shown before the caller shows the reason, so the two sit side
/// by side. A door with a screen of its own passes where it goes instead
/// ([`user_prompt_submit_hook_shown`]).
///
/// [`ApprovalRoute`]: stella_core::hooks::decision::ApprovalRoute
/// [`resolve_precedence`]: stella_core::hooks::decision::resolve_precedence
pub(crate) async fn user_prompt_submit_hook(
    cfg: &Config,
    prompt: &str,
) -> Result<SubmittedPrompt, String> {
    user_prompt_submit_hook_shown(cfg, prompt, &show_hook_message_on_stderr).await
}

/// [`user_prompt_submit_hook`], with a hook's `systemMessage` sent to
/// `show`.
pub(crate) async fn user_prompt_submit_hook_shown(
    cfg: &Config,
    prompt: &str,
    show: ShowHookMessage<'_>,
) -> Result<SubmittedPrompt, String> {
    use stella_core::hooks::decision::{GateVerdict, OperatorPosture, run_decision_hooks};

    let Some(hooks) = cfg.hooks.as_ref() else {
        return Ok(SubmittedPrompt::as_typed(prompt));
    };
    let run = run_decision_hooks(
        &HostHookRunner,
        Some(hooks),
        &stella_core::hooks::HookPayload::user_prompt_submit(
            cfg.workspace_root.display().to_string(),
            prompt,
        )
        .with_session_context(cfg.durability.session_context().as_ref()),
    )
    .await;
    for diagnostic in &run.diagnostics {
        eprintln!("  ! UserPromptSubmit {diagnostic}");
    }
    for message in &run.system_messages {
        show(message.as_str());
    }
    match run.verdict(&OperatorPosture::NoOpinion, false) {
        GateVerdict::Deny { reason } => Err(reason),
        GateVerdict::RequireApproval { reason } => Err(format!(
            "a UserPromptSubmit hook requires approval ({reason}), and no interactive surface \
             is attached here to answer it; grant it via policy or edit the hook"
        )),
        GateVerdict::Allow => Ok(SubmittedPrompt {
            text: run
                .modify_payload
                .as_ref()
                .and_then(|payload| payload.get("prompt"))
                .and_then(serde_json::Value::as_str)
                .map_or_else(|| prompt.to_string(), str::to_string),
            context: run.prompt_context,
        }),
    }
}

// Pipeline port adapters

/// Everything `agent_engine_config` resolves for one pipeline run: the
/// role router inputs (profiles + pins), owned adapters for roles routed
/// to a model other than the worker's, the per-role request overrides,
/// and human-readable notices about wiring decisions (a provider without
/// a credential, an adapter that failed to build). Every failure is soft:
/// the affected role rides the worker, exactly as before this config
/// existed — configuration must never turn a runnable pipeline into an
/// error.
pub(crate) struct EngineWiring {
    pub(crate) profiles: Vec<ProviderProfile>,
    pub(crate) pins: RoleTable,
    /// Adapters for pinned off-worker models, keyed by the exact
    /// [`ModelRef`] the pins route to (adapters bind their model id at
    /// construction, so each distinct ref needs its own instance).
    pub(crate) extra_providers: Vec<(ModelRef, Box<dyn Provider>)>,
    /// The model `Role::Worker` actually resolves to: the configured
    /// `default_model` / `agents.default.model` pin when one is set and its
    /// provider is credentialed (issue #276), else the session default this
    /// wiring was built with. Callers building the
    /// worker's own [`EngineConfig`] (catalog-based context-window and
    /// reasoning-capability clamps) must key off THIS, not `cfg` directly.
    pub(crate) worker_model: ModelRef,
    pub(crate) notices: Vec<String>,
}

/// Turn one role's [`crate::engine_config::ModelSpec`] into a pin.
///
/// Find the credentialed provider. Build its adapter, unless the pin names
/// the model the primary resolver entry already serves.
///
/// `base_ref` is that model. It is always the session-default `ModelRef` the
/// pre-built primary provider is bound to, never an already-overridden one.
/// So the check asks "does this need a new adapter?" whichever role is being
/// pinned.
///
/// Every failure here is soft. A missing credential or a build error pushes a
/// notice and leaves `role` unpinned, which degrades to `fallback` in the
/// router. Returns the resolved [`ModelRef`] on success.
///
/// Takes one `role`, not a slice: `Role::Worker` is the only router role
/// this session ever pins.
fn pin_role(
    wiring: &mut EngineWiring,
    role: Role,
    label: &str,
    spec: &crate::engine_config::ModelSpec,
    base_ref: &ModelRef,
    configured: &[crate::config::ConfiguredProvider],
    fallback: &str,
) -> Option<ModelRef> {
    let Some(entry) = configured.iter().find(|c| c.config.id == spec.provider) else {
        wiring.notices.push(format!(
            "engine config: {label} model `{}/{}` skipped — no resolvable credential for \
             provider `{}`; {label} {fallback}",
            spec.provider, spec.model, spec.provider
        ));
        return None;
    };
    // An empty slug is the "provider pin without a model" form — the
    // provider's own default model.
    let slug = if spec.model.is_empty() {
        entry.config.default_model.to_string()
    } else {
        spec.model.clone()
    };
    let pinned = ModelRef::new(entry.config.id, slug.clone());
    if pinned == *base_ref {
        // Same instance the primary resolver entry already serves: no new
        // adapter needed, the pin still records the explicit choice.
        wiring.pins.pin(role, pinned.clone());
        return Some(pinned);
    }
    match build_provider_parts(
        &entry.config,
        &slug,
        entry.api_key.clone(),
        entry.config.base_url.to_string(),
        None,
        entry.aux.clone(),
        // Routed management roles fire in bursts within a turn — their
        // inter-call gaps are seconds, so the 5-minute cache window is the
        // right ask whatever surface the session runs on (#1839).
        stella_model::CacheTtl::default(),
    ) {
        Ok(provider) => {
            wiring.pins.pin(role, pinned.clone());
            // A profile for the routed provider keeps the router's provider
            // list honest (breaker bookkeeping, `providers()` introspection,
            // and — critically — `resolve_cross_family`'s own lookup, which
            // matches `resolve(Worker)`'s result against a profile's
            // `worker_model` field) even though the pin itself short-circuits
            // normal tiered resolution.
            wiring.profiles.push(
                ProviderProfile::new(entry.config.id, pinned.clone(), pinned.clone())
                    .with_family(provider_family(entry.config.id)),
            );
            wiring.extra_providers.push((pinned.clone(), provider));
            Some(pinned)
        }
        Err(e) => {
            wiring.notices.push(format!(
                "engine config: {label} model `{}/{slug}` skipped — {e}; {label} {fallback}",
                entry.config.id
            ));
            None
        }
    }
}

/// Resolve the engine wiring for a run whose session-default model is
/// `worker_ref` (already resolved by `Config` — an explicit `--model` flag
/// beats `default_model`/`agents.default.*` there, see
/// `Config::load_with_settings`; it beats the settings spec here too, via
/// `cfg.model_pinned_by_flag`). `configured` is the caller's own
/// [`crate::config::discover_configured_providers`] snapshot — injected rather
/// than rediscovered here so this function is a plain, testable one over owned
/// data.
///
/// Routing rules:
/// - The session role honors `default_model`/`agents.default.*`
///   ([`crate::engine_config::model_spec_for`]) when configured and its
///   provider is credentialed; unset or unroutable falls back to
///   `worker_ref` (issue #276). An explicit `--model`
///   (`cfg.model_pinned_by_flag`) suppresses that settings override
///   entirely — the flag exists to pin the model for one invocation, so it
///   outranks the config file.
/// - A pin equal to the session-default model needs no extra adapter — the
///   primary resolver entry already serves it.
///
/// It resolved four more roles until #3908 — verifier, triage, research and
/// plan, each from its own `pipeline_<role>_model` key, each pinned into the
/// [`RoleTable`]. Those pins were **read by nothing**: the only live
/// `Router::resolve` call site is `SessionFallback::resolve_fallback`
/// (`Role::Worker` alone), and the goal loop's own cross-family verifier
/// resolved no `Role` at all — it called `Router::resolve_cross_family`,
/// whose router it built with `RoleTable::new()` regardless. So an operator
/// could set `pipeline_verifier_model` and watch it resolve, log, and steer
/// nothing — including at the one place a second model actually ran. The
/// keys are retired (`settings::unknown`) rather than dropped in silence, and
/// a model for a participant other than the session's own is now a
/// plugin-declared seat ([`crate::agent::seats`]); the four now-unroutable
/// `Role` options are gone too.
///
/// The `Role::Worker` pin below survives because it is the one that was ever
/// read. Pins deliberately bypass the circuit breaker (`RoleTable`
/// semantics — an explicit pin wins unconditionally).
pub(crate) fn resolve_engine_wiring(
    cfg: &Config,
    worker_ref: &ModelRef,
    configured: &[crate::config::ConfiguredProvider],
) -> EngineWiring {
    use crate::engine_config::model_spec_for;

    let worker_profile = ProviderProfile::new(
        worker_ref.provider.clone(),
        worker_ref.clone(),
        worker_ref.clone(),
    )
    .with_family(provider_family(&worker_ref.provider));

    let mut wiring = EngineWiring {
        profiles: vec![worker_profile],
        pins: RoleTable::new(),
        extra_providers: Vec::new(),
        worker_model: worker_ref.clone(),
        notices: Vec::new(),
    };
    let Some(engine) = cfg.engine_settings.clone() else {
        // No engine settings at all is the stock posture: the session rides
        // the resolved default.
        return wiring;
    };

    // Credentialed providers only — a model spec naming a provider without
    // a resolvable key is reported and skipped, never a hard error.
    let is_provider = |id: &str| configured.iter().any(|c| c.config.id == id);

    // Issue #276: the session's own settings override, which the capability
    // clamp downstream needs to be computed against.
    //
    // ...unless the invocation carries an explicit `--model`. That flag's
    // documented job IS pinning the model for one run, so settings must lose
    // to it — otherwise the pin is not merely ignored but unobservable: the
    // run reports the model that was asked for while a different one does the
    // work and bills for it.
    let worker_spec = match model_spec_for(&engine, &is_provider) {
        Some(spec) if cfg.model_pinned_by_flag => {
            // An empty slug is the "provider pin without a model" form.
            let configured_label = if spec.model.is_empty() {
                spec.provider.clone()
            } else {
                format!("{}/{}", spec.provider, spec.model)
            };
            wiring.notices.push(format!(
                "engine config: model `{configured_label}` skipped — `--model` pinned \
                 `{worker_ref}` for this invocation"
            ));
            None
        }
        other => other,
    };
    // `Role::Worker` alone. It was pinned alongside `Role::Plan` and
    // `Role::Research` so those would follow an overridden worker rather than
    // reverting to the session default; both of those roles are gone (#3908),
    // and `Role::Worker` is the one `SessionFallback::resolve_fallback`
    // actually resolves.
    let effective_worker_ref = match &worker_spec {
        Some(spec) => pin_role(
            &mut wiring,
            Role::Worker,
            "model",
            spec,
            worker_ref,
            configured,
            &format!("rides the session default (`{worker_ref}`)"),
        )
        .unwrap_or_else(|| worker_ref.clone()),
        None => worker_ref.clone(),
    };
    wiring.worker_model = effective_worker_ref;
    wiring
}

pub(crate) fn build_provider(cfg: &Config) -> Result<Box<dyn Provider>, String> {
    build_provider_parts(
        &cfg.provider,
        &cfg.model_id,
        // `cfg.api_key` is already an `ApiKey` (H3) — clone it rather than
        // reconstructing one from a revealed string.
        cfg.api_key.clone(),
        cfg.effective_base_url().to_string(),
        cfg.base_url_override.as_deref(),
        cfg.aux_credentials.clone(),
        cfg.effective_cache_ttl(),
    )
}

/// The per-dialect provider factory, over already-resolved parts rather than
/// a whole [`Config`]. The worker path ([`build_provider`]) and every seat a
/// wrapper plugin's child turn resolves both go through this one match, so
/// the wire-dialect selection — and the anti-phantom-slug catalog check —
/// live in exactly one place. `effective_base_url` is the
/// base URL requests go to (override-or-default); `base_url_override` is the
/// raw `--base-url`, which only the Vertex/Bedrock arms consume (they build
/// region/project-scoped URLs themselves). `aux` carries whatever the provider
/// needs beyond one key — Bedrock's AWS secret access key, optional session
/// token, and region — already resolved through the credential chain by
/// `config::aux_credentials::provider_aux`; empty for every other provider.
///
/// The catalog is consulted first (provider-scoped, since the same slug
/// legitimately exists on several providers — `gemini-3-pro` on both `gemini`
/// and `vertex`) so an unrecognized model slug is a hard, immediate, named
/// error, never a silent construction of a provider that will simply fail its
/// first live call (L-M1/L-M2). `local` and never-synced custom endpoints are
/// exempt: their models are whatever the user pulled into them, and the
/// anti-phantom-slug rule exists to catch drift in OUR seed data, not to veto
/// the user's own endpoint.
///
/// Each wire dialect gets its own arm: OpenAI (Responses API), Anthropic
/// (Messages), Gemini direct + Vertex (generateContent), Bedrock (Converse,
/// SigV4). Everything else — Z.ai, xAI, DeepSeek, OpenRouter, local — is
/// genuinely the same Chat Completions shape behind different base URLs,
/// served by the shared adapter re-identified per provider so its
/// `Provider::id()` and error messages name the surface actually being called
/// (an xAI 401 must never read "Z.ai rejected the API key").
pub(crate) fn build_provider_parts(
    provider_config: &crate::config::ProviderConfig,
    model_id: &str,
    api_key: ApiKey,
    effective_base_url: String,
    base_url_override: Option<&str>,
    aux: stella_model::AuxCredentials,
    cache_ttl: stella_model::CacheTtl,
) -> Result<Box<dyn Provider>, String> {
    // The full anti-invalid-slug ladder, for EVERY provider (not just seeded
    // ones): the seed floor always passes; a provider whose master-list rows
    // are synced (`stella models refresh`) gets hard validation with
    // suggestions; `local` and never-synced custom endpoints keep their
    // endpoint-is-the-authority posture. See
    // `crate::model_catalog::validate_model_slug` for the full ladder.
    //
    // The seed-floor half of this also runs inside
    // `stella_model::factory::build_provider`, so a caller that reaches the
    // factory without going through here — a second host, or stella-model's
    // own live smoke tests — still cannot construct a phantom-slug provider.
    // Running it here first is what buys the synced-catalog escalation and its
    // suggestions, which need the on-disk catalog this crate owns.
    //
    // PRECONDITION: the catalog is installed by the COMMAND, not lazily here
    // (#895). `model_catalog::STORE` is documented as never opened implicitly
    // by a reader, so that tests and library-style callers cannot reach the
    // user's real `~/.stella/catalog.db` — installing it from this factory
    // would break that, and would let one unit test's on-disk catalog decide
    // another's assertions. So every command that can reach here installs it
    // first: `main` via `model_catalog::bootstrap`, and `stella ingest
    // <paths>`, which dispatches earlier, via its own call. Without that the
    // ladder silently drops to its seed-only rung and a catalog-provable bad
    // slug dies at the provider instead — the exact #895 report.
    crate::model_catalog::validate_model_slug(provider_config, model_id)?;

    // The dialect match itself is `stella_runtime::build_provider`, so the
    // serve sidecar reaches the same factory without linking this binary.
    // What stays here is the *synced-catalog* escalation above: it needs the
    // on-disk catalog this crate owns, and a server has none (#971).
    stella_runtime::build_provider(&provider_config.runtime_parts(
        model_id,
        api_key,
        effective_base_url,
        base_url_override,
        aux,
        cache_ttl,
    ))
    .map_err(|error| error.to_string())
}

/// Cross-family grouping key for verifier selection. Same-vendor providers must
/// count as the SAME family so a routed verifier is genuinely a different model,
/// not the same weights behind a second endpoint: a Gemini verifier assessing
/// Gemini-via-Vertex work carries the same bias, as does an Anthropic Claude
/// verifier over Bedrock Claude. Anything without a known sibling is its own
/// family (its id).
pub(crate) fn provider_family(provider_id: &str) -> String {
    match provider_id {
        "gemini" | "vertex" => "google".to_string(),
        "anthropic" | "bedrock" => "anthropic".to_string(),
        other => other.to_string(),
    }
}

/// The session-scoped role [`Router`] for a bare (non-pipeline) loop — the
/// same wiring the pipeline paths build per run, held for the whole session
/// so its breaker accumulates the observed outcome of every turn's model
/// calls (#2673). The bare loops feed this router every turn and consult it
/// when a retry ladder exhausts ([`SessionFallback`], #2679); their primary
/// provider is still fixed at session start, which is why wiring notices are
/// deliberately not surfaced here — the start-of-turn routing decisions they
/// describe are not operative on this path yet.
pub(crate) fn session_router(cfg: &Config, worker_ref: &ModelRef) -> Router {
    let configured = crate::config::discover_configured_providers();
    let wiring = resolve_engine_wiring(cfg, worker_ref, &configured);
    Router::new(
        wiring.pins,
        wiring.profiles,
        CircuitBreaker::new(Box::new(MonotonicClock)),
    )
}

/// Mid-turn fallback resolution for the bare (non-pipeline) loops (#2679):
/// when the worker's retry ladder exhausts, the engine asks this port for a
/// replacement, and the answer is a fresh [`Router::resolve`] of the worker
/// role — whose breaker the failing calls already fed through the seam set's
/// `outcomes` slot, so resolution routes around the sick provider.
/// The replacement adapter is built from the discovered credentials on
/// first use and owned here (set-once), so the engine can borrow it for the
/// rest of the turn. Every miss is soft: a resolve error, a resolution
/// landing back on the failed provider, an uncredentialed target, or an
/// adapter build failure all yield `None` — the turn then aborts exactly as
/// it did before this seam existed.
pub(crate) struct SessionFallback<'r> {
    router: &'r Router,
    built: std::sync::OnceLock<Box<dyn Provider>>,
}

impl<'r> SessionFallback<'r> {
    pub(crate) fn new(router: &'r Router) -> Self {
        Self {
            router,
            built: std::sync::OnceLock::new(),
        }
    }
}

impl stella_core::ports::FallbackResolver for SessionFallback<'_> {
    fn resolve_fallback(
        &self,
        failed_provider_id: &str,
    ) -> Option<stella_core::ports::ResolvedFallback<'_>> {
        let decision = self.router.resolve(Role::Worker).ok()?;
        if decision.model_ref.provider == failed_provider_id {
            return None;
        }
        let reason = match decision.fallback {
            Some(fallback) => fallback.reason,
            None => format!(
                "worker role re-resolved to `{}` after `{failed_provider_id}` exhausted its \
                 retries",
                decision.model_ref.provider
            ),
        };
        let configured = crate::config::discover_configured_providers();
        let entry = configured
            .iter()
            .find(|c| c.config.id == decision.model_ref.provider)?;
        let provider = build_provider_parts(
            &entry.config,
            &decision.model_ref.model_id,
            entry.api_key.clone(),
            entry.config.base_url.to_string(),
            None,
            entry.aux.clone(),
            // Same reasoning as the routed verifier above: burst-shaped
            // calls within a run want the 5-minute window (#1839).
            stella_model::CacheTtl::default(),
        )
        .ok()?;
        // The engine's own latch consumes at most one resolution per engine,
        // so the set-once slot cannot serve a stale adapter to a second,
        // different resolution.
        let slot = self.built.get_or_init(|| provider);
        Some(stella_core::ports::ResolvedFallback {
            provider: slot.as_ref(),
            reason,
        })
    }
}

/// Where post-turn reflection dispatches, and on what posture.
///
/// [`Self::provider`] is `None` in the one case that is still a route: the
/// triage pin resolved to the model the worker adapter already serves. The
/// call rides that adapter, and the posture below still applies.
pub(crate) struct ReflectionRoute {
    /// The dedicated adapter for the triage-pinned model, when one was built.
    pub(crate) provider: Option<(ModelRef, Box<dyn Provider>)>,
    /// The triage agent's configured thinking posture.
    pub(crate) posture: crate::memory::ReflectionPosture,
}

/// Resolve where post-turn reflection dispatches (#1847): the session's own
/// configured model when it is routable, else `None` — ride the worker.
///
/// It rode a cheap triage tier until that role was retired; the body's
/// comment carries why the choice was made and where it may go next. What is
/// read now is `default_model` / `agents.default.model`.
///
/// Every miss is soft, matching [`pin_role`]: no engine settings, no model
/// spec, an uncredentialed provider, or an adapter that will not build all
/// yield `None`, and the
/// caller keeps dispatching on the worker exactly as every reflection call
/// always has. A triage spec that resolves to the session default model is
/// the one near-miss that is still a route: [`ReflectionRoute::provider`] is
/// `None` because the worker adapter already serves that exact model and a
/// second instance would buy only a second connection pool (the "no duplicate
/// adapter" rule the wiring's `pin_role` applies) — but the pin still chose
/// that model, so its posture still rides out.
///
/// Returns the agent's **posture** alongside the adapter, and returns it even
/// in the same-model case where no adapter is needed. Reflection runs on the
/// model this pin selected, so `agents.default.reasoning` /
/// `agents.default.effort` are the settings that govern the call — before
/// #2174 they chose the model and then could not reach it, so an operator who
/// switched thinking off still paid for a reasoning stream billed against
/// reflection's output cap.
pub(crate) fn reflection_route(
    cfg: &Config,
    configured: &[crate::config::ConfiguredProvider],
) -> Option<ReflectionRoute> {
    let engine = cfg.engine_settings.as_ref()?;
    let is_provider = |id: &str| configured.iter().any(|c| c.config.id == id);
    // The session's own model. It was the TRIAGE pin until #3908: reflection
    // is a short classification, so riding the cheapest configured role made
    // sense while the staged pipeline still had one. That role went with the
    // pipeline (#3865), and a reflection call routed through a key nothing
    // else read was routing through a setting that had stopped resolving.
    //
    // Reflection is a good candidate for a seat of its own — it is exactly the
    // "cheap, high-volume, latency-bound" shape a per-seat assignment exists
    // for — but core naming that seat itself would be core re-acquiring a role
    // vocabulary. It becomes a plugin-declared seat or it stays on the session
    // model; #3936 carries the choice.
    let spec = crate::engine_config::model_spec_for(engine, &is_provider)?;
    let entry = configured.iter().find(|c| c.config.id == spec.provider)?;
    // An empty slug is the "provider pin without a model" form — the
    // provider's own default model, exactly as `pin_role` reads it.
    let slug = if spec.model.is_empty() {
        entry.config.default_model.to_string()
    } else {
        spec.model
    };
    let routed = ModelRef::new(entry.config.id, slug.clone());
    // The agent's own tuning, resolved through the same helper the request
    // path uses so the auto modes apply identically. It rides out even when no
    // adapter is built below, because the posture is a fact about the pin, not
    // about whether the pin needed a second connection pool.
    let tuning = crate::engine_config::tuning_for(engine);
    let posture = crate::memory::ReflectionPosture {
        reasoning: tuning.reasoning,
        effort: tuning.effort,
    };
    if routed == ModelRef::new(cfg.provider.id, cfg.model_id.clone()) {
        // Same instance the primary resolver already serves: no new adapter
        // (the "no duplicate adapter" rule `pin_role` applies), but this is
        // still the model the settings chose, so its posture still governs.
        return Some(ReflectionRoute {
            provider: None,
            posture,
        });
    }
    let provider = build_provider_parts(
        &entry.config,
        &slug,
        entry.api_key.clone(),
        entry.config.base_url.to_string(),
        None,
        entry.aux.clone(),
        // One post-turn call per reflected turn: bursty within a session,
        // so the 5-minute cache window is the right ask (#1839).
        stella_model::CacheTtl::default(),
    )
    .ok()?;
    Some(ReflectionRoute {
        provider: Some((routed, provider)),
        posture,
    })
}
