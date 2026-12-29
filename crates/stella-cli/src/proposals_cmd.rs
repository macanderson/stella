//! `stella proposals` — the review surface.
//!
//! The observable this phase exists for: a proposal is reviewable **before** it
//! becomes a skill, which is the part users cannot do today. `list` shows what
//! the loop wants to make durable and the evidence behind it; `keep`, `edit`,
//! and `ignore` decide, and each decision is an immutable promotion event in the
//! lifecycle ledger. `retract` is the reverse of `keep` for the one artifact
//! this surface publishes to disk — see [`retract`] for why a rule needed its
//! own rollback verb when the other evolution surfaces already had one.
//!
//! ## Governance lives here, and it is not configurable
//!
//! Three of spec §5.4's authority rules are enforced on this path:
//!
//! * **an inferred record starts advisory and can never start blocking.** Every
//!   `keep` and `edit` records `Advisory`. There is no flag to change that —
//!   `PromotionEventRecord::new` refuses a system-granted blocking enforcement
//!   outright, so the rule holds even against a future caller here.
//! * **scope and sharing never widen automatically.** Nothing on this path
//!   writes a sharing scope at all. A proposal induced from local evidence stays
//!   local; publication is out of scope for this phase (spec §9) and there is no
//!   code path to it.
//! * **a declined proposal does not come back next turn.** `ignore` writes a
//!   `Rejected` event, and induction consults those events as a cooldown.
//!
//! ## Why every outcome is an event rather than a status column
//!
//! A mutable status answers "what is the state now" and destroys "how did it get
//! there". The gate criterion is that Keep/Edit/Ignore *replay identically from
//! the event log*, which is only meaningful if the log is the authority. So a
//! decision appends; nothing is ever updated.

use clap::Subcommand;
use colored::Colorize;

use stella_context::{ContextStore, LedgerAppend};
use stella_records::context_record::{
    ContextRecordKind, DirectiveEnforcement, LIFECYCLE_SCHEMA_VERSION, PromotionAction,
    PromotionActor, PromotionEventRecord, ProposalRecord, RecordProposalKind, decision_grade,
    published_grade,
};

use crate::memory::rules_mining::RulePublication;

/// Subcommands under `stella proposals`.
#[derive(Subcommand, Clone)]
pub enum ProposalsCmd {
    /// List proposals the loop has induced, with the evidence behind each.
    List {
        /// Include proposals already decided on.
        #[arg(long)]
        all: bool,
        /// Maximum proposals to show.
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Accept a proposal as written. Recorded as an advisory confirmation.
    Keep {
        /// The proposal's candidate id, as shown by `list`.
        id: String,
        /// Why — recorded on the event, because a governance decision with no
        /// reason is not auditable.
        #[arg(long, default_value = "kept from the review surface")]
        reason: String,
    },
    /// Accept a proposal with different wording.
    Edit {
        /// The proposal's candidate id, as shown by `list`.
        id: String,
        /// The replacement text.
        body: String,
        #[arg(long, default_value = "edited from the review surface")]
        reason: String,
    },
    /// Decline a proposal. It will not be re-proposed while the decision
    /// stands.
    Ignore {
        /// The proposal's candidate id, as shown by `list`.
        id: String,
        #[arg(long, default_value = "declined from the review surface")]
        reason: String,
    },
    /// Take back a rule that was already published, so it stops steering.
    ///
    /// `ignore` prevents a write; this reverses one. The record file stays on
    /// disk marked retracted and the retraction is appended to the governance
    /// ledger, so what Stella believed and when it stopped stays readable.
    Retract {
        /// The published rule's candidate id, as shown by `stella context
        /// list` — or its full `ctx.<set>.<id>` lineage when the short form
        /// names more than one.
        id: String,
        #[arg(long, default_value = "retracted from the review surface")]
        reason: String,
    },
    /// Extract observations from the reflection log and induce proposals over
    /// them, without waiting for a turn to reflect.
    ///
    /// The loop already does this after every reflection. This verb exists so
    /// the review surface is usable on its own: "show me what is pending" is a
    /// useless question if the only way to populate it is to run a turn and
    /// hope. Replay-idempotent like the loop's own pass — running it twice
    /// changes nothing.
    Refresh,
}

/// How many records a review read will pull. Generous — the ledger is local and
/// a person reviewing proposals wants to see all of them, not a page.
const READ_LIMIT: usize = 2_000;

/// Run a `stella proposals` subcommand against the workspace's context store.
pub fn run_proposals(cmd: &ProposalsCmd) -> Result<(), String> {
    let workspace_root = std::env::current_dir().map_err(|e| e.to_string())?;
    let db_path = crate::memory::context_db_path(&workspace_root)?;
    let store = ContextStore::open(&db_path).map_err(|e| e.to_string())?;

    match cmd {
        ProposalsCmd::List { all, limit } => list(&store, *all, *limit),
        ProposalsCmd::Keep { id, reason } => decide_in(
            &store,
            Some(&workspace_root),
            id,
            PromotionAction::Confirmed,
            Some(DirectiveEnforcement::Advisory),
            None,
            reason,
        )
        .map(|_| ()),
        ProposalsCmd::Edit { id, body, reason } => decide_in(
            &store,
            Some(&workspace_root),
            id,
            PromotionAction::Confirmed,
            Some(DirectiveEnforcement::Advisory),
            Some(body.clone()),
            reason,
        )
        .map(|_| ()),
        ProposalsCmd::Ignore { id, reason } => decide_in(
            &store,
            Some(&workspace_root),
            id,
            PromotionAction::Rejected,
            None,
            None,
            reason,
        )
        .map(|_| ()),
        ProposalsCmd::Retract { id, reason } => retract::retract_rule(&workspace_root, id, reason),
        ProposalsCmd::Refresh => refresh(&store, &workspace_root),
    }
}

/// Run one extraction + induction pass over the reflection log.
///
/// Unlike the loop's own pass this reports what it did rather than staying
/// silent, because a person typed it and a command that prints nothing is
/// indistinguishable from one that failed.
fn refresh(store: &ContextStore, workspace_root: &std::path::Path) -> Result<(), String> {
    let log_path = stella_store::workspace_private_state_path(workspace_root, "reflections.jsonl")
        .map_err(|e| format!("cannot resolve the reflection log: {e}"))?;
    if !log_path.exists() {
        println!(
            "  {} no reflection log yet — nothing to mine.",
            "·".dimmed()
        );
        return Ok(());
    }

    let extracted = crate::memory::observations::extract_reflection_observations(store, &log_path);
    let observations = crate::memory::observations::all_observations(store, READ_LIMIT);
    let before = current_proposals(store).len();

    // BOTH miners, over one observation pool — the same thing the loop does.
    // Running only the skills half here would make `refresh` quietly disagree
    // with the loop it is standing in for, which is the whole failure mode a
    // convenience verb like this invites.
    crate::memory::proposals::induce_proposals(
        store,
        &observations,
        &[],
        // The same rejections the loop reads (#5046), for the same reason both
        // miners run here: a `refresh` that re-proposed a skill the user just
        // rejected in the SKILLS tab would disagree with the loop it is
        // standing in for.
        &crate::skill_manager::rejections(workspace_root),
        &stella_learn::skills::SkillMineConfig::default(),
    );
    crate::memory::rules_mining::induce_rule_proposals(
        store,
        &observations,
        &crate::rules::load_workspace_rules_unfiltered(workspace_root),
        &stella_learn::rules::MineConfig::default(),
    );
    let after = current_proposals(store).len();

    println!(
        "  {} {extracted} new observation(s), {} observation(s) total, \
         {} proposal(s) ({} new)",
        "✦".white(),
        observations.len(),
        after,
        after.saturating_sub(before)
    );
    Ok(())
}

/// The newest revision of each proposal lineage, newest lineage first.
///
/// Reads every revision and folds rather than asking the ledger for "the
/// latest": revisions are append-only, so "latest" is a property of the read,
/// and computing it here keeps the storage layer free of policy.
pub(crate) fn current_proposals(store: &ContextStore) -> Vec<ProposalRecord> {
    let mut latest: std::collections::BTreeMap<String, ProposalRecord> =
        std::collections::BTreeMap::new();
    for proposal in crate::memory::proposals::all_proposals(store, READ_LIMIT) {
        latest.insert(proposal.lineage_id.clone(), proposal);
    }
    let mut out: Vec<ProposalRecord> = latest.into_values().collect();
    out.sort_by(|a, b| {
        b.observed_at
            .cmp(&a.observed_at)
            .then_with(|| a.candidate_id.cmp(&b.candidate_id))
    });
    out
}

/// Every promotion event in **append order** — the replay source.
///
/// Append order, not `observed_at` order. Two decisions made in the same second
/// carry the same `observed_at`, and the secondary sort is a content hash, so an
/// `observed_at` read would order "ignore then keep" by hash rather than by what
/// the user actually did last. That is not a flake — it is a deterministic wrong
/// answer, which a test only catches if it happens to pick colliding ids.
pub(crate) fn promotion_events(store: &ContextStore) -> Vec<PromotionEventRecord> {
    store
        // The newest window: `decisions` folds current standing last-write-wins,
        // so the oldest-`READ_LIMIT` read froze it once the log grew past the
        // bound (#818). Append order is still required for the fold.
        .records_of_kind_newest_in_append_order(
            ContextRecordKind::PromotionEvent.as_str(),
            READ_LIMIT,
        )
        .unwrap_or_default()
        .into_iter()
        .filter_map(|row| serde_json::from_str::<PromotionEventRecord>(&row.body).ok())
        .collect()
}

/// The decision standing against each proposal lineage, replayed from the log.
///
/// Last write wins, which is the whole state machine: a user who ignores a
/// proposal and later keeps it has kept it, and both acts remain readable.
pub(crate) fn decisions(
    store: &ContextStore,
) -> std::collections::HashMap<String, PromotionAction> {
    let mut out = std::collections::HashMap::new();
    for event in promotion_events(store) {
        out.insert(event.proposal_lineage_id.clone(), event.action);
    }
    out
}

fn list(store: &ContextStore, all: bool, limit: usize) -> Result<(), String> {
    let decided = decisions(store);
    let proposals = current_proposals(store);
    let mut shown = 0usize;

    for proposal in &proposals {
        let decision = decided.get(&proposal.lineage_id);
        if !all && decision.is_some() {
            continue;
        }
        if shown >= limit {
            break;
        }
        shown += 1;

        let status = match decision {
            Some(PromotionAction::Rejected) => "ignored".red().to_string(),
            Some(action) => action.as_str().green().to_string(),
            None if proposal.is_eligible(3, 3) => "eligible".bright_magenta().to_string(),
            None => "collecting".dimmed().to_string(),
        };
        println!(
            "\n{} {}  [{status}] [{}]",
            "✦".white(),
            proposal.candidate_id.bold(),
            proposal.proposal_kind.as_str().dimmed()
        );
        println!("  {}", proposal.body);
        // The explanation the phase promises: "three separate tasks, here they
        // are." Distinct tasks first, because that is the number that gates.
        println!(
            "  {} {} distinct task(s), {} observation(s), confidence {}",
            "why:".dimmed(),
            proposal.score.distinct_tasks,
            proposal.score.occurrences,
            proposal.confidence.get()
        );
        // The grade, beside the count rather than folded into it (#2782). A
        // confidence of 90 reads the same whether it came from a passing test
        // or from three agreeing opinions; this line is what tells them apart.
        match proposal.provenance {
            Some(grade) => println!(
                "  {} {} — {}",
                "evidence:".dimmed(),
                grade.as_str().bold(),
                grade.describe().dimmed()
            ),
            None => println!(
                "  {} {}",
                "evidence:".dimmed(),
                "not recorded (written before evidence grading)".dimmed()
            ),
        }
        for observation in &proposal.supporting_observations {
            println!("    {} {observation}", "·".dimmed());
        }
    }

    if shown == 0 {
        println!("  {} no proposals awaiting review.", "·".dimmed());
        if !all && !proposals.is_empty() {
            println!(
                "  {} re-run with --all to include decided ones.",
                "·".dimmed()
            );
        }
    }
    Ok(())
}

/// Resolve a user-typed id to exactly one proposal.
///
/// Matches the candidate id first, then the full lineage id. The candidate id
/// can be ambiguous by construction: the skills and rules miners share
/// `stella_learn::mining`, so one lesson derives the same `<slug>-<hash8>` for
/// both — a knowledge proposal and a directive proposal can genuinely wear the
/// same candidate id. Rather than pick one, this refuses and prints the lineage
/// ids to disambiguate with, because silently deciding the wrong artifact is
/// the failure that would be hardest to notice.
fn resolve_proposal(store: &ContextStore, id: &str) -> Result<ProposalRecord, String> {
    let all = current_proposals(store);
    if let Some(exact) = all.iter().find(|p| p.lineage_id == id) {
        return Ok(exact.clone());
    }
    let matches: Vec<&ProposalRecord> = all.iter().filter(|p| p.candidate_id == id).collect();
    match matches.as_slice() {
        [] => Err(format!(
            "no proposal with candidate id `{id}` — run \
             `stella proposals list` to see what is awaiting review"
        )),
        [one] => Ok((*one).clone()),
        many => Err(format!(
            "`{id}` names {} proposals of different kinds. Re-run with one of \
             these instead:\n{}",
            many.len(),
            many.iter()
                .map(|p| format!("      {}", p.lineage_id))
                .collect::<Vec<_>>()
                .join("\n")
        )),
    }
}

/// [`decide_in`] with no workspace, so a decision records its event without
/// touching the filesystem. Test-only: every real caller has a workspace root
/// and a kept directive must actually reach `.stella/rules/`, so a production
/// path that could not materialize would be a decision with no effect.
#[cfg(test)]
fn decide(
    store: &ContextStore,
    candidate_id: &str,
    action: PromotionAction,
    enforcement: Option<DirectiveEnforcement>,
    edited_body: Option<String>,
    reason: &str,
) -> Result<(), String> {
    decide_in(
        store,
        None,
        candidate_id,
        action,
        enforcement,
        edited_body,
        reason,
    )
    .map(|_| ())
}

/// Record a decision, and — for a kept **directive** — materialize the rule
/// file it describes.
///
/// A kept knowledge proposal needs no side effect — the skills loop writes
/// eligible skills on its own. A directive is different: it is held back from
/// auto-activation below the confidence bar precisely so a person decides, and
/// a "keep" that recorded an event without writing the rule would be a decision
/// with no effect.
///
/// Returns what the rule write did, so a caller can read the gate's answer —
/// including the grade it weighed — rather than only the line it printed.
/// `None` when this decision materialized nothing: a knowledge proposal, an
/// ignore, or a store with no workspace under it. A write that errored is
/// `None` too, and is printed where it happened: the decision still stands,
/// and a later pass can re-apply it.
fn decide_in(
    store: &ContextStore,
    workspace_root: Option<&std::path::Path>,
    candidate_id: &str,
    action: PromotionAction,
    enforcement: Option<DirectiveEnforcement>,
    edited_body: Option<String>,
    reason: &str,
) -> Result<Option<RulePublication>, String> {
    let proposal = resolve_proposal(store, candidate_id)?;

    // `PromotionActor::User` because this command refuses to run for an agent
    // (`crate::agent_child`), so a person decided. That is also
    // the only actor permitted to grant blocking enforcement — and this path
    // never asks for it, so an inferred record cannot reach blocking here even
    // by mistake.
    let event = PromotionEventRecord::new(
        &proposal.lineage_id,
        action,
        PromotionActor::User,
        enforcement,
        edited_body,
        reason,
        stella_context::format_rfc3339(crate::memory::unix_now_secs()),
    )
    .map_err(|e| e.to_string())?;
    record_event(store, &event)?;

    // The event is the authority and is recorded first; materializing the rule
    // is a projection of it. If the write fails the decision still stands and a
    // later pass can re-apply it, which is the right way round — the reverse
    // would leave a rule on disk that no event explains.
    let materialized =
        if let (Some(root), RecordProposalKind::Directive, PromotionAction::Confirmed) =
            (workspace_root, proposal.proposal_kind, action)
        {
            materialize_directive(root, &proposal, &event).ok()
        } else {
            None
        };

    println!(
        "  {} {} {}",
        "✓".green(),
        action.as_str(),
        proposal.candidate_id.bold()
    );
    Ok(materialized)
}

/// Write the rule a kept directive proposal describes into `.stella/rules/`.
///
/// Advisory by construction: the candidate is rebuilt from the proposal with
/// **no guard**, so the rule is Tier 1 and `evaluate_guards` can never deny a
/// tool call on it. There is no argument here that could make it Tier 2 — the
/// review surface cannot express blocking, which is what makes "no inferred
/// directive reaches blocking by any path" checkable rather than hopeful.
///
/// An edit replaces the body and nothing else; the id is unchanged, so editing
/// does not orphan the proposal's lineage.
///
/// **The grade this stands on is the stronger of two answers.** A person got
/// here by reading the statement and confirming it. A grade that recorded only
/// what the mining folded to would drop that reading. Then no path could ever
/// reach `ProvenanceGrade::HumanReview`. `published_grade` keeps the stronger
/// half, so a mined proposal is not talked down by being read.
///
/// A reviewer's sign-off does not buy the write. A rule steers whoever runs
/// the next turn, so the gate prices it at
/// `ProvenanceGrade::EnvironmentObservation` — above both the rung a keep
/// supplies and the rung a mined pattern earns. So a keep on either publishes
/// nothing and says why, and the grade the gate weighed is the one the refusal
/// names.
///
/// Returns that answer as well as printing it, so a caller can read which
/// grade was weighed.
fn materialize_directive(
    workspace_root: &std::path::Path,
    proposal: &ProposalRecord,
    event: &PromotionEventRecord,
) -> Result<RulePublication, String> {
    let candidate = stella_learn::rules::RuleCandidate {
        id: proposal.candidate_id.clone(),
        text: event
            .edited_body
            .as_deref()
            .unwrap_or(&proposal.body)
            .to_string(),
        description: proposal.title.clone(),
        occurrences: proposal.score.occurrences as usize,
        salient: proposal.score.salient,
        evidence: Vec::new(),
        guard: None,
        score: 0,
    };
    // The stronger of what the evidence folded to and what the reviewer's own
    // decision earns, carried onto the record so the rule still says what it
    // stands on (#2782) — and asked against the evidence gate on the way.
    // `LocalHuman` because a person typed this command; the authority does not
    // lift a weak grade, and is not meant to. The refusal is printed where the
    // keep was typed, so a person who decided to publish learns that nothing
    // was published and why.
    let grade = published_grade(
        proposal.provenance,
        decision_grade(event.actor, event.action),
    );
    let outcome = crate::memory::rules_mining::write_rule(
        workspace_root,
        &candidate,
        grade,
        stella_protocol::provenance::PublicationAuthority::LocalHuman,
    );
    match &outcome {
        Ok(RulePublication::Written(path)) => {
            println!("    {} wrote {}", "·".dimmed(), path.display());
            if let Some(grade) = grade {
                println!("    {} {}", "evidence:".dimmed(), grade.as_str().bold());
            }
        }
        Ok(RulePublication::AlreadyPresent) => println!(
            "    {} a rule file for `{}` already exists — left untouched",
            "·".dimmed(),
            candidate.id
        ),
        Ok(RulePublication::Refused(refusal)) => println!(
            "    {} {}",
            "✗".red(),
            crate::promotion_gate::refusal_line(
                crate::promotion_gate::Published::Rule,
                &candidate.id,
                refusal,
            )
        ),
        Err(reason) => println!(
            "    {} could not publish `{}`: {reason}",
            "✗".red(),
            candidate.id
        ),
    }
    outcome
}

/// Append a promotion event to the ledger.
pub(crate) fn record_event(
    store: &ContextStore,
    event: &PromotionEventRecord,
) -> Result<(), String> {
    let body = serde_json::to_string(event).map_err(|e| e.to_string())?;
    store
        .append_record(LedgerAppend {
            record_id: &event.record_id,
            lineage_id: &event.lineage_id,
            record_kind: ContextRecordKind::PromotionEvent.as_str(),
            record_hash: &event.record_hash,
            schema_version: LIFECYCLE_SCHEMA_VERSION,
            body: &body,
            observed_at: &event.occurred_at,
            supersedes: None,
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Record a decision against a proposal, for tests in sibling modules that need
/// to drive the review surface without a terminal.
///
/// Deliberately narrow: it takes an action and a reason and nothing else, so it
/// cannot be used to reach an enforcement level the real surface refuses.
#[cfg(test)]
pub(crate) fn decide_for_test(
    store: &ContextStore,
    candidate_id: &str,
    action: PromotionAction,
    reason: &str,
) -> Result<(), String> {
    let enforcement =
        (action == PromotionAction::Confirmed).then_some(DirectiveEnforcement::Advisory);
    decide(store, candidate_id, action, enforcement, None, reason)
}

mod retract;
/// The unprinted half of `stella proposals retract`, for the efficacy sweep.
pub(crate) use retract::retract_published;

#[cfg(test)]
mod tests;
