//! The commands a person has to run, refused when an agent runs them.
//!
//! [`stella_tools::person_decisions`] lists them and says why. The `bash` tool
//! refuses the ones it can read in the command text. This is the other half: it
//! runs inside the command itself, so it also catches a script that calls
//! `stella`.

use stella_tools::person_decisions::{AGENT_CHILD_ENV, PersonDecision};

use crate::cli::Command;
use crate::context_cmd::ContextCmd;
use crate::memory_cmd::MemoryCmd;
use crate::proposals_cmd::ProposalsCmd;

/// Refuse `command` if it records what a person decided and a model started it.
pub(crate) fn refuse_person_decision(command: Option<&Command>) -> Result<(), String> {
    let started_by_a_model = std::env::var_os(AGENT_CHILD_ENV).is_some();
    match command.and_then(person_decision) {
        Some(decision) if started_by_a_model => Err(decision.refusal()),
        _ => Ok(()),
    }
}

/// The decision this command records, if it records one.
///
/// No group has a catch-all arm. A new subcommand will not build until somebody
/// says which kind it is.
fn person_decision(command: &Command) -> Option<PersonDecision> {
    let (group, word) = match command {
        Command::Context { cmd } => (
            "context",
            match cmd {
                ContextCmd::Keep { .. } => "keep",
                ContextCmd::Edit { .. } => "edit",
                ContextCmd::Amend { .. } => "amend",
                ContextCmd::Ignore { .. } => "ignore",
                ContextCmd::Promote { .. } => "promote",
                ContextCmd::Govern {
                    mode: None,
                    separation: None,
                    ..
                } => return None,
                ContextCmd::Govern { .. } => "govern",
                ContextCmd::Review { .. }
                | ContextCmd::List { .. }
                | ContextCmd::Validate { .. }
                | ContextCmd::Explain { .. }
                | ContextCmd::Propose { .. } => return None,
            },
        ),
        Command::Proposals { cmd } => (
            "proposals",
            match cmd {
                ProposalsCmd::Keep { .. } => "keep",
                ProposalsCmd::Edit { .. } => "edit",
                ProposalsCmd::Ignore { .. } => "ignore",
                ProposalsCmd::Retract { .. } => "retract",
                ProposalsCmd::List { .. } | ProposalsCmd::Refresh => return None,
            },
        ),
        Command::Memory { cmd } => (
            "memory",
            match cmd {
                MemoryCmd::Promote { .. } => "promote",
                MemoryCmd::Forget { .. } => "forget",
                MemoryCmd::Edit { .. } => "edit",
                MemoryCmd::Restore { .. } => "restore",
                MemoryCmd::Retire { .. } => "retire",
                MemoryCmd::Reaffirm { .. } => "reaffirm",
                MemoryCmd::List { .. }
                | MemoryCmd::Validate { .. }
                | MemoryCmd::Forgotten
                | MemoryCmd::Retired
                | MemoryCmd::Compact(_)
                | MemoryCmd::Index(_) => return None,
            },
        ),
        Command::Ingest(args) if args.refresh => ("ingest", "--refresh"),
        _ => return None,
    };
    Some(PersonDecision { group, word })
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use stella_tools::person_decisions::PERSON_DECISIONS;

    use super::*;

    /// The words each command needs before it will parse.
    fn arguments(decision: &PersonDecision) -> &'static [&'static str] {
        match (decision.group, decision.word) {
            ("context", "edit") => &["id", "--statement", "text"],
            ("context", "promote") => &["id", "--to", "advisory", "--reason", "why"],
            ("context", "govern") => &["team"],
            ("proposals" | "memory", "edit") => &["id", "text"],
            ("memory", "forget" | "retire" | "reaffirm") => &["id", "--reason", "why"],
            ("ingest", _) => &["AGENTS.md"],
            _ => &["id"],
        }
    }

    /// `bash` reads the table and the CLI reads the parsed command. A row the
    /// two disagree on is a command one of them lets through.
    #[test]
    fn every_listed_decision_is_the_command_the_cli_parses() {
        for decision in PERSON_DECISIONS {
            let words = ["stella", decision.group, decision.word];
            let argv = words.iter().chain(arguments(decision));
            let cli = crate::cli::Cli::try_parse_from(argv)
                .unwrap_or_else(|e| panic!("{decision:?}: {e}"));
            assert_eq!(
                cli.command.as_ref().and_then(person_decision),
                Some(*decision)
            );
        }
    }

    #[test]
    fn reading_and_ingesting_are_not_decisions() {
        for argv in [
            &["stella", "context", "review"][..],
            &["stella", "context", "govern"],
            &["stella", "proposals", "refresh"],
            &["stella", "memory", "validate"],
            &["stella", "ingest", "AGENTS.md"],
            &["stella", "version"],
        ] {
            let cli = crate::cli::Cli::try_parse_from(argv).unwrap();
            assert_eq!(cli.command.as_ref().and_then(person_decision), None);
        }
    }
}
