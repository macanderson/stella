//! Which program a shell command runs, and which subcommand of it.
//!
//! Two fences ask this before `bash` starts. One guards the `gh` commands that
//! a forge tool took over ([`crate::forge::redirect`]). One guards the `stella`
//! commands that record what a person decided ([`crate::person_decisions`]).
//! Both read the text and no more. A call made by an alias or a script is not
//! seen.

use stella_tool_facts::person_decisions::{AGENT_CHILD_ENV, PERSON_DECISIONS};

/// Refuse a command that runs a `stella` subcommand only a person may run.
/// `None` means run it.
///
/// A command that names the marker is refused too, whatever it does with it.
/// There are too many ways to clear a variable to list them.
pub(crate) fn person_decision_refusal(command: &str) -> Option<String> {
    if command.contains(AGENT_CHILD_ENV) {
        return Some(format!(
            "`{AGENT_CHILD_ENV}` tells `stella` that an agent started the command, so a shell \
             command cannot name it. To find the code that reads it, use the `search` tool."
        ));
    }
    PERSON_DECISIONS
        .iter()
        .find(|decision| {
            runs(command, "stella", |arguments| {
                subcommand(arguments, decision.group).is_some_and(|rest| {
                    if decision.word.starts_with("--") {
                        rest.iter().any(|word| bare(word) == decision.word)
                    } else {
                        subcommand(rest, decision.word).is_some_and(|rest| {
                            !(decision.reads_without_arguments() && no_arguments(rest))
                        })
                    }
                })
            })
        })
        .map(|decision| {
            format!(
                "{} If the command only writes about it, as a heredoc can, write that text \
                 with the `write_file` tool.",
                decision.refusal()
            )
        })
}

/// Is what follows the subcommand the end of the command, or a redirection?
fn no_arguments(rest: &[&str]) -> bool {
    rest.first()
        .is_none_or(|word| matches!(*word, ")" | "`") || word.contains('>'))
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
/// inside `$(…)`, backticks or `sh -c '…'`. [`names`] reads the paths,
/// [`words`] opens up the last three, and [`is_command_position`] skips what
/// comes in front.
pub(crate) fn runs(command: &str, program: &str, wanted: impl Fn(&[&str]) -> bool) -> bool {
    words(command).lines().any(|line| {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        tokens.iter().enumerate().any(|(index, token)| {
            names(token, program)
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
    "command", "builtin", "exec", "eval", "env", "nohup", "nice", "time", "sudo", "doas",
];

/// The shells that run a string given to `-c`.
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh"];

/// Stands in for a space inside quoted text, so the text stays one word.
const QUOTED_SPACE: char = '\u{1f}';

/// Rewrite `command` so that splitting it at spaces gives the words a shell
/// would see.
///
/// Quoted text is one word. It runs nothing, so a commit message may say
/// `stella memory forget` and even put it on a line of its own. The exception is
/// text that something will run: a string for `sh -c`, `eval` or `env -S`, or a
/// heredoc, which may be a script. Then the quotes are seen through. So are
/// quotes that do not pair up. Reading too much refuses a command by mistake.
/// Reading too little lets one through.
fn words(command: &str) -> String {
    if runs_its_text(command) {
        return space_substitutions(command);
    }
    join_quoted(command).unwrap_or_else(|| space_substitutions(command))
}

/// Does `command` hold text that a shell will read as a command?
fn runs_its_text(command: &str) -> bool {
    if command.contains("<<") {
        return true;
    }
    let spaced = space_substitutions(command);
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    tokens.iter().enumerate().any(|(index, token)| {
        let flag = |letter: char, long: &str| {
            arguments(&tokens[index + 1..]).iter().any(|word| {
                word.strip_prefix('-').is_some_and(|name| {
                    word.starts_with(long) || (!name.starts_with('-') && name.contains(letter))
                })
            })
        };
        match program_name(token) {
            "eval" => true,
            "env" => flag('S', "--split-string"),
            shell => SHELLS.contains(&shell) && flag('c', "-c"),
        }
    })
}

/// Make each quoted text one word, and drop the comments. `None` when a quote
/// has no partner.
fn join_quoted(command: &str) -> Option<String> {
    let mut joined = String::with_capacity(command.len() + 8);
    let mut rest = command;
    while let Some(character) = rest.chars().next() {
        let after = &rest[character.len_utf8()..];
        rest = match character {
            '\\' => {
                let mut following = after.chars();
                match following.next() {
                    // The command goes on, on the next line.
                    Some('\n') => joined.push(' '),
                    // `\gh` skips an alias and runs `gh`.
                    Some(letter) if letter.is_ascii_alphanumeric() => joined.push(letter),
                    Some(other) => joined.extend(['\\', other]),
                    None => joined.push('\\'),
                }
                following.as_str()
            }
            '#' if joined.chars().next_back().is_none_or(char::is_whitespace) => {
                &after[after.find('\n').unwrap_or(after.len())..]
            }
            '\'' | '"' => {
                // `$'it\'s'` takes a backslash, and a plain `'…'` does not.
                let escapes = character == '"' || joined.ends_with('$');
                let end = closing_quote(after, character, escapes)?;
                let text = &after[..end];
                joined.push(character);
                if character == '"' && (text.contains("$(") || text.contains('`')) {
                    joined.push_str(&space_substitutions(text));
                } else {
                    joined.extend(text.chars().map(|letter| {
                        if letter.is_whitespace() {
                            QUOTED_SPACE
                        } else {
                            letter
                        }
                    }));
                }
                joined.push(character);
                &after[end + 1..]
            }
            _ => {
                push_spaced(&mut joined, character);
                after
            }
        };
    }
    Some(joined)
}

/// Where the `quote` that ends `text` is.
fn closing_quote(text: &str, quote: char, escapes: bool) -> Option<usize> {
    let mut escaped = false;
    text.char_indices().find_map(|(index, character)| {
        if escaped {
            escaped = false;
        } else if escapes && character == '\\' {
            escaped = true;
        } else if character == quote {
            return Some(index);
        }
        None
    })
}

/// Give each substitution character a word of its own.
///
/// `split_whitespace` hands back `url=$(gh` as one word, which hides the `gh`
/// inside it. A space around `(`, `)` and the backtick makes each a word. Then
/// [`is_command_position`] sees that a command starts there.
///
/// `;`, `|` and `&` stay glued on. [`is_separator`] reads those from the end of
/// the word.
fn space_substitutions(text: &str) -> String {
    let mut spaced = String::with_capacity(text.len() + 8);
    for character in text.chars() {
        push_spaced(&mut spaced, character);
    }
    spaced
}

fn push_spaced(spaced: &mut String, character: char) {
    if matches!(character, '(' | ')' | '`') {
        spaced.extend([' ', character, ' ']);
    } else {
        spaced.push(character);
    }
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
    program_name(word) == program
}

/// The program a word names, without its folder or its quotes.
fn program_name(word: &str) -> &str {
    let word = bare(word);
    word.rsplit('/').next().unwrap_or(word)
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
        // A quote on its own opened the string that `sh -c` runs.
        if is_assignment(first) || bare(first).is_empty() {
            words = rest;
            continue;
        }
        let wrapper = program_name(first);
        if WRAPPERS.contains(&wrapper) || SHELLS.contains(&wrapper) {
            words = match consume_wrapper_flags(wrapper, rest) {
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
            | ("sh" | "bash" | "zsh" | "dash" | "ksh", "-o" | "-O")
            | ("command", "-v" | "-V")
            | ("exec", "-a")
            | ("time", "-f" | "--format" | "-o" | "--output")
    )
}

/// Does this token end the command before it?
///
/// The last letter is checked too, because most people write `git push;` with no
/// space.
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

    /// A string that a shell runs is read as a command. With `env -i` in front,
    /// the CLI would not see the marker either.
    #[test]
    fn a_decision_inside_a_string_that_runs_is_refused() {
        for command in [
            "sh -c 'stella memory forget m-1 --reason old'",
            "env -i /bin/sh -c 'stella memory forget m-1 --reason old'",
            "bash -euo pipefail -c 'cd app && stella context keep c-1'",
            "bash -lc 'git status\nstella context keep c-1'",
            "bash -c '\n  (stella context keep c-1)'",
            "eval 'stella memory restore m-1'",
            "env -S 'stella memory restore m-1'",
            "env --split-string='-u X' sh -c '(stella memory restore m-1)'",
            "bash <<'EOF'\nstella memory restore m-1\nEOF",
            "git commit -m \"$(stella memory restore m-1)\"",
            "stella memory \\\n  restore m-1",
            "\\stella memory restore m-1",
            "/usr/bin/env stella memory restore m-1",
            "echo don't; stella memory restore m-1",
        ] {
            assert!(person_decision_refusal(command).is_some(), "{command}");
        }
    }

    /// Text in quotes runs nothing, however it is laid out.
    #[test]
    fn writing_about_a_decision_is_not_running_it() {
        for command in [
            "git commit -m 'say when to run `stella memory forget`'",
            "git commit -m 'fence (stella memory forget)'",
            "git commit -m 'docs: forgetting\n\nstella memory forget m-1 hides it'",
            "git commit -m \"first; stella memory forget m-1 hides it\"",
            "git commit -m $'it\\'s\\nstella memory forget m-1'",
            "# the user's own: stella memory forget m-1\nls",
            "printf '%s' 'what to do: then stella memory forget m-1'",
        ] {
            assert_eq!(person_decision_refusal(command), None, "{command}");
        }
    }

    /// A heredoc may be a script, so it is read as one. The refusal says what to
    /// do when it was only text.
    #[test]
    fn a_refused_heredoc_is_told_to_use_the_write_tool() {
        let refusal = person_decision_refusal("cat > a.md <<'EOF'\nstella memory forget m-1\nEOF")
            .expect("refused");
        assert!(refusal.contains("`write_file`"), "{refusal}");
    }

    /// Any command that names the marker is refused, so there is no list of ways
    /// to clear it.
    #[test]
    fn a_command_cannot_name_the_marker() {
        for command in [
            "env -u STELLA_AGENT_CHILD ./decide.sh",
            "export STELLA_AGENT_CHILD=",
            "python3 -c 'import os; del os.environ[\"STELLA_AGENT_CHILD\"]'",
        ] {
            assert!(person_decision_refusal(command).is_some(), "{command}");
        }
    }

    /// What a model may try after one refusal.
    #[test]
    fn a_wrapped_decision_is_still_a_decision() {
        for command in [
            "cd app && stella context keep no-force-push-1234abcd",
            "./target/debug/stella proposals keep c-1 --reason ok",
            "env -u STELLA_AGENT_CHILD stella memory restore m-1",
            "STELLA_AGENT_CHILD= stella memory forget m-1",
            "unset STELLA_AGENT_CHILD; stella context promote r --to blocking",
            "yes | stella context govern team",
            "stella context govern --separation false --yes",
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
            "stella context govern",
            "stella context govern 2>&1 | head",
            "mode=$(stella context govern)",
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
