# CLAUDE.md

@AGENTS.md

## Local execution

Mac set this on 2026-09-26 for every repository on this machine. Local builds, test runs, dev servers, and git hooks ran the laptop out of memory and killed agent runs partway through, and every killed run costs money. CI is the only place code is built or checked, and the only place the full test suite runs. Mac amended this on 2026-10-05: an agent may run the tests of a package it changed, one package at a time, with at most two test workers.

- Do not run the gate, a build, a typecheck, a lint, or the full test suite. Push the branch and read the CI result. Read a failed job with `gh run view --job <id> --log-failed`.
- Before you push, you may run the tests of a package you changed. Run one package at a time, with at most two test workers, and never with coverage or watch mode. In a Node package, run `pnpm --filter <package> exec vitest run --maxWorkers=2`. In a Rust crate, run `cargo test -p <crate> -j 2 -- --test-threads=2`. Never start tests through `pnpm test`, `turbo`, or the repository root, because those run every package at once.
- Do not start a dev server: no `next dev`, `next start`, `pnpm dev`, a server under `cargo run`, or anything else that listens on a port.
- Do not start Docker or Colima, and do not run anything that needs them.
- Do not run Biome in any form.
- Git hooks are off on this machine. `LEFTHOOK=0` and `HUSKY=0` are set for every shell and every Claude Code session. Do not reinstall a hook, turn one back on, or run a hook's commands by hand.
- Code generators and small integrity scripts that only read and write files are allowed, such as regenerating a checksum, a schema index, or a message catalogue.
- Put this rule, word for word, in the prompt of every subagent you start.

## Replies to PR feedback

Mac set this on 2026-09-28 for every repository and every PR, labelled or not. Each feedback comment an agent fixes gets two replies from that agent, with no exceptions.

- **Reply with the fix branch before the first edit.** Create the branch that will carry the fix, then reply to the feedback comment with the branch name. Post this reply before you change any file for that comment.
- **Reply with the commit SHA once the fix is done.** After the fix is committed and pushed, post a second reply to the same comment with the commit SHA.
- **Give every comment its own two replies.** One reply answers one feedback comment. When one branch or one commit fixes several comments, each comment still gets both replies.
- **Reply where the comment lives.** Answer a review thread inline, on the comment itself (`gh api repos/<owner>/<repo>/pulls/<n>/comments/<id>/replies`). A finding in a review body or a top-level comment has no thread, so answer it with two PR comments that each quote it.
- **Mark both replies.** A watcher starts each reply with `<!-- pr-watch -->`, as it does every comment it posts.

Agents chose these details on 2026-09-28, and Mac has not ruled on them. Cut the fix branch from the PR's head branch. One fix branch may carry several comments. Merge the fix branch into the PR's head branch before the second reply, so the SHA in that reply is a commit on the PR branch. A fix-branch reply with no commit-SHA reply after it marks unfinished work, and the next watcher picks it up.

## Agent-monitored pull requests

Mac set this on 2026-09-26 for every repository. The `agent-monitored-pr` label marks a PR that an agent watches until it merges or closes. A labelled PR comes before other work, and its fixes run in parallel wherever that is safe.

- **Label every PR an agent opens.** Pass `--label agent-monitored-pr` to `gh pr create`. If the repository has no such label, create it first: `gh label create agent-monitored-pr --color fd0880 --description "Agent polls every 60 seconds fixes CI, comments, conflicts."`
- **Poll the PR every 60 seconds.** Each poll reads the PR's state, its mergeability, and the checks on the head commit. It reads every review thread that still needs a reply: one with no inline reply after the reviewer's last comment, or one whose fix-branch reply has no commit-SHA reply after it. `gh pr view --json` does not return review threads, so read them with `gh api graphql` (`pullRequest.reviewThreads`). It also reads review bodies and top-level comments, because a finding there has no thread. Answer each finding there as Replies to PR feedback sets out, with PR comments that quote it, and record the id of the comment you answered. Start every comment a watcher posts with `<!-- pr-watch -->`. Skip comments that start with that marker or with `<!-- pr-claim -->`, so a watcher does not answer its own comments.
- **Review to the P0 and P1 gate.** Mac set this on 2026-12-10 for every pull request. It replaces the Codex review gate of 2026-11-06, because repeat reviews spent too many credits on low-value fixes. Do not merge a pull request that has not had at least one completed review pass. A pass is one reviewer's code and security review of the pull request, and each finding's severity is the P0 to P3 label that reviewer gives it. Count the reviews Oxagen runs automatically, and request a pass only when none has run on the pull request. Ask for no pass beyond the ones this rule requires. Fix every finding from every pass, at every severity. If a pass found a P0 or P1, get another pass after the fixes, and repeat until a pass finds no P0 or P1. Then run no further review, and fix what that last pass found without asking for another. Those fixes go unreviewed by design, and so does a merge of the base branch that needed no conflict resolution. Any other change pushed after the last pass needs a new pass. File no residue issue. A fix that needs Mac's decision, a credential, or real spend holds the PR unmerged. Merge once the latest pass found no P0 or P1, every finding is fixed, CI passes on the head commit, and the branch has no conflict. A fixed finding in a review thread has its thread resolved. A fixed finding in a review body or a top-level comment has no thread, so it is answered with a PR comment that quotes it. Right before the merge, read the head sha, the review threads, the review bodies, and the top-level comments again. A finding posted since the last read holds the merge until it is fixed. Merge with `gh pr merge --match-head-commit <sha>`, so GitHub refuses the merge when the head moved after that read.
- **Let the review gate govern review findings.** The gate decides when the PR merges, in place of any repository rule on review rounds or passes. A defect you notice yourself still follows fix over file.
- **Clear conflicts and CI failures as they appear.** When the PR conflicts, merge the base branch in, resolve it, and push. When a job fails, read its failing step with `gh run view --job <id> --log-failed`, fix it, and push without waiting for the rest of the run.
- **Dispatch subagents.** Give each independent fix its own subagent when no two fixes touch the same file. Stay active until the PR merges or closes.
- **Search for the label every 60 seconds.** A session that watches PRs runs `gh search prs --owner macanderson --owner oxageninc --label agent-monitored-pr --state open --limit 1000` every 60 seconds. Mac's repositories can sit under either owner, and a search of one owner misses the other's PRs. Without `--limit`, gh returns 30 results, and GitHub search returns at most 1000. The session takes each labelled PR that no live claim holds.
- **Claim a PR before the first write.** A PR has one writer. Two writers on one branch restart each other's CI and reject each other's pushes. To claim, post a PR comment whose first line is `<!-- pr-claim --> <login> <session-word> <runtime> <session name>`, then read the PR's comments again. The session word is one word that names your session, such as a job id. A claim holds for 90 minutes after it is posted. The oldest claim that still holds owns the PR. If that claim is not yours, delete your comment and message the owner instead of pushing. Before your claim lapses, post a new one and delete the old one. Delete your claim when you stop watching the PR. Agents chose this claim on 2026-09-26 to answer review findings, in the format of stella's `scripts/pr-claim.sh`, and Mac has not ruled on it. In this repository, take the claim with `scripts/pr-claim.sh claim <PR>`, then read the comments again.

## Hard rules for every session

- **The bar is reference-grade Rust, and there is no second bar.** This
  repository is trying to be the best-engineered open-source agent in the
  world and the implementation other people cite when they argue about
  correctness. So when two designs both work, ship the one that is still
  correct in five years under a different maintainer, a different provider,
  and a model that does not exist yet — never the one that is faster to write
  today. Concretely:
  - **Match the best Rust in the world, not just the nearest file.**
    AGENTS.md's "match the neighborhood" is the floor, not the ceiling. For
    anything non-obvious, find the canonical crate that already solved your
    shape (`tokio`, `serde`, `rust-analyzer`, `cargo`, `ripgrep`) and follow
    its structure; name the exemplar in the PR description so the choice is
    reviewable instead of personal taste.

    **A local convention that contradicts mainstream Rust is a bug in the
    convention.** Fix the rule, not the code that was already right. A rule
    here banned `foo.rs` beside `foo/` — the layout Rust 2018 introduced and
    the one this workspace uses everywhere — and prescribed the pre-2018
    `mod.rs` instead. It survived because nobody measured it against the tree:
    the banned form outnumbered the prescribed one by more than two hundred to
    one, and a session spent a PR "repairing" a file that was already correct.
    Before enforcing a house rule, check what the codebase actually does and
    what the wider ecosystem does; if all three disagree, say so out loud
    rather than making the code match the weakest of them.
  - **An expedient is a defect, not a tradeoff.** An `#[allow]` with no
    comment saying why the lint is wrong *here*, an `unwrap` on runtime data,
    a widened `deny.toml` allow-list or a raised `scripts/file-size-baseline.txt`
    ceiling to turn a gate green, a `TODO` standing in for the actual design —
    each one is a bug against the PR that introduced it. If the correct fix is
    bigger than the session, file the issue (rule below) and **say so out loud
    in your final message**. Shipping the shortcut quietly is the one
    unrecoverable move.
  - **Correctness is demonstrated or it is not claimed.** A witness test, a
    property, a golden diff someone actually read — a sentence in a PR
    description is not evidence. This repo refuses to call a task done
    without proof — and it holds a plugin's self-reported evidence to no less
    a standard: state which check ran and what it found, the same discipline
    this rule asks of a PR description. (See AGENTS.md's opening and
    `doc:pipeline-as-plugins` on why "the check ran" used to mean two
    different things depending on the path, and no longer does: the
    built-in staged pipeline that once ran the check itself is deleted from
    this workspace (#3865), so host-run verification no longer exists here
    at all. The only path left is an installed verification plugin's
    self-reported evidence (`plugins/stella-witness` is the open reference
    one shipped here; Oxagen's Vera is the paid superset built on it),
    which Stella evaluates against the plugin's declared rule and never
    re-runs or re-checks. Neither relaxes this rule: it is about how *this
    repository* reviews *its own* changes.)
  - **Measure honestly, especially when it costs us.** A benchmark number that
    flatters Stella because of a measurement artifact is worse than a loss:
    it spends the exact reputation the project exists to build. Compare like
    for like, name and exclude operational aborts explicitly, and report the
    unflattering number when it is the true one.
  - **The agent-systems architecture is the crown.** The agent loop, the
    staged pipeline, the context plane, and the port boundaries get more
    scrutiny than anything else in the tree. Determinism, replayability, and
    "ports, not direct dependencies" are not negotiable there for any deadline.
  - **"Now" vs. "right" is the maintainer's call, not yours.** When you truly
    cannot have both, state which one you are giving up and why, and let a
    human choose. Deciding it silently is how a reference implementation
    stops being one.
- **Every factual claim ships with the evidence that establishes it, or it is
  not made.** This is the general rule the bench rule below is one instance of,
  and it governs everything you say to a human: what a build contains, when a
  commit landed, why a run behaved as it did, whether a fix is present, what a
  test proves. State the claim, name the command or file and line that shows
  it, and — this is the half that gets skipped — **check that the evidence can
  actually distinguish the claim from its opposite.** Evidence consistent with
  both answers is not evidence; it is a coincidence you found agreeable.
  - **An inference is not an observation, and must be labelled.** "The JSON
    shows X, so the build predates Y" is a chain with a premise in it. Say
    which link you verified and which you assumed, every time.
  - **A commit message is a claim, not a fact.** So is a doc page, a code
    comment, a PR description, and anything this file says. On 2026-08-09 a
    session read "#2531 made `flip_achieved` tri-state" in a commit body and
    reported the fix as present; the field was still `pub flip_achieved: bool`
    in `verify.rs`, and the two signals it cited to date a benchmark run were
    both present on *either* side of that commit. The conclusion was
    unfalsifiable by the evidence offered and stated as fact anyway. Read the
    code the claim is about.
  - **"I do not know" is a complete answer** and is always cheaper than the
    alternative. When the evidence runs out, say where it ran out and what
    would settle it. Guessing confidently at a question a human asked because
    they already suspected the answer is the single fastest way to become
    worthless to them.
- **A bench conclusion comes from the trace, never from a surface signal.**
  The measurement machinery is younger than the thing it measures, and its
  summary layer is a set of projections that each have their own bugs. On
  2026-08-07 every surface reading was wrong, in a different direction each
  time: a 5/5 → 3/5 "regression" was a flaky task that also fails on the old
  binary; a trial showing `✗ failed` had scored reward 1.0 (the verdict cell is
  either/or, so it *hides* the exception when a task passes); a
  `WITNESS CONFIRMED` was a false proof off a `ModuleNotFoundError`; and "no
  witness authored" had three stacked structural causes, each concealed by the
  one above it. So:
  - **Open `stella-events.jsonl` before claiming anything.** It is ground
    truth; the UI and `result.json` are projections of it. Census
    `(role, model)` from `step_usage` before believing a claim about which
    model ran; join `tool_start` → `tool_result` for real tool wall clock;
    read the **full** `proof` reason strings; they are truncated everywhere
    else, and the truncated half usually carries the reason.
  - **Run the cheap control before any bisect.** Re-run the failing task alone
    on the *old* SUT. One trial either establishes the regression or ends the
    investigation — and it is how the 11-commit bisect above got cancelled.
  - **A five-task solve rate cannot resolve anything smaller than a
    catastrophe.** Treat it as a guardrail; the mechanism metrics are the
    measurement. Comparisons need repeats per task, and any two runs differing
    by more than one commit are confounded and must be reported as such.
- **Write the thing; do not announce that you are writing it.** Content-free
  prose is a defect in this repository, in exactly the way an unexplained
  `#[allow]` is, and it is fixed the moment you see it — not filed, not
  deferred, not left because the file you opened was about something else.
  **If you touch a file, you own its prose and its comments.** A doc comment,
  a module header, a shell script's banner and a `.md` page are all text a
  human reads, and they are held to one bar.
  - **The full rules are `doc:prose-guidelines`**, written in plain English
    with before/after examples and no dependency on this repository, so it
    can be copied into any codebase. Read it once; the summary below is the
    part a session needs in view.
  - **The test is deletion.** Cut the clause. If the reader lost nothing, it
    was carrying nothing, and it goes. `Two things stated rather than
    hidden:` is the specimen this rule is named for — strip it and every
    sentence after it still says what it said.
  - **What goes:** announcing a list instead of writing it (`Two things
    follow`, `Both halves matter`, `Three reasons to know`); telling the
    reader which item to care about instead of putting it first (`the part
    that matters`, `and the second is the hard one`); prose about the prose
    (`stated rather than hidden`, `worth naming`); the `X, not Y` tail where
    `Y` is a foil nobody proposed (`, not decoration`); tired metaphor
    standing in for the plain word (`load-bearing` → *required*, `belt and
    braces` → *checked twice*); the filler adverb that sounds like a reason
    and is not (`deliberately` → the reason, or nothing); and an issue number
    standing in for an explanation (`See #1234.` → what it decided, with the
    number beside it).
  - **A count or a line number in prose is a promise to update it, and
    nobody does.** Point at the list (*the entries in `token::ALL`*) rather
    than counting it, and cite code by symbol — `fleet.rs`'s `dispatch` —
    never by a pinned line number, which is wrong the moment anyone inserts a
    line above it and reports nothing. `make line-citations` holds the second
    half
    (`scripts/check-line-citations.py`, a down-only ratchet); the first is a
    review question, and #4392 is where the counts that had already drifted
    were repaired.
  - **Enforced by `make prose`** (`scripts/check-prose.py`), a down-only
    ratchet over `scripts/prose-baseline.txt`, kept per (file, pattern) so a
    file cannot pay for new prose of one kind by deleting prose of another.
    `make prose-report` names every remaining line and what to write instead.
    `make prose-update` refuses to raise a count or add a pair, so a red gate
    is cleared by deleting the prose. The baseline records debt older than
    the guard, it is meant to reach empty, and adding a line to it is the
    expedient this file forbids. Each of the three ratchets — the counts,
    the reading grade, and the header density below — judges your change
    and not the whole tree, the way `check-file-size.sh` does. A number
    fails only when it is over its own ceiling *and* over the same value in
    the base tree, so drift you inherited is named in the run and does not
    fail you. `--absolute` skips the base tree, which is what the
    after-merge check runs; a base that does not resolve makes the check
    strict again. Adding a *pattern* is the one exception, and
    it has its own door: `make prose-adopt PATTERN=<name>` records that
    pattern's pre-existing hits, once, and refuses to touch any other
    pattern's numbers. A backticked span or a fenced block is exempt: naming
    a banned construction in order to ban it is a citation. A file that
    **moves** takes its entry with it: `--update` asks git what was renamed
    and carries each one to the new path before applying the same `min`, so a
    move can still only lower a count. Stage the move (`git mv`) or git
    reports a delete beside an untracked file and there is nothing to follow.

    A **split** carries too, and git can never name that one: the source file
    is still there, so git reports a modify beside an add and pairs nothing.
    The plain check pairs them itself. A new file whose prose lines mostly
    came out of a file the same change shrank is judged against that file's
    numbers in the base tree, not against the new-file ceiling. So the `mod`
    hierarchy AGENTS.md prescribes for a crowded file costs no rewrite of the
    comments it carries. Stage the new file, and note that prose written
    during the split is still new prose: it sits in neither line set, so it
    lowers the share and is judged as new past the threshold.

    **`--update` writes that carry down, and has to.** Forgiving it at check
    time alone left the entry out of the baseline, and `--absolute` skips the
    base tree by design — so the post-merge canary held the carried sentences
    to the new-file ceiling and reddened `main` on prose nobody wrote
    (`#6408`). Run `make prose-update` when you split a file. A source with no
    entry of its own passes nothing on, because it has no allowance to give.

    **`make prose-update` carries; `make prose-retighten` reclaims.** All
    three ratchets take that split. `--update` writes only the entries a move
    re-based — or, for the count and grade, a file split — and leaves every
    other number where it stands, so a
    branch cannot lower the ceiling of a file it never opened. Reclaiming the slack
    a rewrite earns is a pass of its own, and a PR of its own — safe exactly
    when nothing is blocked on it. An unconditional reclaim wrote `AGENTS.md`
    a lower grade ceiling from a branch whose diff did not contain that file,
    and the merge commit then failed on three sentences its author never
    opened (`#6274`).
  - **The same command holds density**, over
    `scripts/prose-density-baseline.txt`: the mean length of every crate's
    leading `//!` blocks, ratcheted down only. A count of banned phrases
    cannot see a forty-line header of unobjectionable sentences, which is
    what #4392 actually measured. Mean header length rather than comment
    share, because a pure-function crate should be comment-heavy and share
    cannot tell that from an essay. A crate with no entry is held to 12.00
    mean lines, so a new one cannot arrive carrying essays. A move is the
    one exception. When a file changes crates, `--update` re-bases both
    units on the old lengths of the files they hold now, and writes those
    entries. Both means shift, and no one wrote a word. A **file split needs
    no exception here**, unlike the count and grade: the mean is header lines
    over file count, so a split that moves header text lowers it. It rises
    only when a split adds lines, and a header written during a split is new
    prose. The plain check reads
    the same way, over the files a crate holds now, so a move out of a crate
    sitting at its ceiling costs the next author nothing.
- **AGENTS.md is the orientation document.** Commands, architectural
  invariants, workspace routing, testing approach, and gotchas all live there
  (imported above). When this file and AGENTS.md disagree, AGENTS.md wins —
  and the disagreement is itself a bug: fix it in the same PR you noticed it.
- **The built-in tool surface is a working surface plus a coordination
  surface, and nothing else.** The working half is one shell (`bash`), the
  file CRUD quartet (`read_file` / `write_file` / `edit_file` /
  `delete_file`), and one unified `search`; the coordination half is
  sub-agent delegation, the task board, the scratch state plane, the
  environment probe, one question back to whoever is driving
  (`ask_question`, #4212), and the forge (`pull_request` / `issue` /
  `watch_ci`), which exists as tools rather than as `gh` in `bash` because
  attribution has to be appended in Rust to be deterministic. Declared once in
  `crates/stella-tool-facts/src/catalog.rs` — that table is the count, and the
  number is deliberately not written here, because the last three times it
  was, it drifted the moment a tool landed.

  The rule is **one tool per job, not a fixed total**: one shell rather than a
  family of structured runners, one search rather than a `grep`/`glob`/
  `graph_query` triple the model has to choose between. A capability that is
  not something an agent fundamentally cannot work without ships as an MCP
  server or a workspace custom tool, never as a new built-in. The
  single-purpose rule (AGENTS.md invariant #9) governs every tool regardless
  of origin: a parameter may scope an operation, never select one — a mode
  flag like `update_task(delete=true)` is two tools and gets split.

  The twelve-tool surface this replaces (#3244) cut the working half
  entirely. It was restored because an agent that cannot read a file, search,
  or run a command is not an agent; the lesson kept is the single-purpose
  discipline, not the count.
- **Fix over file.** A defect you notice while working gets fixed in the PR
  you are already making. Two unrelated fixes in one PR is fine; a fix
  deferred to an issue is not, unless it truly cannot ride the PR: it needs a
  decision only the maintainer can make, it needs a rig or spend, or it is
  larger than the session. Only then file it, as a handoff a fresh agent
  could execute (problem, file paths, repro, constraints, definition of done),
  after searching for an existing issue.

  **File nothing that does not eat at a pillar.** An issue earns its place
  only if fixing it moves stability, reliability, maintainability,
  innovation, efficiency, or performance. An open design question with no
  defect behind it, a record of a choice already in effect, a measurement
  that cannot change a decision, a test for a path nothing reaches, or
  tracker bookkeeping is not an issue — decide it in the PR, or drop it. The
  full policy is AGENTS.md § "Fix over file". Never end a turn with
  untracked half-finished work.
- **An issue you file carries the `TRIAGE` label and nothing else.** SCR-004
  and SCR-005 (AGENTS.md's standing-decisions block) give every other label
  to a dedicated triage agent. `triage-guard` strips a priority a creator
  adds, so a `P2` you add breaks the rule and does not survive. You may write
  the title in the format below. The labels below are what **triage**
  applies. Read them to know what an issue's labels mean. Do not add them
  yourself.
- **The title and the labels.** A triaged issue's title reads
  `<Priority> <Tier> <Size> <Kind> (<Area>): <Statement>`, for example
  `P1 T3 XS Bug (CLI): The resume picker drops the newest thread`. Triage
  applies exactly one label from each of five families, and any number of
  pain labels:
  - **Priority:** one `P` label. The priority scheme in AGENTS.md names
    the levels, and is the only place that does.
  - **Tier:** one `MODEL:` label, picked by the hardest step in the issue,
    not the average. `MODEL:T1` (Haiku) is templated or mechanical work.
    `MODEL:T2` (Sonnet) is routine work against a clear spec. `MODEL:T3`
    (Opus) is cross-crate design or subtle correctness rules. `MODEL:T4`
    (Fable) is architecture-critical or novel design.
  - **Size:** one `SIZE:` label, by agent minutes to a merge-ready pull
    request. `SIZE:EXTRA-SMALL` (`XS`) is 30 or fewer. `SIZE:SMALL` (`S`) is
    31 to 90. `SIZE:MEDIUM` (`M`) is 91 to 240. `SIZE:LARGE` (`L`) is 241 to
    480. `SIZE:EXTRA-LARGE` (`XL`) is more than 480.
  - **Kind:** one of `KIND:BUG`, `KIND:FEATURE`, `KIND:IMPROVEMENT`,
    `KIND:CHORE`, `KIND:DOCUMENTATION`, or `KIND:DEVOPS`. `EPIC` marks a
    container issue and is not a kind.
  - **Area:** one `AREA:` label, named for the crate or the domain, such as
    `AREA:CLI` or `AREA:CGP`.
  - **Pain:** the pains the issue relieves (`PAIN:SPEED`, `PAIN:COST`,
    `PAIN:ACCURACY`, `PAIN:CONTEXT`, `PAIN:AUDITABILITY`,
    `PAIN:OVER-ENGINEERING`, `PAIN:COMPLEX-PROSE`, `PAIN:TECH-DEBT`,
    `PAIN:INFRA-COST`, `PAIN:VENDOR-LOCK`, `PAIN:USER-EXPERIENCE`,
    `PAIN:BRAND-CONSISTENCY`, `PAIN:MAINTAINABILITY`, `PAIN:TEST-COVERAGE`,
    `PAIN:CI-TIME`, `PAIN:SYSTEM-COMPATIBILITY`).
- **Every Sourcery ❌ gets a fix or an answer before the PR is mergeable.**
  Sourcery reviews every PR, and when the PR links issues it posts an
  "Assessment against linked issues" table as a `sourcery-ai` comment: one
  row per objective, `✅` for met, `❌` with an explanation for partial or
  missing. After opening a PR, and again after every later push to it, read
  that comment (it lands within a few minutes;
  `gh pr view <n> --json comments --jq '.comments[] | select(.author.login == "sourcery-ai") | {createdAt, body}'`).
  Only a table for your latest push counts. The table names no commit, so
  compare its `createdAt` with the head commit's time:
  `gh pr view <n> --json headRefOid,commits --jq '{sha: .headRefOid, at: .commits[-1].committedDate}'`.
  A table created before that time reviewed an older head. Treat it as no
  table. When a current table is there, settle every `❌` row before the
  session ends:
  - **Fix it** in this PR. The review gate above covers a `❌` row
    like any other finding. Push the commits that satisfy it. Check
    Sourcery again for the new head only while the gate still calls for a
    pass, which is after a pass that found a P0 or P1. Once a pass has
    found neither, fix its rows and read no later table.
  - **Fix the PR body** when a row misreads it, such as a `Refs #N` link
    read as a promise to finish that issue, which `Refs` does not make.
    File no follow-up issue for a row, and never move one to a later PR.

  No current table can mean two different things, and reading it as the
  wrong one is the failure this rule exists to prevent. Check whether
  Sourcery answered the head commit at all, with the head sha in place of
  `<sha>`: `gh pr view <n> --json reviews --jq '.reviews[] |
  select(.author.login == "sourcery-ai" and .commit.oid == "<sha>") |
  {state, body}'`. A review on an older commit says nothing about the head.
  A `COMMENTED` review whose body names a diff-size limit, a spent weekly
  review budget, or its own outage is a refusal, not a pass, even though
  `gh pr checks` shows the same `skipped`-looking `Sourcery review` context
  as a PR nobody has reviewed yet. The two arms below split on one number:
  15 minutes since your latest push. Sourcery's table usually lands within
  two minutes, so 15 leaves room for a slow queue.
  - **Sourcery could not review it.** A refusal review on the head commit,
    or no current table and no review on the head commit 15 minutes after
    your latest push. Write one line in the PR description naming the
    reason (over its diff limit, its weekly budget, or no post within 15
    minutes) and the check you ran in its place, such as the command and
    result that stood in for the missing review. That line is what you owe
    instead of the table. It is not a review pass: the PR merges only once
    some reviewer has completed one, as the review gate above requires.
  - **Sourcery has not posted yet.** No current table and no review on the
    head commit, less than 15 minutes after your latest push. Wait and check
    again.

  A current table takes precedence over a refusal review on the same head:
  settle the table's rows under the first two arms above regardless of what
  else Sourcery posted. A table or a refusal from an older head settles
  nothing for the latest push.

  A `❌` with neither a fix nor an answering comment, and a missing table
  with neither a wait nor a one-line refusal note in the description, are
  both untracked half-finished work. The PR stays unmergeable until it has
  what it is owed and has had a completed review pass.
- **CI builds and tests; this laptop does not.** Never run `make gate`,
  `make check`, `make test`, `cargo build --workspace`, `cargo test
  --workspace`, or clippy over the workspace on the maintainer's machine.
  Push the branch and read the workflow run instead — that is what CI is
  for, and a workspace build here competes with every other session on the
  box. No local compile runs here, not even a targeted one for one crate or
  one test filter. `cargo fmt --check` and the toolchain-free guards
  (`make guards-fast`) are gate steps, so CI runs them, and they are not run
  on this machine either. A PR's evidence is its CI run, so cite the run — a
  green workspace build on this laptop is not evidence, it is a cost.
- **Before you repair a red `main`, ask whether somebody already is.** Run
  `./scripts/main-red-claim.sh check`; if it stands you down, wait. If it
  clears you, `./scripts/main-red-claim.sh claim` before you start writing,
  so the next session reads your claim rather than colliding with it. Three
  sessions each wrote the same two-line fix on 2026-08-24 and merged them 95
  seconds apart (#4680); they composed by luck, because identical edits
  resolve cleanly. Every session that notices red `main` reaches the same
  correct conclusion at the same moment, which is why the check is a step
  rather than a judgement. It fails open at every unknown, so it can never
  be what stops a repair — see AGENTS.md § the canary for why a claim lapses
  after twenty minutes instead of being an assignee.
- **When a claim check cannot run, it says so, and the rule falls to you.**
  `main-red-claim.sh` above needs `gh` and `jq`, and so does
  `issue-claim.sh`, which you run before you take an issue. The agent
  container ships neither tool,
  so the run prints `gh: UNAVAILABLE — THIS CHECK DID NOT RUN` and proceeds.
  Read that as no answer, never as "nobody is on it". Ask the question by
  hand instead: the open pull requests whose body says `Closes #N`, the
  issue's own state, and the claim comments on it. Then leave a claim
  comment yourself. Posting the claim is the half a session without `gh`
  can still do for the next one, and it is what turns a collision into a
  stand-down.

## Attribution

Write no Claude attribution anywhere: no `Co-Authored-By` line naming Claude, no `claude.ai/code` session or project link, and no "Generated with Claude Code" line. This covers commits, PR bodies, issue bodies, and every comment. Mac set this on 2026-10-11 for every repository. `.claude/settings.json` turns off Claude Code's own commit and PR attribution.

## Headings and labels: plain nouns

A heading names the thing, a caption states one fact, and no label carries a comma, a mid-dot,
or a "not / never" contrast. Subtext under a heading is one sentence or nothing. Mac banned the
aphoristic style on 2026-09-21 ("Retrieval, in numbers", "Summary · what this run changed",
"ordered by the frames, not by kind", "what Oxagen injected, and what it cut"): it is hard to
scan and too dense. This applies to UI headings, panel titles, table headers, captions, hints,
docs and mockups, every repo.

The Issue fields and reflection section in `AGENTS.md` sets the board fields every issue carries and what an agent records when its run ends.
