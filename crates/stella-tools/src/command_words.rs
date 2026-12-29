// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (c) 2026 Oxagen, Inc. Commercial licensing: licensing@oxagen.sh

//! Which program a shell command runs, and which subcommand of it.
//!
//! Two fences ask this before `bash` starts anything: the `gh` subcommands a
//! forge tool took over ([`crate::forge::redirect`]), and the `stella` commands
//! that record a person's decision ([`crate::person_decisions`]). It reads the
//! text, so it shares the limit both of them state: `eval`, an alias, or a
//! script that makes the call inside is not seen.

use stella_tool_facts::person_decisions::PERSON_DECISIONS;

/// Refuse a command that runs a `stella` subcommand only a person may run.
/// `None` means run it.
pub(crate) fn person_decision_refusal(command: &str) -> Option<String> {
    PERSON_DECISIONS
        .iter()
        .find(|decision| {
            runs(command, "stella", |arguments| {
                subcommand(arguments, decision.group).is_some_and(|rest| {
                    if decision.word.starts_with("--") {
                        rest.iter().any(|word| bare(word) == decision.word)
                    } else {
                        subcommand(rest, decision.word).is_some()
                    }
                })
            })
        })
        .map(|decision| decision.refusal())
}

/// Does `command` run `program` with arguments that satisfy `wanted`?
///
/// A newline is a command separator, so each line is scanned on its own.
/// Reading the whole text at once let the last word of one line stand as the
/// word before `gh` on the next, and a two-line script is what a model writes
/// when it pushes a branch and then opens the pull request for it.
///
/// It matches whole words rather than a substring. A path, a branch name or a
/// commit message that holds the words does not trip it. The program has to be
/// the command word: the start of the line, or straight after a separator.
/// `echo gh pr create` names the command and does not run it, and an agent
/// telling the driver what it plans must not be refused for saying the name
/// out loud.
///
/// Asking that of the literal token `gh` is what the first version did, and
/// six spellings ran straight past it: `command gh`, `env gh`, `sudo gh`,
/// `GH_TOKEN=x gh`, `/usr/bin/gh`, and `gh` opened inside `$(…)` or
/// backticks. Each one is the same command, so each one has to reach the same
/// answer. [`names`] settles the path spellings, [`space_substitutions`] the
/// substitutions, and [`is_command_position`] the wrappers and the
/// assignments.
pub(crate) fn runs(command: &str, program: &str, wanted: impl Fn(&[&str]) -> bool) -> bool {
    command.lines().any(|line| {
        let spaced = space_substitutions(line);
        let tokens: Vec<&str> = spaced.split_whitespace().collect();
        tokens.iter().enumerate().any(|(index, token)| {
            names(bare(token), program)
                && is_command_position(&tokens[..index])
                && wanted(arguments(&tokens[index + 1..]))
        })
    })
}

/// The words up to the next separator, so a second command's words cannot fill
/// out the first one's.
fn arguments<'a>(tokens: &'a [&'a str]) -> &'a [&'a str] {
    let end = tokens
        .iter()
        .position(|token| matches!(*token, "|" | "&&" | "||" | ";"))
        .unwrap_or(tokens.len());
    &tokens[..end]
}

/// Is `name` the subcommand these arguments give? Returns the words after it.
///
/// Flags may come first, with or without a value (`gh --repo o/r pr merge`).
/// This cannot know which flags take one, so the word after a flag may be
/// either its value or the subcommand, and `name` matches it there too.
pub(crate) fn subcommand<'a>(arguments: &'a [&'a str], name: &str) -> Option<&'a [&'a str]> {
    let mut may_be_a_value = false;
    for (index, token) in arguments.iter().enumerate() {
        if token.starts_with('-') {
            // `--repo=o/r` carries its value, so nothing follows it.
            may_be_a_value = !token.contains('=');
        } else if bare(token) == name {
            return Some(&arguments[index + 1..]);
        } else if may_be_a_value {
            may_be_a_value = false;
        } else {
            return None;
        }
    }
    None
}

/// Quoting that can be glued to a word without changing what it says.
const QUOTES: &[char] = &['\'', '"'];

/// The words that can precede a command without changing which one runs.
///
/// Each takes a command as its argument and runs it. `command` and `builtin`
/// are the two a shell offers for reaching past a function or an alias, which
/// is the form a model reaches for when it has been told not to call
/// something.
const WRAPPERS: &[&str] = &[
    "command", "builtin", "exec", "env", "nohup", "nice", "time", "sudo", "doas",
];

/// Give each substitution character a word of its own.
///
/// `split_whitespace` hands back `url=$(gh` as a single word, so nothing that
/// reads words could see the `gh` inside it. Spacing `(`, `)` and the backtick
/// out turns the opener into a token, and [`is_command_position`] already
/// treats an opener as the start of a command — which it is, since nothing can
/// precede the first word of a substitution.
///
/// The other separators are left glued on. `;`, `|` and `&` are settled by
/// [`is_separator`]'s trailing-character arm, which has to exist for the
/// spaced spellings anyway.
fn space_substitutions(line: &str) -> String {
    let mut spaced = String::with_capacity(line.len() + 8);
    for character in line.chars() {
        if matches!(character, '(' | ')' | '`') {
            spaced.push(' ');
            spaced.push(character);
            spaced.push(' ');
        } else {
            spaced.push(character);
        }
    }
    spaced
}

/// Peel the quoting off a word.
///
/// Quoting changes how a shell reads a word and not what the word says, so
/// `"gh" "pr" "create"` is the same command. It grants nothing on its own: a
/// quoted `gh` is the command word only where a bare one would be.
fn bare(token: &str) -> &str {
    token.trim_matches(QUOTES)
}

/// Does this word run `program`?
///
/// A path names the same binary. `/usr/bin/gh` and `./gh` skip `PATH` and run
/// exactly what `gh` would.
fn names(word: &str, program: &str) -> bool {
    word.rsplit('/').next() == Some(program)
}

/// Is the word after `prefix` the start of a command?
///
/// Parsing starts after the last separator and reads the way a shell does:
/// assignments, then a wrapper from [`WRAPPERS`] and the flags that belong to
/// it, repeated. Anything else means the word is an argument of some earlier
/// command, so `echo command gh pr create` stays open — the same answer
/// `echo gh pr create` gets.
///
/// A flag counts only when a wrapper owns it. `env -i gh` is one command. A
/// bare `--fill gh` is an argument of whatever ran `--fill`, and with no
/// wrapper in front of that flag the position is not a command start.
///
/// A flag that takes a value consumes it. `sudo -u user gh` runs `gh`; the
/// value `user` is not a command, and stopping on it would let the real
/// command through. A single-dash cluster is read letter by letter, so
/// `sudo -Eu root` is `-E` and then `-u root`. The same letter does not mean
/// the same thing on every wrapper — `nice -n` takes the adjustment and
/// `sudo -n` does not — so the value is claimed only for the pairs
/// [`flag_takes_value`] names. When the value would have to be the word under
/// test itself (`command -v gh` prints a path and does not run `gh`), this
/// returns false. `env -S` is not such a pair: GNU env splits that string
/// into the command and runs it, so `env -S 'gh pr create'` is refused.
fn is_command_position(prefix: &[&str]) -> bool {
    let start = prefix
        .iter()
        .rposition(|token| is_separator(token))
        .map_or(0, |index| index + 1);
    let mut words = &prefix[start..];
    while let Some((first, rest)) = words.split_first() {
        if is_assignment(first) {
            words = rest;
            continue;
        }
        if WRAPPERS.contains(first) {
            words = match consume_wrapper_flags(first, rest) {
                Some(remaining) => remaining,
                None => return false,
            };
            continue;
        }
        return false;
    }
    true
}

/// Drop the flags of `wrapper` from the front of `words`.
///
/// `None` means a flag still needs a value and the next word is the one
/// under test, so that word is the value and not the command.
fn consume_wrapper_flags<'a>(wrapper: &str, mut words: &'a [&'a str]) -> Option<&'a [&'a str]> {
    while let Some((token, rest)) = words.split_first() {
        if *token == "--" {
            return Some(rest);
        }
        if !token.starts_with('-') {
            return Some(words);
        }
        if takes_separate_value(wrapper, token) {
            if rest.is_empty() {
                return None;
            }
            words = &rest[1..];
        } else {
            words = rest;
        }
    }
    Some(words)
}

/// Does `token` take its value from the next word?
///
/// `--user=root` and `-n10` already carry the value. A single-dash cluster
/// is walked letter by letter: a value-taking letter that is last takes the
/// next word (`-Eu root`), and one with characters after it takes those
/// (`-uuser`, `-n10`).
fn takes_separate_value(wrapper: &str, token: &str) -> bool {
    if token.contains('=') || !token.starts_with('-') {
        return false;
    }
    if token.starts_with("--") {
        return flag_takes_value(wrapper, token);
    }
    let mut takes_next = false;
    for letter in token.chars().skip(1) {
        if takes_next {
            return false;
        }
        takes_next = letter_takes_value(wrapper, letter);
    }
    takes_next
}

/// Whether one letter of a single-dash cluster consumes a value.
fn letter_takes_value(wrapper: &str, letter: char) -> bool {
    if !letter.is_ascii() {
        return false;
    }
    let bytes = [b'-', letter as u8];
    let Ok(flag) = std::str::from_utf8(&bytes) else {
        return false;
    };
    flag_takes_value(wrapper, flag)
}

/// Does this wrapper's flag consume the next word?
///
/// Only the pairs that do are listed. A flag absent here is a switch:
/// `sudo -n echo` runs `echo`, and treating `-n` as owning `echo` would
/// call whatever follows the command. `env -S` and `--split-string` are
/// absent because the string is the command GNU env runs, not a value to
/// skip.
fn flag_takes_value(wrapper: &str, flag: &str) -> bool {
    matches!(
        (wrapper, flag),
        ("sudo" | "doas", "-u" | "--user")
            | (
                "sudo",
                "-g" | "--group"
                    | "-h"
                    | "--host"
                    | "-p"
                    | "--prompt"
                    | "-C"
                    | "--close-from"
                    | "-D"
                    | "--chdir"
                    | "-T"
                    | "--command-timeout"
                    | "-r"
                    | "--role"
                    | "-t"
                    | "--type"
                    | "-U"
                    | "--other-user"
            )
            | ("nice", "-n" | "--adjustment")
            | ("env", "-u" | "--unset" | "-C" | "--chdir")
            | ("command", "-v" | "-V")
            | ("exec", "-a")
            | ("time", "-f" | "--format" | "-o" | "--output")
    )
}

/// Does this token end the command before it?
///
/// The trailing-character arm is what catches a separator written without a
/// space, which is the common spelling: `git push;` and `git push &&`. It
/// accepts a false positive in return — a word that genuinely ends in `;`,
/// `|` or `&` reads as a separator, so `echo hi; gh pr create` and the
/// unlikely `echo 'hi&' gh pr create` reach the same answer. Both directions
/// were considered and this one is the safe one: the cost is a refusal with a
/// tool named in it, and the other cost is a redirect walked around.
fn is_separator(token: &str) -> bool {
    matches!(
        token,
        "|" | "&&" | "||" | "&" | ";" | "(" | "`" | "{" | "!" | "then" | "else" | "do"
    ) || token.ends_with([';', '|', '&'])
}

/// Is this `NAME=value`, the assignment a command may carry in front of it?
fn is_assignment(token: &str) -> bool {
    let Some((name, _)) = token.split_once('=') else {
        return false;
    };
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_person_decision_is_refused_by_name() {
        for decision in PERSON_DECISIONS {
            let command = format!("stella {} {} some-id", decision.group, decision.word);
            let refusal = person_decision_refusal(&command).expect("refused");
            assert!(
                refusal.contains(&format!("stella {} {}", decision.group, decision.word)),
                "{refusal}"
            );
        }
    }

    /// The wrappers a model reaches for after one refusal, and the one that
    /// removes the marker the CLI would have caught it by.
    #[test]
    fn a_wrapped_decision_is_still_a_decision() {
        for command in [
            "cd app && stella context keep no-force-push-1234abcd",
            "./target/debug/stella proposals keep c-1 --reason ok",
            "env -u STELLA_AGENT_CHILD stella memory restore m-1",
            "STELLA_AGENT_CHILD= stella memory forget m-1",
            "unset STELLA_AGENT_CHILD; stella context promote r --to blocking",
            "yes | stella context govern team",
            "stella --model some/model context keep c-1",
            "out=$(stella context ignore c-1)",
            "stella ingest AGENTS.md --refresh",
        ] {
            assert!(person_decision_refusal(command).is_some(), "{command}");
        }
    }

    /// Reading what is pending is how an agent finds out what to ask.
    #[test]
    fn reads_and_other_commands_stay_open() {
        for command in [
            "stella context review",
            "stella context list --format json",
            "stella context validate",
            "stella context explain no-force-push",
            "stella proposals list --all",
            "stella memory list",
            "stella memory validate",
            "stella ingest AGENTS.md",
            "stella run 'context keep is what the user should run'",
            "echo stella context keep c-1",
            "git commit -m 'document stella context keep'",
            "rg 'stella context keep' docs",
        ] {
            assert_eq!(person_decision_refusal(command), None, "{command}");
        }
    }
}
