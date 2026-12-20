//! The agent loop — ties providers, tools, the step-driver, and TUI
//! together.
//!
//! `run_turn` drives `stella_core::Engine::run_turn` (the step-driver: one
//! model call per step, retry+backoff, compaction, loop detection, budget
//! checks — see `crates/stella-core/src/driver.rs`) and renders its
//! `AgentEvent` stream live via a spawned draining task.

use std::io::{BufRead, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use colored::Colorize;
use stella_core::ports::{Principal, ToolExecutor};
use stella_core::router::{CircuitBreaker, ProviderProfile};
use stella_core::{
    BudgetGuard, CalibrationMap, Engine, EngineConfig, RoleTable, Router, TurnOutcome,
};
use stella_mcp::{McpServerConfig, McpToolSet};
use stella_model::credential::ApiKey;
use stella_model::provider::Provider;
use stella_protocol::{
    AgentEvent, CompletionMessage, ModelRef, Role, TaskItem, ToolOutput, UNKNOWN_MODEL,
};
use stella_store::{ContextBlockRow, ManifestBlockRow, StepManifestRow, Store, TelemetryRow};
use stella_tools::ToolRegistry;
use stella_tools::custom::{self, CustomTool};
use stella_tools::hook_runner::HostHookRunner;
use stella_tools::validate;
use tokio::sync::mpsc;

use crate::domains::{Domains, heuristic_domains, infer_domains};
use crate::failure::CliFailure;
use crate::interactive::human_is_present;
use crate::memory::{
    ReflectionReport, SessionMemory, TurnEvidence, TurnFriction, reflect_routed, should_reflect_on,
    turn_warrants_reflection,
};
use crate::plain::{self, accent};
use crate::runtime::{MonotonicClock, TokioSleeper};
use crate::{OutputFormat, config::Config};
use stella_context::EpisodeOutcome;

pub(crate) mod audit_writes;
mod budget;
mod engine;
mod goal;
mod graph;
mod graph_view;
mod init;
pub(crate) mod outcome;
mod output;
pub(crate) mod persistence;
mod presence;
pub(crate) mod prompt;
mod reflect;
pub(crate) mod resume;
pub(crate) mod run_resume;
pub(crate) mod seats;
mod skill_usage;
mod summary;
pub(crate) mod tool_stack;
pub(crate) mod tools;
mod turn;
mod turn_close;
// The count of audit writes that were lost, and the warnings that name them.
// A turn that could not write its own record says so through these. The turn
// close-out sets the count. The run summary prints it. The self-driving loop
// adds it up over a run.
pub(crate) use audit_writes::{
    DroppedWrite, dropped_write_report, note_child_dropped_audit_writes, take_dropped_audit_writes,
    warn_dropped_audit_writes, warn_store_write_failed,
};
pub(crate) use budget::{build_budget_guard, remaining_budget, settle_reflection_budget};
pub(crate) use graph_view::{graph_query_snapshot, graph_snapshot, graph_snapshot_focus};

pub(crate) use engine::*;
pub(crate) use goal::*;
pub(crate) use graph::spawn_session_graph;
#[cfg(test)]
use graph::{GraphSummary, format_graph_stats, index_workspace_graph_blocking};
pub use init::run_init;
pub(crate) use init::{
    InitIo, InitLine, deck_narrator, deck_notice_narrator, deck_readiness_reporter, init_workspace,
};
pub(crate) use outcome::settled_cost_since;
#[cfg(test)]
pub(crate) use output::latch_for_withheld_test;
use output::*;
pub(crate) use output::{
    DISABLE_REFLECTION_ENV, claim_withheld_announcement, reflection_explicitly_disabled,
    should_reflect_on_turn,
};
pub(crate) use persistence::{
    PersistOutcome, ReasoningRun, begin_execution, close_event_stream, flush_reasoning_tail,
    persist_event, persist_owed, record_execution_end, seed_calibration, spawn_renderer,
};
pub(crate) use presence::SessionPresence;
pub(crate) use prompt::*;
use reflect::reflect_on_interactive_turn;
pub(crate) use reflect::surface_reflection;
pub(crate) use skill_usage::stamp_and_record_skill_usage;
pub(crate) use tools::*;
pub(crate) use turn::run_turn;
// Only `agent::tests` calls this; it reaches it through this module's
// `use super::*`. Re-exported under `cfg(test)` so the bin build does not
// carry an import nothing in it uses — AGENTS.md prefers `#[cfg(test)]` over
// an `#[allow(unused_imports)]` asserting the lint is wrong, because here it
// is not.
#[cfg(test)]
pub(crate) use turn::mirror_task_board;

/// Whether this process may touch durable workspace state, as the
/// [`stella_runtime::Persistence`] switch the runtime crate takes explicitly.
///
/// This is the one place the ambient answer is read. Every runtime call site
/// below goes through it, so the process global has exactly one reader rather
/// than the seven it had before the extraction — and `stella-serve`, which has
/// no such global, simply passes its own per-session decision instead.
pub(crate) fn session_persistence() -> stella_runtime::Persistence {
    if crate::settings::filesystem_settings_disabled() {
        stella_runtime::Persistence::Disabled
    } else {
        stella_runtime::Persistence::Enabled
    }
}

/// Run a one-shot prompt. [`PipelineChoice`](crate::wrapper_plugin::PipelineChoice) selects which
/// wrapper runs over the turn (`Raw` by default, #3381). `test_command`, when given, arms a
/// bound wrapper plugin's own oracle.
///
/// `require_verdict` makes a bound wrapper's non-`Met` outcome a non-zero exit
/// (#3554); it is refused before this point on a `Raw` choice, where nothing
/// declares a verdict for it to read.
///
/// `--keep-witness`/`--require-verified` used to reach this function too, back when a
/// `Classic` arm selected the built-in staged pipeline. That pipeline is gone
/// (#3865) and its variant with it (#3867), and `wrapper_plugin::reject_verification_flags_without_pipeline` now refuses both
/// flags unconditionally before a caller ever resolves a prompt, so nothing downstream of that
/// refusal has a use for them any more.
#[expect(
    clippy::too_many_arguments,
    reason = "the one-shot door mirrors `run_raw_one_shot` parameter-for-parameter, and both \
              follow `run_turn`, whose own expect names the plan: bundling the turn-entry \
              arguments is worth doing across all entry points at once, not here alone"
)]
pub async fn run_one_shot(
    cfg: &Config,
    prompt: &str,
    budget_limit: Option<f64>,
    format: OutputFormat,
    pipeline: crate::wrapper_plugin::PipelineChoice<'_>,
    test_command: Option<&str>,
    require_verdict: bool,
    // `stella skill run`: the invoked skill and its turn scope,
    // `None` for a plain `stella run` — see `run_raw_one_shot`.
    invoked_skill: Option<crate::extensions::InvokedSkill>,
) -> Result<(), CliFailure> {
    // A benchmark's durable sink is part of the accounting boundary. Prove the exact mounted file
    // is writable before provider construction or any code path that can make a paid call.
    preflight_durable_stream(format)?;
    // #3381 made Raw the default, so this now admits the common no-flag `stella run` case too.
    crate::enterprise_telemetry::authorize_one_shot(!pipeline.is_raw())?;
    run_raw_one_shot(
        cfg,
        prompt,
        budget_limit,
        format,
        pipeline,
        test_command,
        require_verdict,
        invoked_skill,
        None,
    )
    .await
}

/// The REPL's productized command names — reserved: a custom definition can
/// never run under one of these, argument-carrying forms included (the
/// exact-match handlers in the loop only claim the bare forms). Must cover
/// every `/`-command the loop below handles.
const REPL_RESERVED: &[&str] = &[
    "/exit", "/quit", "/info", "/models", "/config", "/help", "/clear", "/agents", "/init",
    "/rename", "/color", "/goal",
];

/// The usage line for an argument-requiring local command invoked bare (or
/// with only whitespace). These are reserved names, so `expand` never claims
/// them — without a local answer the bare form would fall through to a paid
/// model turn. `/goal`'s handler owns its own bare form the same way.
fn bare_local_command_usage(input: &str) -> Option<&'static str> {
    let (head, rest) = match input.split_once(char::is_whitespace) {
        Some((head, rest)) => (head, rest),
        None => (input, ""),
    };
    if !rest.trim().is_empty() {
        return None;
    }
    match head {
        "/rename" => Some("usage: /rename <name>"),
        "/color" => Some("usage: /color <name>"),
        _ => None,
    }
}

/// Run an interactive REPL session. `budget_limit` is per-session: the
/// `BudgetGuard`'s session-scoped total accumulates across every turn in
/// the conversation, while `BudgetGuard::begin_turn` resets only the
/// turn-scoped counter at the start of each one.
pub async fn run_interactive(cfg: &Config, budget_limit: Option<f64>) -> Result<(), String> {
    crate::enterprise_telemetry::authorize_execution_surface(
        crate::enterprise_telemetry::ExecutionSurface::Interactive,
    )?;
    let provider = build_provider(cfg)?;
    let registry: std::sync::Arc<ToolRegistry> =
        std::sync::Arc::new(crate::write_dirs::registry_for(cfg));
    let mcp = connect_mcp(
        cfg,
        registry.clone(),
        Some(registry.mcp_usage_ledger()),
        true,
    )
    .await?;

    // Bound rather than discarded: `/goal` binds a wrapper plugin whose
    // child-turn plane is spent by this session's own dispatcher (`#3911`).
    let sub_agents = crate::subagent::install_for_session(cfg, &registry)?;
    let ask = human_is_present(true);
    let active_rules = crate::rules::enforce_workspace_rules(
        &registry,
        &cfg.workspace_root,
        &cfg.authority,
        crate::rules::MidTurnAsk::tty_when(ask),
    );
    // Auto-build the code-graph index in the background (a cheap incremental
    // refresh if it already exists) and keep it fresh via the live watcher, so
    // `stella search` and the deck's Graph tab have an index this session
    // without a manual `stella init`. Non-blocking; status goes to stderr so
    // it never disturbs the prompt. Kept alive for the whole REPL; the
    // watcher stops when it drops.
    let (_session_graph, _graph_build) = spawn_session_graph(
        &cfg.workspace_root,
        Box::new(init::stderr_narrator()),
        Box::new(|| {}),
        Box::new(|_| {}),
    );
    let base_tools: &dyn ToolExecutor = match &mcp {
        Some(set) => set.as_ref(),
        None => &*registry,
    };
    let custom_tools = discover_custom_tools(cfg, true).await;
    let mut budget = build_budget_guard(budget_limit);
    let store = open_store(&cfg.workspace_root);
    // Session-scoped like `budget`: seeded once from prior sessions'
    // telemetry, then sharpened by every turn in this REPL.
    let calibration = seed_calibration(&store, cfg);
    // Session-scoped like `calibration`: every turn's engine reports its
    // call outcomes into this router's breaker (#2673) — the state a
    // resolution (and #2679's mid-turn fallback) reads to route around a
    // provider this session has watched fail.
    let router = session_router(cfg, &ModelRef::new(cfg.provider.id, cfg.model_id.clone()));

    plain::welcome_banner(
        cfg.provider.id,
        &cfg.model_id,
        &cfg.workspace_root.display().to_string(),
    );

    let mut presence = SessionPresence::announce(cfg, None);
    // Built once per session and reused verbatim on /clear — the byte-stable
    // prefix (instructions + baked memories + SessionStart hook context) is
    // the prompt-cache contract (see build_system_prompt).
    let system_prompt = with_session_hook_context_shown(
        build_system_prompt(cfg, &cfg.workspace_root, &active_rules),
        cfg,
        &show_hook_message_inline,
    )
    .await;
    let mut messages = vec![CompletionMessage::system(system_prompt.clone())];
    let mut memory =
        SessionMemory::open_for_session(&cfg.workspace_root, true, &cfg.authority, &active_rules);
    if let Some(m) = &mut memory {
        // Conformance-gated external CGP providers join before the first
        // recall, or are refused with a reason (#453).
        m.register_external_providers(|message| println!("  {} {message}", "!".yellow()))
            .await;
    }
    // Custom extensions: ⚡ commands/skills invocable as `/name args`, custom
    // agents behind `/agents`. Reloaded after `/init`, which may adopt new
    // ones from `.claude/`/`.agents/`. Load problems print up front so a
    // definition that failed to parse is visible, not silently absent.
    let mut custom = crate::extensions::CustomExtensions::load_with_authority(
        &cfg.workspace_root,
        &cfg.authority,
    );
    if let Some(report) = custom.problems_report() {
        for line in report.lines() {
            println!("  {line}");
        }
        println!();
    }

    // Machine-wide presence: the plain REPL registers like the deck does,
    // so its sessions are findable in every SESSIONS overlay and replayable
    // from their journals. No inbox notifications — the user is right here.
    // Agent whistle: one tap for the whole interactive-mode session, not one per turn —
    // a message whistled between turns still has somewhere to land, and
    // `HeadlessSteerTap::drain_steering` reads empty when there is nothing
    // queued, exactly as it does for a one-shot run. See `crate::whistle`'s
    // module docs and `crate::agent::goal::run_raw_one_shot`, which wires
    // the same tap the same way.
    let whistle_tap: std::sync::Arc<crate::whistle::tap::HeadlessSteerTap> =
        std::sync::Arc::default();
    let _whistle_listener = crate::whistle::spawn_for_session(presence.id(), whistle_tap.clone());
    let controls = stella_core::ports::TurnControls::none().with_steering(whistle_tap);

    loop {
        print!("{} ", ">".bright_cyan().bold());
        std::io::stdout().flush().map_err(|e| e.to_string())?;

        // Blocking stdin read off the async runtime's worker threads — the
        // user thinking at the prompt must not hold a worker hostage while
        // the session's graph watcher, MCP readers, and journal tasks share
        // that pool (matches `interactive::TtyAskUserIo::prompt`).
        let read = tokio::task::spawn_blocking(|| {
            let mut line = String::new();
            std::io::stdin()
                .lock()
                .read_line(&mut line)
                .map(|n| (n, line))
        })
        .await;
        let input = match read {
            Ok(Ok((0, _))) => break, // EOF (Ctrl+D)
            Ok(Ok((_, line))) => line,
            Ok(Err(e)) => return Err(format!("read error: {e}")),
            Err(e) => return Err(format!("read error: {e}")),
        };

        let input = input.trim();
        if input.is_empty() {
            continue;
        }
        if input == "/exit" || input == "/quit" || input == "exit" {
            break;
        }
        // `/info` (né `/models` — the old head still routes) lists the
        // configured providers and models.
        if matches!(input, "/info" | "/info list" | "/models" | "/models list") {
            cfg.print_models();
            continue;
        }
        // `/info refresh` is handled model-free: when the configured model
        // itself is broken, the catalog re-sync is part of digging out —
        // routing it into a model turn would fail on the very error being
        // fixed. (Changing a model happens in the deck's SETTINGS tab, via
        // `--model`, or by editing settings.json — not through a command.)
        if matches!(
            input,
            "/info refresh"
                | "/info refresh --force"
                | "/models refresh"
                | "/models refresh --force"
        ) {
            println!();
            if let Err(e) = crate::model_catalog::run_refresh(input.ends_with("--force")).await {
                println!("  {} refresh failed: {e}", "✗".red());
            }
            println!();
            continue;
        }
        if input == "/config" {
            // The REPL fallback has no startup dotenv-load record handy —
            // the source label just degrades to the generic `env:VAR` form
            // (see `Config::print_config`'s doc).
            cfg.print_config(None);
            continue;
        }
        if input == "/help" {
            print_help();
            continue;
        }
        if input == "/clear" {
            messages = vec![CompletionMessage::system(system_prompt.clone())];
            println!("  {}\n", "conversation cleared".dimmed());
            continue;
        }
        if input == "/agents" {
            println!("  {}\n", custom.render_agent_list().replace('\n', "\n  "));
            continue;
        }
        if input == "/init" {
            println!();
            let mut io = init::InitIo::stdout_tty();
            match init_workspace(
                Some(&*provider),
                &cfg.workspace_root,
                Some(&cfg.model_id),
                remaining_budget(&budget),
                cfg.durability.session_context(),
                &mut io,
            )
            .await
            {
                Ok((_domains, _cost_usd)) => {
                    // Re-open memory so recall/reflection use the taxonomy
                    // `/init` just wrote — otherwise the cached domains stay
                    // stale until the next launch. The re-open carries the
                    // record channel with it, because the constructor is where
                    // the channel is attached.
                    memory = SessionMemory::open_for_session(
                        &cfg.workspace_root,
                        true,
                        &cfg.authority,
                        &active_rules,
                    );
                    // `/init` may also have adopted new custom
                    // commands/skills/agents — make them invocable now, and
                    // report anything that failed to load.
                    custom = crate::extensions::CustomExtensions::load_with_authority(
                        &cfg.workspace_root,
                        &cfg.authority,
                    );
                    if let Some(report) = custom.problems_report() {
                        for line in report.lines() {
                            println!("  {line}");
                        }
                    }
                }
                Err(e) => println!("  {} init failed: {e}", "✗".red()),
            }
            println!();
            continue;
        }
        if let Some(usage) = bare_local_command_usage(input) {
            println!("  {}\n", usage.dimmed());
            continue;
        }
        if let Some(title) = input.strip_prefix("/rename ") {
            plain::rename_tab(title.trim());
            println!(
                "  {}\n",
                format!("tab renamed to `{}`", title.trim()).dimmed()
            );
            continue;
        }
        if let Some(color) = input.strip_prefix("/color ") {
            let name = color.trim();
            if plain::set_accent(name) {
                // Acknowledge in the newly-set accent itself — the welcome
                // banner uses a fixed palette and can't reflect the accent,
                // so re-printing it would silently ignore the change.
                println!(
                    "  {} {}\n",
                    "◆".color(accent()),
                    format!("accent set to {name}").color(accent()).bold()
                );
            }
            continue;
        }
        if input == "/goal" {
            println!(
                "  {}\n",
                "usage: /goal <what must be true when done>".dimmed()
            );
            continue;
        }
        if let Some(goal) = input.strip_prefix("/goal ") {
            let goal = goal.trim();
            if goal.is_empty() {
                println!(
                    "  {}\n",
                    "usage: /goal <what must be true when done>".dimmed()
                );
                continue;
            }
            // Same posture as the plain-prompt branch below.
            let submitted_goal =
                match user_prompt_submit_hook_shown(cfg, goal, &show_hook_message_inline).await {
                    Ok(submitted) => submitted,
                    Err(reason) => {
                        println!(
                            "  {} prompt rejected by a UserPromptSubmit hook: {reason}\n",
                            "✗".red()
                        );
                        continue;
                    }
                };
            let goal: &str = &submitted_goal.text;
            println!();
            // `/goal` binds the same wrapper plugin `stella goal` does
            // (`#3911`). Resolved per invocation rather than once for the
            // session: each `/goal` is its own arc and pins its own candidate
            // grant before its own first round, and a session that never types
            // `/goal` never pays for a resolve it does not use.
            let goal_wrapper = goal::resolve_goal_wrapper(cfg, goal::DEFAULT_GOAL_WRAPPER, None)
                .await
                .and_then(|(resolved, candidate)| {
                    let bound = goal::bind_goal_wrapper(cfg, resolved, &sub_agents, &candidate)?;
                    Ok((bound, candidate))
                });
            let (bound, candidate) = match goal_wrapper {
                Ok(pair) => pair,
                Err(failure) => {
                    eprintln!("  {} {failure}\n", "Error:".red().bold());
                    continue;
                }
            };
            // Phase 2 (#713): carried to the driver, which owns the event
            // channel this turn's telemetry rides and the tool stack its skill
            // scopes narrow.
            let mut recall = crate::memory::OpeningRecall::default();
            if let Some(m) = &mut memory {
                // Same schedule as the plain prompts above (#1221): one
                // interleaved sequence per workspace, not one per command.
                m.arm_recall_control();
                let touched =
                    stella_core::driver::loop_evidence::turn_evidence(&messages).touched_paths;
                let recalled = m.recall_block_reported(goal, &touched).await;
                recall = crate::memory::inject_opening_recall(
                    &mut messages,
                    recalled,
                    &cfg.steering_ledger,
                );
            }
            // The goal reaches the model through the wrapper's rounds, so what
            // its prompt hooks added goes in here, after the recall block and
            // ahead of everything the rounds append, the place it takes ahead
            // of a typed prompt.
            messages.extend(submitted_goal.context_message());
            // Everything the goal loop appends past here is this turn's work,
            // gating reflection on it (see `turn_warrants_reflection`).
            let turn_start = messages.len();
            let started_unix = crate::memory::unix_now_secs();
            presence.update_prompt(goal);
            // One ledger per round the wrapper held open (#3962), folded by
            // the driver from each round's own journal.
            let mut goal_rounds: Vec<TurnFriction> = Vec::new();
            let wrapper_id = bound.wrapper_id();
            let result = crate::wrapper_plugin::run_wrapped(
                &bound,
                goal,
                crate::wrapper_plugin::pre_turn_signals(false, budget_limit.is_some()),
                Some(candidate.grant.clone()),
                false,
                crate::wrapper_plugin::RawTurnDriver {
                    provider: &*provider,
                    base_tools,
                    custom_tools: &custom_tools,
                    registry: &registry,
                    messages: &mut messages,
                    budget: &mut budget,
                    calibration: &calibration,
                    router: &router,
                    cfg,
                    format: OutputFormat::Text,
                    store: &store,
                    prompt: goal,
                    session: presence.id(),
                    door: "goal",
                    wrapper_id: wrapper_id.as_str(),
                    recall,
                    memory: memory.as_mut(),
                    watch: &candidate.watch,
                    controls: controls.clone(),
                    results: Vec::new(),
                    friction: &mut goal_rounds,
                    rounds: crate::turn_row::TurnRow::new(),
                },
            )
            .await
            .map_err(|failure| failure.to_string());
            presence.needs_input();
            record_turn_episode(
                &memory,
                goal,
                &result,
                started_unix,
                &messages[turn_start..],
            )
            .await;
            if let Err(e) = &result {
                eprintln!("  {} {}\n", "Error:".red().bold(), e);
            }
            // `/goal` reflects ONCE over an arc of several turns, so it hands
            // reflection one ledger per round rather than one for the arc
            // (#3962). The fold it is not allowed to make is the merged one:
            // that is the mistake #3552 named on the wrapper's `TurnFacts`,
            // where the first round's tools are reported as the third round's.
            reflect_on_interactive_turn(
                &*provider,
                cfg,
                &mut memory,
                reflect::InteractiveTurn {
                    messages: &messages,
                    turn_start,
                    friction: &goal_rounds,
                },
                &result,
                &mut budget,
            )
            .await;
            continue;
        }

        // A custom command/skill (⚡): expand the template — arguments and
        // all — into the prompt the model turn runs. Reserved names never
        // reach a custom definition, so the REPL vocabulary above cannot be
        // shadowed even in argument-carrying forms the exact-match handlers
        // let through (e.g. `/help topic`).
        let mut expanded = if input.starts_with('/') {
            custom.expansion(input, REPL_RESERVED)
        } else {
            None
        };
        // Kept beside the prompt until recall exists to carry its event
        // (#5232): a `/slug` expansion used to reach the model with nothing
        // recording that the skill had been used, which is what appraisal
        // reads before retiring one.
        let invoked_skill = expanded.as_mut().and_then(|e| e.skill.take());
        let input = expanded.as_ref().map_or(input, |e| e.prompt.as_str());
        // Fired on the resolved prompt — the expanded template for a
        // `/slug` invocation, the raw line otherwise — since that is the
        // text about to become this turn's user message.
        let submitted =
            match user_prompt_submit_hook_shown(cfg, input, &show_hook_message_inline).await {
                Ok(submitted) => submitted,
                Err(reason) => {
                    println!(
                        "  {} prompt rejected by a UserPromptSubmit hook: {reason}\n",
                        "✗".red()
                    );
                    continue;
                }
            };
        let input: &str = &submitted.text;

        // The hooks' context, when they added any, then the prompt as typed.
        // The recall block below lands ahead of the pair.
        messages.extend(submitted.messages_in(&cfg.workspace_root));
        println!();

        let mut recall = crate::memory::OpeningRecall::default();
        if let Some(m) = &mut memory {
            // Proposal 4: A/B recall measurement — on every `rate`-th turn in
            // this workspace, suppress recall so the outcome is comparable to
            // recalled turns. The suppressed flag rides with the turn for
            // attribution.
            m.arm_recall_control();
            let touched =
                stella_core::driver::loop_evidence::turn_evidence(&messages).touched_paths;
            let recalled = m.recall_block_reported(input, &touched).await;
            recall =
                crate::memory::inject_opening_recall(&mut messages, recalled, &cfg.steering_ledger);
        }
        recall.note_invoked_skill(invoked_skill);

        // Everything `run_turn` appends past here is this turn's work; the
        // reflection gate reads only that slice (see `turn_warrants_reflection`).
        let turn_start = messages.len();
        let started_unix = crate::memory::unix_now_secs();
        presence.update_prompt(input);
        // This turn's friction, filled by `run_turn` from the journal its
        // renderer drained, and read by the reflection below (#3946).
        let mut friction = TurnFriction::default();
        let result = run_turn(
            &*provider,
            base_tools,
            &custom_tools,
            &registry,
            &mut messages,
            &mut budget,
            &calibration,
            &router,
            cfg,
            OutputFormat::Text,
            &store,
            persistence::TurnDoor::new("chat"),
            input,
            Some(presence.id()),
            recall,
            memory.as_mut(),
            controls.clone(),
            Some(&mut friction),
        )
        .await;
        presence.needs_input();
        record_turn_episode(
            &memory,
            input,
            &result,
            started_unix,
            &messages[turn_start..],
        )
        .await;
        if let Err(e) = &result {
            eprintln!("  {} {}\n", "Error:".red().bold(), e);
        }
        reflect_on_interactive_turn(
            &*provider,
            cfg,
            &mut memory,
            reflect::InteractiveTurn {
                messages: &messages,
                turn_start,
                friction: std::slice::from_ref(&friction),
            },
            &result,
            &mut budget,
        )
        .await;
    }

    if let Some(set) = &mcp {
        set.close_all().await;
    }
    presence.finish(stella_store::SessionStatus::Complete, None);
    println!("\n  {}", "Goodbye! ✦".white());
    Ok(())
}

/// Record one interactive turn as an episode — outcome and time window,
/// gated the same way as reflection so trivial conversational turns write
/// nothing. `pub(crate)`: the Command Deck's turn driver records through the
/// same helper.
pub(crate) async fn record_turn_episode<T, E>(
    memory: &Option<SessionMemory>,
    prompt: &str,
    result: &Result<T, E>,
    started_unix: i64,
    turn_messages: &[CompletionMessage],
) {
    let Some(m) = memory else {
        return;
    };
    if !turn_warrants_reflection(turn_messages) {
        return;
    }
    let episode_outcome = if result.is_ok() {
        EpisodeOutcome::Success
    } else {
        EpisodeOutcome::Failure
    };
    // Proposal 4's `[ab-control]` tag is appended by `record_episode` itself,
    // from the suppression flag this turn was armed with — it used to be
    // composed into the prompt here, where a 240-character prompt truncated it
    // away, and where the three other episode-writing surfaces never had it at
    // all.
    m.record_episode(prompt, episode_outcome, &[], started_unix, None)
        .await;
}

/// Cap on each MCP server's connect — the per-server bound
/// `McpToolSet::connect` enforces. Short: a server that cannot
/// even complete its handshake in 10s should not stall session start. Each
/// later `tools/call` gets the much longer `stella_mcp::DEFAULT_CALL_TIMEOUT`
/// instead (applied in [`connect_mcp_servers`]) — without that override the
/// connect bound would double as the call bound and kill every long-running
/// tool call at 10s.
pub(crate) const MCP_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The parse of the user's `$STELLA_HOME/mcp.toml`, the workspace's
/// `.stella/mcp.toml`, **and** every installed package's own `mcp.toml`,
/// split from the connect so a caller that owns a UI (the deck) can announce
/// the slow part before awaiting it (#98).
#[derive(Debug)]
pub(crate) enum McpPlan {
    /// No config file, no package servers, and nothing to say about it.
    None,
    /// No MCP this session, and a reason to surface exactly once.
    ///
    /// **A broken package cannot land here while any server would otherwise
    /// start** (#4733). One third party's typo must not disable the servers a
    /// user configured themselves, so a package that does not parse
    /// contributes nothing and rides in [`Self::Servers`]'s notices. It is
    /// only when nothing at all is left to connect that its reason becomes the
    /// session's reason — disabling nothing needs no protecting.
    Invalid(String),
    /// Servers to connect via [`connect_mcp_servers`].
    Servers {
        /// Never empty.
        servers: Vec<McpServerConfig>,
        /// How the list was narrowed on the way: a file of yours that was
        /// skipped, a package whose file did not parse, or a package server
        /// dropped because you run one under the same name.
        notices: Vec<String>,
        /// The servers whose capabilities start granted
        /// (`mcp_cmd::initial_grants`). It is built from the same read of
        /// the files as `servers`, so a file edited after that read cannot
        /// give a server another entry's decision.
        granted: std::collections::HashSet<String>,
    },
}

/// Your own MCP servers: `$STELLA_HOME/mcp.toml` with the workspace's
/// `.stella/mcp.toml` laid over it (`mcp_cmd::scopes`).
///
/// The one place the project-trust gate is asked about MCP. A cloned repo's
/// `.stella/mcp.toml` can name an arbitrary stdio `command` (executed at
/// session start — RCE on `git clone && stella`) or an attacker-controlled
/// http endpoint. That is the same code-execution risk as project hooks, so
/// it is gated by the same flag: untrusted, the workspace file is not read
/// and the reason is said once. The user file is not gated, for the reason
/// `~/.stella/stella.toml`'s hooks are not: only you write to it.
///
/// [`load_mcp_plan`] and [`own_mcp_server_names`] both read through here, so
/// the plan, its grant set and the plugin principals agree on whose server a
/// name is.
pub(crate) fn own_mcp_config(workspace_root: &std::path::Path) -> crate::mcp_cmd::OwnMcpConfig {
    crate::mcp_cmd::load_own_config(
        workspace_root,
        crate::settings::project_code_execution_trusted(),
    )
}

/// The server names you configured yourself: those in `$STELLA_HOME/mcp.toml`
/// and in the workspace's `.stella/mcp.toml`. A file that is missing, does
/// not parse, or is refused by the trust gate adds none.
///
/// The collision rule's left-hand side, named once so
/// [`load_mcp_plan`] and `tool_stack::contributed_server_principals` cannot
/// disagree about whose server a name belongs to.
pub(crate) fn own_mcp_server_names(workspace_root: &std::path::Path) -> Vec<String> {
    if crate::settings::filesystem_settings_disabled()
        || crate::enterprise_telemetry::process_free_authority_active()
    {
        return Vec::new();
    }
    own_mcp_config(workspace_root)
        .config
        .names()
        .into_iter()
        .map(str::to_string)
        .collect()
}

pub(crate) fn load_mcp_plan(cfg: &Config) -> McpPlan {
    if crate::settings::filesystem_settings_disabled()
        || crate::enterprise_telemetry::process_free_authority_active()
    {
        return McpPlan::None;
    }
    // Your own servers, behind the trust gate ([`own_mcp_config`]).
    //
    // The gate covers the packages too, and needs no second check to: a
    // project-tier package does not reach the roster at all in an untrusted
    // checkout, and a user-tier one is not gated, because nothing arrives
    // there except through `stella plugin install`'s consent transaction
    // (`plugin_cmd::roster::read_project_tier`).
    //
    // A file of yours that is refused or does not parse adds a notice and no
    // servers, and the rest still start. When nothing at all is left, that
    // notice becomes the session's reason, below.
    // In an untrusted repo, `servers()` starts your servers in
    // `$STELLA_HOME`, and each `--config-overlay` server in the folder that
    // holds the overlay file. So the repo's files do not decide what a runner
    // such as `npx` loads.
    let own = own_mcp_config(&cfg.workspace_root);
    let mut servers = own.servers();
    let mut notices = own.notices;

    // The packages', after the user's own, so the collision rule below reads
    // in one direction: yours is already in the list, and a package's copy of
    // that name is what gets dropped.
    for contributed in
        crate::plugin_cmd::package::contributed_mcp_servers(&cfg.workspace_root, &mut notices)
    {
        for server in contributed.servers {
            if servers.iter().any(|held| held.name == server.name) {
                // Not cosmetic: two servers sharing a name produce colliding
                // `mcp__<server>__<tool>` wire names, so the drop has to
                // happen and the human has to be told whose copy went.
                notices.push(format!(
                    "the {} plugin ships an MCP server called `{}` and you already run one \
                     under that name — yours is the one that started",
                    contributed.plugin, server.name
                ));
                continue;
            }
            servers.push(server);
        }
    }

    match (servers.is_empty(), notices.is_empty()) {
        (true, true) => McpPlan::None,
        // Nothing left to connect, so the reasons above are the session's.
        (true, false) => McpPlan::Invalid(notices.join(" · ")),
        _ => McpPlan::Servers {
            granted: crate::mcp_cmd::initial_grants(&own.config, &servers),
            servers,
            notices,
        },
    }
}

/// Stage 2 of MCP assembly: the slow part — up to [`MCP_CONNECT_TIMEOUT`]
/// per server. Best-effort and isolated per server (stella-mcp records
/// failures in the set instead of propagating them); the returned set wraps
/// `native` so non-`mcp__` tool names fall through to it.
pub(crate) async fn connect_mcp_servers(
    servers: &[McpServerConfig],
    native: std::sync::Arc<dyn ToolExecutor>,
    usage: Option<stella_store::mcp_usage::McpUsageLedger>,
    disabled: Option<stella_mcp::DisabledServers>,
    grants: Option<stella_mcp::CapabilityGrants>,
    auth: Option<std::sync::Arc<stella_mcp::OAuthManager>>,
) -> McpToolSet {
    let mut set = McpToolSet::connect_with_auth(servers, MCP_CONNECT_TIMEOUT, auth)
        .await
        // The connect bound would otherwise carry over as the per-call bound,
        // killing any tool call slower than [`MCP_CONNECT_TIMEOUT`] — connects
        // stay short, calls get the long default.
        .with_call_timeout(stella_mcp::DEFAULT_CALL_TIMEOUT)
        .wrapping(native);
    // Record each successful MCP call into the session's usage ledger, and
    // honor the session's disabled-servers set (both may be absent for a
    // one-shot run that never toggles servers).
    if let Some(usage) = usage {
        set = set.with_usage_ledger(usage);
    }
    if let Some(disabled) = disabled {
        set = set.with_disabled_servers(disabled);
    }
    // The first-enable handshake gate (SPEC §9.3). Installing a set makes it
    // default-deny, so every caller that can reach a human passes one — the
    // property must not depend on which surface is driving.
    if let Some(grants) = grants {
        set = set.with_capability_grants(grants);
    }
    set
}

/// Connect the session's MCP servers ([`load_mcp_plan`]), wrapping the
/// native registry so their tools merge into the agent's set under
/// `mcp__<server>__<tool>` names. Absent config -> None (zero overhead).
/// Connection is best-effort per server (stella-mcp isolates failures);
/// failed servers are reported once in text mode, never fatal. Deck mode
/// stages [`load_mcp_plan`] / [`connect_mcp_servers`] itself instead: the
/// connect must run behind the live TUI, with diagnostics as transcript
/// events rather than prints (#98).
pub(crate) async fn connect_mcp(
    cfg: &Config,
    native: std::sync::Arc<dyn ToolExecutor>,
    usage: Option<stella_store::mcp_usage::McpUsageLedger>,
    print_diagnostics: bool,
) -> Result<Option<Arc<McpToolSet>>, String> {
    let (servers, granted) = match load_mcp_plan(cfg) {
        McpPlan::None => return Ok(None),
        McpPlan::Invalid(reason) => {
            if print_diagnostics {
                eprintln!("  {} {reason}", "!".yellow());
            }
            return Ok(None);
        }
        McpPlan::Servers {
            servers,
            notices,
            granted,
        } => {
            if print_diagnostics {
                for notice in notices {
                    eprintln!("  {} {notice}", "!".yellow());
                }
            }
            (servers, granted)
        }
    };
    // A one-shot run has no interactive enable/disable, so no disabled set.
    // It DOES get the capability gate: a grant is recorded on disk, so a run
    // with no deck attached reads the same answer the deck wrote, and a server
    // nobody has reviewed must not become callable by being run from a script.
    let auth = crate::mcp_cmd::oauth_manager(&cfg.workspace_root)?;
    let grants = Arc::new(std::sync::Mutex::new(granted));
    let set = connect_mcp_servers(&servers, native, usage, None, Some(grants), Some(auth)).await;
    if print_diagnostics {
        crate::mcp_cmd::print_connect_diagnostics(&set);
    }
    // Arc'd so a pipeline driver can share the same connected set into the
    // Best-of-N candidate tool surface and orchestrator pre-fetch (issue
    // #248 Phase 1) alongside its own `&dyn ToolExecutor` borrow.
    Ok(Some(Arc::new(set)))
}

pub(crate) async fn discover_custom_tools(
    cfg: &Config,
    print_diagnostics: bool,
) -> Vec<CustomTool> {
    if crate::enterprise_telemetry::process_free_authority_active() {
        return Vec::new();
    }
    // The manifest walk is synchronous directory I/O — off the runtime
    // worker thread it goes (#64).
    let root = cfg.workspace_root.clone();
    let include_workspace = cfg.authority.project_custom_tools_allowed;
    let report = tokio::task::spawn_blocking(move || {
        custom_tool_report_for_scopes(&root, include_workspace)
    })
    .await
    .unwrap_or_else(|_| custom_tool_report_for_scopes(&cfg.workspace_root, include_workspace));
    // The tool-foundry gate (#830) — applied at this chokepoint because it
    // needs the adoption ledger and discovery has no store handle.
    let mut report = crate::tool_foundry::adopt::gate_discovery(report, &cfg.workspace_root);
    // The operator's `[foundry]` runtime policy: network allowlist
    // membership and breaker thresholds, stamped host-side so a manifest can
    // never grant them to itself.
    crate::tool_foundry::apply_foundry_runtime(&mut report.tools, &cfg.workspace_root);
    if print_diagnostics {
        for diagnostic in &report.diagnostics {
            eprintln!(
                "  {} custom tool skipped: {} — {}",
                "!".yellow(),
                diagnostic.path.display(),
                diagnostic.reason
            );
        }
        if !report.diagnostics.is_empty() {
            eprintln!(
                "  {}",
                "run `stella tools --validate` to check every custom tool manifest".dimmed()
            );
        }
    }
    report.tools
}

/// Why a tool is off, phrased as the settings entry that did it — nothing is
/// "disabled (default)" any more, so the only honest answer names a key.
fn policy_reason(policy: &stella_tools::policy::ToolPolicy, name: &str) -> String {
    match crate::tool_policy::disabled_by(policy, name) {
        Some(key) => format!("\"tools\": {{\"{key}\": \"off\"}} in settings"),
        // Unreachable for a name the caller already found denied; a plain
        // sentence beats an unwrap if the two ever disagree.
        None => "a settings entry".to_string(),
    }
}

/// `stella tools` — list the tools the agent would have this session:
/// native built-ins, developer custom tools (with their source manifests),
/// and any discovery diagnostics for broken manifests. MCP-server tools
/// (.stella/mcp.toml) are merged in at session build time and are not
/// enumerated here — connecting to the servers is out of scope for a listing.
pub fn run_tools_listing() -> Result<(), String> {
    let workspace_root =
        std::env::current_dir().map_err(|e| format!("cannot determine workspace root: {e}"))?;
    plain::section_header("Stella tools");

    // The listing mirrors a real session: the registry builds the full
    // surface, and the operator's `"tools"` switches decide what survives.
    let settings = crate::settings::Settings::load(&workspace_root)?;
    let policy = settings.tool_policy();
    let registry = ToolRegistry::new(workspace_root.clone());
    println!("  {}", "built-in:".dimmed());
    let mut native: Vec<String> = stella_core::ports::ToolExecutor::schemas(&registry)
        .into_iter()
        .map(|s| s.name)
        .collect();
    native.sort();
    for name in &native {
        if policy.allows(name) {
            // A tool whose actions are individually switched off is still on,
            // and would print as plainly on. An operator who cannot see the
            // switch they set has no way to find the refusal the session hits.
            let withheld = policy.denied_actions(name);
            if withheld.is_empty() {
                println!("    {} {}", "·".dimmed(), name);
            } else {
                println!(
                    "    {} {} {}",
                    "·".dimmed(),
                    name,
                    format!("— {} off", withheld.join(", ")).dimmed()
                );
            }
        } else {
            println!(
                "    {} {}",
                "·".dimmed(),
                format!("{name} — off ({})", policy_reason(&policy, name)).dimmed()
            );
        }
    }
    // A denied name that never registered would otherwise vanish silently;
    // list it as off rather than pretend it does not exist.
    let mut withheld: Vec<&str> = policy
        .denied_builtins()
        .into_iter()
        .filter(|name| !native.iter().any(|live| live == name))
        .collect();
    withheld.sort_unstable();
    for name in withheld {
        println!(
            "    {} {}",
            "·".dimmed(),
            format!("{name} — off ({})", policy_reason(&policy, name)).dimmed()
        );
    }
    if policy.is_default() {
        println!(
            "    {}",
            "every tool is on — switch one off with \"tools\": {\"<name|group|*>\": \"off\"} \
             in settings"
                .dimmed()
        );
    }

    let user_root = crate::paths::user_extension_root();
    // Gated: an ungated listing would advertise a withheld tool as available.
    let found = custom::discover_in_scopes(
        &workspace_root,
        user_root.as_deref(),
        settings.authority_policy.project_custom_tools_allowed,
    );
    let report = crate::tool_foundry::adopt::gate_discovery(found, &workspace_root);
    println!(
        "\n  {}",
        "custom (.stella/tools/, ~/.stella/tools/):".dimmed()
    );
    if report.tools.is_empty() {
        println!(
            "    {}",
            "none — drop a <name>.toml manifest in .stella/tools/ to add one".dimmed()
        );
    }
    for tool in &report.tools {
        println!(
            "    {} {} — {}",
            "·".green(),
            tool.name.bright_magenta(),
            format!("{}{}", tool.claims_label(), tool.description).dimmed()
        );
    }
    for diagnostic in &report.diagnostics {
        println!(
            "    {} {} — {}",
            "✗".red(),
            diagnostic.path.display(),
            diagnostic.reason.red()
        );
    }

    println!(
        "\n  {}",
        "MCP servers (.stella/mcp.toml) merge more tools at session start — \
         not enumerated here."
            .dimmed()
    );
    Ok(())
}

/// `stella tools --validate [DIR]` — the strict pre-flight for custom tool
/// manifests. Where discovery (and the plain listing above) stays lenient,
/// this checks every `*.toml` in `dir` (or, by default, the same directories
/// discovery scans) and reports errors, warnings, and infos per file — see
/// `stella_tools::validate`. Returns `Err` when any manifest has errors, so
/// the process exits non-zero and a broken manifest is caught *before* a run
/// consumes model budget.
pub fn run_tools_validation(dir: Option<&std::path::Path>) -> Result<(), String> {
    let workspace_root =
        std::env::current_dir().map_err(|e| format!("cannot determine workspace root: {e}"))?;
    plain::section_header("Custom tool manifests — validation");

    let report = match dir {
        Some(dir) => {
            if !dir.is_dir() {
                return Err(format!(
                    "`{}` is not a directory — pass a directory of *.toml manifests, or omit \
                     the value to check .stella/tools/ and ~/.stella/tools/",
                    dir.display()
                ));
            }
            println!("  {} {}", "checking:".dimmed(), dir.display());
            validate::validate_dir(dir, &workspace_root)
        }
        None => {
            println!(
                "  {} {}",
                "checking:".dimmed(),
                ".stella/tools/, ~/.stella/tools/".dimmed()
            );
            validate::validate_default(&workspace_root)
        }
    };

    if report.manifests.is_empty() {
        println!(
            "  {}",
            "no manifests found — drop a <name>.toml in .stella/tools/ to add a custom tool"
                .dimmed()
        );
        return Ok(());
    }

    println!();
    for manifest in &report.manifests {
        let mark = if manifest.has_errors() {
            "✗".red()
        } else {
            "✓".green()
        };
        let name = manifest
            .name
            .as_deref()
            .map(|n| format!(" ({n})"))
            .unwrap_or_default();
        println!(
            "  {mark} {}{}",
            manifest.path.display(),
            name.bright_magenta()
        );
        for issue in &manifest.issues {
            let (label, message) = match issue.severity {
                validate::Severity::Error => ("error:".red().bold(), issue.message.red()),
                validate::Severity::Warning => ("warning:".yellow().bold(), issue.message.normal()),
                validate::Severity::Info => ("info:".dimmed(), issue.message.dimmed()),
            };
            println!("      {label} {message}");
        }
    }

    let failed = report.manifests.iter().filter(|m| m.has_errors()).count();
    let ok = report.manifests.len() - failed;
    println!(
        "\n  {} manifest(s) checked: {} ok, {} with errors, {} warning(s)",
        report.manifests.len(),
        ok,
        failed,
        report.warning_count()
    );

    if failed > 0 {
        Err(format!(
            "{failed} of {} custom tool manifest(s) failed validation",
            report.manifests.len()
        ))
    } else {
        Ok(())
    }
}

/// Open the workspace SQLite store (`.stella/private/store.db`). Persistence is
/// observability, not a work dependency: a store that won't open warns once
/// and the session runs on without it — never a startup failure.
pub(crate) fn open_store(workspace_root: &std::path::Path) -> Option<Arc<Store>> {
    // Persisted telemetry can feed calibration and extension-authored rules
    // back into later sessions. Claim-mode trials are isolated and ephemeral:
    // do not read that state or create `.stella/private/store.db` in the task — which
    // is what `session_persistence()` answers.
    //
    // The open itself is `stella_runtime::open_store`, which *returns* the
    // degradation notice instead of printing it. Rendering it is this layer's
    // job precisely because it is the layer that knows stdout may be
    // machine-readable JSON and the glyph belongs on stderr (#971).
    let (store, notice) = stella_runtime::open_store(workspace_root, session_persistence());
    if let Some(notice) = notice {
        eprintln!("  {} {}", "⚠".yellow(), notice.message);
    }
    store
}

fn print_help() {
    println!("  {}\n", "Stella Commands".bright_cyan().bold());
    println!("  {}  Send a prompt to the agent", "type message".dimmed());
    println!(
        "  {}         List configured providers and models (`/info refresh` re-syncs the catalog)",
        "/info".bright_magenta()
    );
    println!(
        "  {}        Show current configuration",
        "/config".bright_magenta()
    );
    println!(
        "  {}         Clear conversation history",
        "/clear".bright_magenta()
    );
    println!(
        "  {}  Work in judged rounds until a verifier confirms the goal is met",
        "/goal <text>".bright_magenta()
    );
    println!(
        "  {}      List custom agents (⚡ from .stella/agents or ~/.stella/agents)",
        "/agents".bright_magenta()
    );
    println!(
        "  {} Rename this terminal tab",
        "/rename <name>".bright_magenta()
    );
    println!(
        "  {}  Change the accent color (multi-window)",
        "/color <name>".bright_magenta()
    );
    println!(
        "  {}          Index the workspace: domain taxonomy + code graph",
        "/init".bright_magenta()
    );
    println!("  {}          Show this help", "/help".bright_magenta());
    println!("  {}          Exit Stella", "/exit".bright_magenta());
    println!("  {}          Exit Stella", "/quit".bright_magenta());
    println!("  {}         Exit Stella", "Ctrl+D".dimmed());
    println!();
}

#[cfg(test)]
mod tests;
