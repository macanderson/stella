//! The `stella` commands that record a person's decision.
//!
//! Each one writes an answer that a person is meant to give: keep this record,
//! let that one block tool calls, forget this memory. The ledgers name whoever
//! ran the command. If an agent ran it, they would name a person who had not
//! decided a thing.
//!
//! Two places refuse, and both read this table. The `bash` tool refuses before
//! the command starts. The CLI refuses when it finds [`AGENT_CHILD_ENV`]. That
//! also stops a script that calls `stella`, which no text scan can see.
//!
//! This is a fence and not a sandbox. An agent runs as the same user as the
//! person. It can write the same files, and a script can unset the variable.
//! The fence stops an agent from deciding by running the command.

/// Set in the environment of every command a model starts.
///
/// The CLI reads it to tell a person at a terminal from an agent in a shell.
/// Child processes inherit it, so a script's own `stella` call carries it too.
/// Being set is what counts. An empty value still marks an agent.
pub const AGENT_CHILD_ENV: &str = "STELLA_AGENT_CHILD";

/// Mark `command` as one a model started.
///
/// Call it after the environment is scrubbed, for the reason
/// [`crate::subprocess_env::inject_scratch_env`] gives.
pub fn mark_agent_child(command: &mut tokio::process::Command) {
    command.env(AGENT_CHILD_ENV, "1");
}

/// One command: `stella <group> <word>`.
///
/// `word` is a subcommand, or a flag when the flag is what makes the command a
/// decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersonDecision {
    pub group: &'static str,
    pub word: &'static str,
}

const fn row(group: &'static str, word: &'static str) -> PersonDecision {
    PersonDecision { group, word }
}

/// Every command that records a person's decision.
pub const PERSON_DECISIONS: &[PersonDecision] = &[
    row("context", "keep"),
    row("context", "edit"),
    row("context", "amend"),
    row("context", "ignore"),
    row("context", "promote"),
    row("context", "govern"),
    row("proposals", "keep"),
    row("proposals", "edit"),
    row("proposals", "ignore"),
    row("proposals", "retract"),
    row("memory", "promote"),
    row("memory", "forget"),
    row("memory", "edit"),
    row("memory", "restore"),
    row("memory", "retire"),
    row("memory", "reaffirm"),
    // It retires each record the file stopped stating.
    row("ingest", "--refresh"),
];

impl PersonDecision {
    /// Does this command only read when it is given no arguments?
    ///
    /// `stella context govern` prints the current governance. With a mode or a
    /// flag it changes it.
    #[must_use]
    pub fn reads_without_arguments(self) -> bool {
        self.word == "govern"
    }

    /// What an agent reads instead of the command's effect.
    pub fn refusal(self) -> String {
        format!(
            "`stella {} {}` records a person's decision, so an agent cannot run it. Tell the \
             user what you would decide and why, and give them the full command to run in \
             their own terminal.",
            self.group, self.word
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_command_is_listed_twice() {
        for (index, decision) in PERSON_DECISIONS.iter().enumerate() {
            assert!(
                !PERSON_DECISIONS[index + 1..].contains(decision),
                "{decision:?}"
            );
        }
    }

    /// The scrub removes credential-shaped names. Losing this one would turn
    /// the CLI's half of the fence off without a sound.
    #[test]
    fn the_scrub_keeps_the_marker() {
        assert!(!crate::subprocess_env::is_scrubbed_env_name(
            AGENT_CHILD_ENV.as_ref()
        ));
    }
}
