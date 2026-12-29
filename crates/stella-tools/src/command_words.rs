//! Which program a shell command runs, and which subcommand of it.
//!
//! Two fences ask this before `bash` starts. One guards the `gh` commands that
//! a forge tool took over ([`crate::forge::redirect`]). One guards the `stella`
//! commands that record what a person decided ([`crate::person_decisions`]).
//! Both read the text and no more. A call made by `eval`, an alias or a script
//! is not seen.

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
/// A new line starts a new command, so each line is read on its own. The last
/// word of one line is not in front of `gh` on the next.
///
/// It matches whole words. A path, a branch name or a commit message that holds
/// the words does not trip it. The program has to be the word that runs: first
/// on the line, or right after a separator. `echo gh pr create` says the name
/// and does not run it. An agent may say what it plans to do.
///
/// One command has many spellings, and each has to get the same answer:
/// `command gh`, `env gh`, `sudo gh`, `GH_TOKEN=x gh`, `/usr/bin/gh`, and `gh`
/// inside `$(…)` or backticks. [`names`] reads the paths,
/// [`space_substitutions`] opens up the last two, and [`is_command_position`]
/// skips what comes in front.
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
/// This cannot know which flags take one. The word after a flag may be its value
/// or the subcommand, so `name` can match it there too.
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
/// Each one takes a command and runs it. `command` and `builtin` skip a function
/// or an alias. A model tries them when it has been told not to call
/// something.
const WRAPPERS: &[&str] = &[
    "command", "builtin", "exec", "env", "nohup", "nice", "time", "sudo", "doas",
];

/// Give each substitution character a word of its own.
///
/// `split_whitespace` hands back `url=$(gh` as one word, which hides the `gh`
/// inside it. A space around `(`, `)` and the backtick makes each a word. Then
/// [`is_command_position`] sees that a command starts there.
///
/// `;`, `|` and `&` stay glued on. [`is_separator`] reads those from the end of
/// the word.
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
/// Quotes do not change what the word says, so `"gh" "pr" "create"` is the same
/// command. A quoted `gh` runs only where a bare one would.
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
/// This starts after the last separator and reads as a shell does. First come
/// assignments. Then comes a wrapper from [`WRAPPERS`] with its flags, and there
/// may be more than one. If anything else is there, the word belongs to an
/// earlier command. So `echo command gh pr create` stays open, as
/// `echo gh pr create` does.
///
/// A flag counts only when a wrapper owns it. `env -i gh` is one command. A bare
/// `--fill gh` belongs to whatever ran `--fill`.
///
/// Some flags take a value. `sudo -u user gh` runs `gh`, and `user` is just a
/// value. Short flags can be joined, so `sudo -Eu root` is `-E` and then
/// `-u root`. One letter can mean two things: `nice -n` takes a value and
/// `sudo -n` does not. [`flag_takes_value`] lists the pairs that do. If the word
/// under test would be the value, this returns false: `command -v gh` prints a
/// path and does not run `gh`. `env -S` is not on the list. It runs the string
/// it is given, so `env -S 'gh pr create'` is refused.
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
/// `None` means the last flag still needs a value. The word under test is that
/// value, so it does not run.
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
/// `--user=root` and `-n10` hold their own value. Joined short flags are read
/// one letter at a time. A letter that takes a value and comes last takes the
/// next word (`-Eu root`). If more text follows it, that text is the value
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

/// Does this short flag take a value?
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

/// Does this wrapper's flag take the next word?
///
/// Only the pairs that do are listed. Any other flag stands alone, so
/// `sudo -n echo` runs `echo`. `env -S` and `--split-string` are left out
/// because the string they take is the command that runs.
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
/// The last letter is checked too, because most people write `git push;` with no
/// space. A quoted word can end in `;`, `|` or `&` as well, so
/// `echo 'hi&' gh pr create` is refused by mistake. That is the safe way to be
/// wrong. The refusal names the tool to use, and a miss would let the command
/// through.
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

    /// What a model may try after one refusal. One of them takes away the marker
    /// that the CLI looks for.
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
