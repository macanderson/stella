//! The `gh` subcommands this plane has taken over, and the refusal that
//! names the tool to use instead.
//!
//! # Why a redirect rather than a ban
//!
//! `gh` stays open. An agent that needs `gh release list`, `gh api`, or
//! `gh repo view` still has it, and nothing here touches `git`. What is shut
//! is the small set of subcommands a tool in this module covers. Those are
//! the ones that write text with a footer on it to the forge. A description
//! sent through `gh pr create` carries whatever footer the model chose to
//! type. This plane exists to take that choice away.
//!
//! So the refusal is a redirect. It names the tool and the input to call it
//! with, and the call works on the retry. That shape counts for more than the
//! ban does.
//! A bare "not permitted" teaches a model that the tool is gone. What it does
//! next is climb the fence: `gh api` by hand, or a `curl`.
//!
//! # Gated on the slot
//!
//! Every check here waits on the forge being attached. A workspace with no
//! forge set up has no `pull_request` tool to point at. Refusing
//! `gh pr create` there would take something away and give nothing back. The
//! gate is the slot rather than a setting, so the two cannot disagree.
//!
//! # The limits of a text scan
//!
//! This reads the command text. That is the same limit [`crate::bash`]'s own
//! audit states about itself. So `eval "gh pr $verb"` walks straight past it,
//! as does an alias, or a script of some other name that calls `gh` inside.
//! The spellings that keep the word `gh` in the line are read, and
//! [`crate::command_words`] says which. It is a fence against the thing that
//! really happens: a model reaching for the command it knows. It holds
//! nothing in. What makes the footer sure is that the tools are the easier
//! path, and that is what the refusal text is for.

use super::ForgeSlots;
use crate::command_words;

/// One taken-over `gh` surface: the subcommand, and where it moved to.
struct Redirect {
    /// The `gh` subcommand, as its two words: `("pr", "create")`.
    verb: (&'static str, &'static str),
    /// The tool that does this now.
    tool: &'static str,
    /// The words after "Call `{tool}`".
    ///
    /// A backticked action is one enum value that tool accepts. Other fields
    /// sit outside that backtick. Ready is action `update` and
    /// `draft: false`. `watch_ci` has no action; it takes `branch`.
    call: &'static str,
    /// The writing tools sign what they send. `watch_ci` only reads.
    signs: bool,
}

/// Every `gh` subcommand a tool in this module covers.
///
/// `pr view`, `pr list`, `pr diff`, `issue list` and `issue view` are absent.
/// They read, they write no footer, and no tool here stands in for them.
/// `run watch` is absent for its own reason: `watch_ci` does not block, so it
/// cannot stand in for a command whose whole job is to block. Refusing it
/// would leave a real gap.
const REDIRECTS: &[Redirect] = &[
    Redirect {
        verb: ("pr", "create"),
        tool: "pull_request",
        call: "with action `create`",
        signs: true,
    },
    Redirect {
        verb: ("pr", "edit"),
        tool: "pull_request",
        call: "with action `update`",
        signs: true,
    },
    Redirect {
        verb: ("pr", "ready"),
        tool: "pull_request",
        call: "with action `update` and `draft: false`",
        signs: true,
    },
    Redirect {
        verb: ("pr", "close"),
        tool: "pull_request",
        call: "with action `close`",
        signs: true,
    },
    Redirect {
        verb: ("pr", "merge"),
        tool: "pull_request",
        call: "with action `merge` and `confirm: true`",
        signs: true,
    },
    Redirect {
        verb: ("pr", "comment"),
        tool: "pull_request",
        call: "with action `comment`",
        signs: true,
    },
    Redirect {
        verb: ("pr", "checks"),
        tool: "watch_ci",
        call: "with `branch` set to the pull request's head branch",
        signs: false,
    },
    Redirect {
        verb: ("issue", "create"),
        tool: "issue",
        call: "with action `create`",
        signs: true,
    },
    Redirect {
        verb: ("issue", "edit"),
        tool: "issue",
        call: "with action `update`",
        signs: true,
    },
    Redirect {
        verb: ("issue", "close"),
        tool: "issue",
        call: "with action `close`",
        signs: true,
    },
    Redirect {
        verb: ("issue", "comment"),
        tool: "issue",
        call: "with action `comment`",
        signs: true,
    },
];

/// Refuse a shell command that reaches a forge surface a tool now owns.
///
/// `None` means run it. The gate is the slot: one nobody filled has no tool
/// behind it, so the command is the only way in and stays open.
#[must_use]
pub fn forge_redirect(command: &str, slots: &ForgeSlots) -> Option<String> {
    let pull_requests = slots.has_forge();
    let issues = slots.has_tracker();
    if !pull_requests && !issues {
        return None;
    }
    for redirect in REDIRECTS {
        let attached = match redirect.verb.0 {
            "issue" => issues,
            _ => pull_requests,
        };
        if attached && mentions(command, redirect.verb) {
            return Some(refusal(redirect));
        }
    }
    None
}

/// The sentence a refused command gets back.
///
/// The `action` backtick holds one enum value. Parameters that are not the
/// action (`draft`, `confirm`, `branch`) are named beside it, in the shape
/// the tool's schema uses.
fn refusal(redirect: &Redirect) -> String {
    let because = if redirect.signs {
        ", which signs what it writes so the record says what produced it"
    } else {
        ""
    };
    format!(
        "`gh {} {}` is covered by the `{}` tool{because}. Call `{}` {} instead. The rest of \
         `gh` is open, and so is `git`.",
        redirect.verb.0, redirect.verb.1, redirect.tool, redirect.tool, redirect.call
    )
}

/// Does this command run `gh <group> <verb>` anywhere in it?
fn mentions(command: &str, (group, verb): (&str, &str)) -> bool {
    command_words::runs(command, "gh", |arguments| {
        command_words::subcommand(arguments, group)
            .and_then(|rest| command_words::subcommand(rest, verb))
            .is_some()
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::registry::Tool;

    /// Slots with both providers filled, so every redirect is armed.
    fn attached() -> ForgeSlots {
        struct Nothing;

        #[async_trait::async_trait]
        impl stella_protocol::issue::IssueProvider for Nothing {
            fn id(&self) -> &str {
                "nothing"
            }
            async fn list_open(
                &self,
                _limit: usize,
            ) -> Result<Vec<stella_protocol::issue::Issue>, stella_protocol::issue::IssueError>
            {
                Ok(Vec::new())
            }
            async fn file(
                &self,
                _draft: &stella_protocol::issue::IssueDraft,
            ) -> Result<stella_protocol::issue::IssueKey, stella_protocol::issue::IssueError>
            {
                unimplemented!("this fixture only fills the slot")
            }
            async fn close(
                &self,
                _key: &stella_protocol::issue::IssueKey,
                _receipt: &str,
                _state: &str,
            ) -> Result<(), stella_protocol::issue::IssueError> {
                Ok(())
            }
            async fn comment(
                &self,
                _key: &stella_protocol::issue::IssueKey,
                _body: &str,
            ) -> Result<stella_protocol::issue::CommentId, stella_protocol::issue::IssueError>
            {
                unimplemented!("this fixture only fills the slot")
            }
            async fn relabel(
                &self,
                _key: &stella_protocol::issue::IssueKey,
                _add: &[String],
                _remove: &[String],
            ) -> Result<(), stella_protocol::issue::IssueError> {
                Ok(())
            }
            async fn edit(
                &self,
                _key: &stella_protocol::issue::IssueKey,
                _title: Option<&str>,
                _body: Option<&str>,
            ) -> Result<(), stella_protocol::issue::IssueError> {
                Ok(())
            }
            async fn get(
                &self,
                _key: &stella_protocol::issue::IssueKey,
            ) -> Result<stella_protocol::issue::Issue, stella_protocol::issue::IssueError>
            {
                unimplemented!("this fixture only fills the slot")
            }
        }

        impl stella_protocol::pull_request::PullRequestProvider for Nothing {
            fn id(&self) -> &str {
                "nothing"
            }
            fn open(
                &self,
                _draft: &stella_protocol::pull_request::PullRequestDraft,
            ) -> Result<
                stella_protocol::pull_request::PullRequestKey,
                stella_protocol::pull_request::PullRequestError,
            > {
                unimplemented!("this fixture only fills the slot")
            }
            fn get(
                &self,
                _key: &stella_protocol::pull_request::PullRequestKey,
            ) -> Result<
                stella_protocol::pull_request::PullRequest,
                stella_protocol::pull_request::PullRequestError,
            > {
                unimplemented!("this fixture only fills the slot")
            }
            fn list_open(
                &self,
                _search: Option<&str>,
            ) -> Result<
                Vec<stella_protocol::pull_request::PullRequestSummary>,
                stella_protocol::pull_request::PullRequestError,
            > {
                Ok(Vec::new())
            }
            fn checks_for_ref(
                &self,
                _git_ref: &str,
            ) -> Result<
                Vec<stella_protocol::pull_request::Check>,
                stella_protocol::pull_request::PullRequestError,
            > {
                Ok(Vec::new())
            }
            fn required_checks(
                &self,
                _branch: &str,
            ) -> Result<Vec<String>, stella_protocol::pull_request::PullRequestError> {
                Ok(Vec::new())
            }
            fn recent_commits(
                &self,
                _branch: &str,
                _depth: usize,
            ) -> Result<Vec<String>, stella_protocol::pull_request::PullRequestError> {
                Ok(Vec::new())
            }
            fn mark_ready(
                &self,
                _key: &stella_protocol::pull_request::PullRequestKey,
            ) -> Result<(), stella_protocol::pull_request::PullRequestError> {
                Ok(())
            }
            fn add_label(
                &self,
                _key: &stella_protocol::pull_request::PullRequestKey,
                _label: &str,
            ) -> Result<(), stella_protocol::pull_request::PullRequestError> {
                Ok(())
            }
            fn merge(
                &self,
                _key: &stella_protocol::pull_request::PullRequestKey,
            ) -> Result<(), stella_protocol::pull_request::PullRequestError> {
                Ok(())
            }
            fn sync_with_base(
                &self,
                _key: &stella_protocol::pull_request::PullRequestKey,
            ) -> Result<(), stella_protocol::pull_request::PullRequestError> {
                Ok(())
            }
            fn rerun_failed_checks(
                &self,
                _key: &stella_protocol::pull_request::PullRequestKey,
            ) -> Result<(), stella_protocol::pull_request::PullRequestError> {
                Ok(())
            }
        }

        let slots = ForgeSlots::default();
        let nothing = Arc::new(Nothing);
        *slots.issues.write().unwrap() = Some(nothing.clone());
        *slots.pull_requests.write().unwrap() = Some(nothing);
        slots
    }

    /// A covered subcommand is turned back, and the refusal names the tool.
    #[test]
    fn a_covered_subcommand_names_the_tool_that_replaced_it() {
        let slots = attached();
        let refusal = forge_redirect("gh pr create --fill", &slots).expect("redirected");
        assert!(refusal.contains("pull_request"), "{refusal}");
        assert!(refusal.contains("create"), "{refusal}");

        let refusal = forge_redirect("gh issue comment 412 --body hi", &slots).expect("redirected");
        assert!(refusal.contains("`issue` tool"), "{refusal}");
    }

    /// Flags between `gh` and its subcommand do not hide it.
    #[test]
    fn a_repo_flag_does_not_slip_the_subcommand_past() {
        let slots = attached();
        assert!(forge_redirect("gh --repo o/r pr merge 31", &slots).is_some());
    }

    /// Reading is not writing, and the rest of `gh` stays open.
    ///
    /// This is the failure that makes a fence worse than no fence. An agent
    /// refused for `gh pr view` learns the whole command is gone. It then
    /// hand-rolls `gh api` calls, which nothing here checks.
    #[test]
    fn reads_and_everything_else_stay_open() {
        let slots = attached();
        for open in [
            "gh pr view 31",
            "gh pr list",
            "gh pr diff 31",
            "gh issue view 412",
            "gh issue list",
            "gh repo view",
            "gh release list",
            "gh run watch 9",
            "git push origin HEAD",
            "git commit -m 'gh pr create is what I would have run'",
        ] {
            assert_eq!(forge_redirect(open, &slots), None, "{open}");
        }
    }

    /// With nothing attached, nothing is refused.
    ///
    /// A workspace with no forge set up has no tool to point at. A refusal
    /// there would close the only way to do the thing.
    #[test]
    fn an_unattached_forge_refuses_nothing() {
        let slots = ForgeSlots::default();
        assert_eq!(forge_redirect("gh pr create --fill", &slots), None);
    }

    /// The word `gh` inside an argument is not a command.
    #[test]
    fn naming_the_command_is_not_running_it() {
        let slots = attached();
        assert_eq!(
            forge_redirect("echo gh pr create > /dev/null", &slots),
            None
        );
    }

    /// A pipeline's second command is checked too.
    #[test]
    fn a_command_after_a_separator_is_still_checked() {
        let slots = attached();
        assert!(forge_redirect("git push && gh pr create --fill", &slots).is_some());
    }

    /// A newline separates two commands, and the second one is checked.
    ///
    /// Scanning the whole text at once read `HEAD` as the word before `gh`,
    /// found it was not a separator, and let the call through. Two lines is
    /// how a model writes "push the branch, then open the pull request", so
    /// this was the common case rather than an exotic one.
    #[test]
    fn a_command_on_the_next_line_is_still_checked() {
        let slots = attached();
        assert!(
            forge_redirect("git push -u origin HEAD\ngh pr create --fill", &slots).is_some(),
            "a covered verb on the second line must still be refused"
        );
    }

    /// The line scan does not make a named command look like a run one.
    ///
    /// Each line is scanned from its own start, so the guard against
    /// `echo gh pr create` has to hold on every line, not only the first.
    #[test]
    fn naming_the_command_on_a_later_line_is_still_not_running_it() {
        let slots = attached();
        assert_eq!(
            forge_redirect("set -e\necho gh pr create > /dev/null", &slots),
            None
        );
    }

    /// Every spelling of the same command reaches the same answer.
    ///
    /// Each line below runs `gh pr create`. Matching the literal token `gh`
    /// at a command position caught the first one and none of the rest, so a
    /// model that had been refused once could reach the surface by adding a
    /// word. A redirect a wrapper word walks around redirects nothing.
    #[test]
    fn a_wrapped_or_pathed_command_is_still_the_command() {
        let slots = attached();
        for spelling in [
            "gh pr create --fill",
            "command gh pr create --fill",
            "builtin gh pr create --fill",
            "exec gh pr create --fill",
            "env gh pr create --fill",
            "env -i gh pr create --fill",
            "nohup gh pr create --fill",
            "sudo gh pr create --fill",
            "GH_TOKEN=x gh pr create --fill",
            "GH_TOKEN=x GH_HOST=github.com gh pr create --fill",
            "env GH_TOKEN=x gh pr create --fill",
            "/usr/bin/gh pr create --fill",
            "./gh pr create --fill",
            "command /usr/local/bin/gh pr create --fill",
            "url=$(gh pr create --fill)",
            "url=`gh pr create --fill`",
            "echo hi && command gh pr create --fill",
            "sudo -u user gh pr create --fill",
            "sudo --user=root gh pr create --fill",
            "nice -n 10 gh pr create --fill",
            "nice -n10 gh pr create --fill",
            "env -u FOO gh pr create --fill",
            "env -uFOO gh pr create --fill",
            "env -u FOO -u BAR gh pr create --fill",
            "doas -u root gh pr create --fill",
            "sudo -u user GH_TOKEN=x gh pr create --fill",
            // GNU env splits the `-S` string into words and runs them.
            "env -S 'gh pr create --fill'",
            "env --split-string 'gh pr create --fill'",
            // A bundled short flag is several flags. `-u` still takes the user.
            "sudo -Eu root gh pr create --fill",
            "sudo -iu user gh pr create --fill",
            "sudo -Hu user gh pr create --fill",
            "env -iu FOO gh pr create --fill",
        ] {
            assert!(
                forge_redirect(spelling, &slots).is_some(),
                "must be refused: {spelling}"
            );
        }
    }

    /// A wrapper word does not turn a mention into a run.
    ///
    /// The parse starts at `echo`, which is neither a wrapper nor an
    /// assignment, so the position is not a command start. Every line here
    /// stays open — the same answer `echo gh pr create` already got.
    #[test]
    fn a_wrapper_inside_an_argument_is_still_not_a_command() {
        let slots = attached();
        for open in [
            "echo command gh pr create",
            "echo env gh pr create",
            "echo /usr/bin/gh pr create",
            "git commit -m \"gh pr create\"",
            "echo GH_TOKEN=x gh pr create",
            // `-n` on sudo takes no value, so `echo` is the command and `gh`
            // is its argument.
            "sudo -n echo gh pr create",
            "echo -n gh pr create",
            // `command -v` prints the path of its argument. It does not run it.
            "command -v gh pr create",
        ] {
            assert_eq!(forge_redirect(open, &slots), None, "{open}");
        }
    }

    /// The three spellings whose flag takes a value still run `gh`.
    ///
    /// A backwards walk treated that value as a command word and stopped, so
    /// `sudo -u user gh pr create` was indistinguishable from `echo gh pr
    /// create` and the body went out unsigned.
    #[test]
    fn a_wrapper_flag_value_does_not_hide_the_command() {
        let slots = attached();
        for spelling in [
            "sudo -u user gh pr create --fill",
            "nice -n 10 gh pr merge 31",
            "env -u FOO gh issue comment 412 --body hi",
        ] {
            assert!(
                forge_redirect(spelling, &slots).is_some(),
                "must be refused: {spelling}"
            );
        }
    }

    /// Every refusal names an input the tool's schema accepts.
    ///
    /// Ready is action `update` with `draft: false`. Merge names `confirm`
    /// as its own field. `watch_ci` has no action; it takes `branch`.
    #[test]
    fn every_redirect_names_a_real_tool_input() {
        let slots = attached();
        let pr_actions = action_enum(&super::super::pr::PullRequestTool::new(attached()).schema());
        let issue_actions = action_enum(&super::super::issue::IssueTool::new(attached()).schema());
        let watch = super::super::watch::WatchCi::new(attached()).schema();
        assert!(
            watch.input_schema["properties"].get("action").is_none(),
            "watch_ci takes no action"
        );
        assert!(watch.input_schema["properties"].get("branch").is_some());

        for redirect in REDIRECTS {
            let command = format!("gh {} {}", redirect.verb.0, redirect.verb.1);
            let refusal = forge_redirect(&command, &slots).unwrap_or_else(|| {
                panic!("{command} must be refused");
            });
            match redirect.tool {
                "pull_request" => assert!(
                    pr_actions
                        .iter()
                        .any(|action| action == named_action(&refusal)),
                    "{command} names an action the tool does not have: {refusal}"
                ),
                "issue" => assert!(
                    issue_actions
                        .iter()
                        .any(|action| action == named_action(&refusal)),
                    "{command} names an action the tool does not have: {refusal}"
                ),
                "watch_ci" => {
                    assert!(refusal.contains("`branch`"), "{refusal}");
                    assert!(
                        !refusal.contains("with action"),
                        "watch_ci has no action: {refusal}"
                    );
                }
                other => panic!("unknown tool {other}"),
            }
        }

        let ready = forge_redirect("gh pr ready 31", &slots).expect("ready");
        assert_eq!(named_action(&ready), "update");
        assert!(ready.contains("`draft: false`"), "{ready}");

        let merge = forge_redirect("gh pr merge 31", &slots).expect("merge");
        assert_eq!(named_action(&merge), "merge");
        assert!(merge.contains("`confirm: true`"), "{merge}");
    }

    /// The enum values on a tool schema.
    fn action_enum(schema: &stella_protocol::tool::ToolSchema) -> Vec<String> {
        schema.input_schema["properties"]["action"]["enum"]
            .as_array()
            .expect("action enum")
            .iter()
            .map(|value| value.as_str().expect("action string").to_owned())
            .collect()
    }

    /// The single action value the refusal tells the model to pass.
    fn named_action(refusal: &str) -> &str {
        let marker = "with action `";
        let start = refusal
            .find(marker)
            .unwrap_or_else(|| panic!("no action in {refusal}"))
            + marker.len();
        let rest = &refusal[start..];
        let end = rest.find('`').expect("closing backtick");
        &rest[..end]
    }
}
