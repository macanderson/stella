# AGENTS.md

Guidance for AI agents (and humans) working in this repository. This is a
condensed orientation focused on the non-obvious conventions and invariants
that aren't immediately apparent from reading a single file. The authoritative
sources for the details behind each section are `README.md` and `CONTRIBUTING.md`.

Stella is a fast, BYOK ("bring your own key"), model-agnostic terminal coding
agent, written in Rust. Proving a task **done** with a **witness test** — one
that fails on the old code and passes on the new — is what "verified done,
not claimed done" means here, and that guarantee is **a property of the path
that produced the evidence, not of the binary**. The built-in staged
pipeline that used to run the check itself and watch the fail→pass flip has
been deleted from this workspace (#3865; `docs/spec/pipeline-as-plugins.md`
§7 names it "the last slice" of the extraction plan, and it has now landed) —
`stella run --pipeline classic` is refused outright, naming `stella plugin
install` as the remedy. Host-run verification no longer exists in this
workspace at all: the only verification path left is an **installed
verification plugin** — `stella run --pipeline <plugin-id>` hands the turn to
that plugin, whose evidence is self-reported. Stella evaluates that evidence
against the plugin's declared rule and never re-runs or re-checks it itself
(#3511; `doc:pipeline-as-plugins` is the extraction plan; `plugins/stella-witness`
ships here as the open reference plugin, and Vera is the paid superset).
Neither path runs by default — a plain `stella run` is the raw step-loop
with no verification stage over it. It is the open-source reference
implementation of
Oxagen's *Engineering Deterministic AI Coding Agents* field manual.

---

## Operating cost ceiling

Mac set this on 2026-10-06 for every Oxagen repository. Until a customer is live, the whole product costs at most $1,000 a month to operate. The total covers hosting, databases, CI minutes, model calls, vendors, and domains across every repository. Spending above it needs Mac's approval before the money is spent.

- **Weigh cost in every design.** Before you add a CI job, a service, a vendor, a scheduled task, or a larger instance, estimate its monthly cost and state it in the pull request.
- **CI does two jobs.** It prevents regressions by running the unit tests, and it deploys to production on merge. Applying a migration before the deploy is part of deploying. Add no other CI job without Mac's approval. The checks CI already runs stay until Mac decides which to cut, and their minutes count toward the ceiling.
- **Ask before crossing the ceiling.** When a change would take the monthly total past $1,000, stop and ask Mac. Do not merge it, start it, or buy it until Mac approves.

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

---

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

## Essential commands

The repo is a Cargo workspace. Rust is **pinned to a concrete version**
(currently 1.97.0) via `rust-toolchain.toml` (rustup fetches it automatically).
Floating on `channel = "stable"` was tried and reverted — each new stable
release ships a slightly different rustfmt, which silently reformats
previously-clean files and turns the CI fmt gate red with zero code changes.
When bumping the pin for a new Rust release, do it as one dedicated PR that
updates the version in `rust-toolchain.toml` and runs `cargo fmt --all` in the
same commit (or the next one) so drift never accumulates. A **`Makefile`**
wraps the common commands with the correct flags — run `make help` for the
full list.

CI runs the builds, tests, and lints these targets wrap. None of them is run
on this machine, so push the branch and read the CI run instead.

```bash
make build               # cargo build --workspace
make test                # cargo test --workspace
make format              # cargo fmt
make lint                # cargo clippy --workspace --all-targets -- -D warnings
make smoke               # compile check — runs `stella models` (no API key needed)
make help                # list every target
```

**Single-crate tests** run in CI as part of the workspace suite. They are not
run on this machine:

```bash
make test-core           # or: cargo test -p stella-core
make test-model          # or: cargo test -p stella-model
make test-tools          # or: cargo test -p stella-tools
```

**Watch mode** (requires `cargo install cargo-watch`) re-runs tests and clippy
on every save, so it is not run on this machine. CI runs the tests and clippy:

```bash
make watch               # re-run workspace tests on every save
make watch-core          # re-test stella-core only (fastest loop)
make watch-lint          # re-run clippy on every save
```

**Rustdoc, scoped to the crate you're editing.** `make gate`'s `doc-warnings`
step runs `cargo doc -D warnings --document-private-items` over the whole
workspace, which is what catches a `rustdoc::private_intra_doc_links` error —
a doc comment linking a crate-private item. Neither `make guards-fast` nor a
scoped `cargo clippy` builds docs, so neither one catches it. `CARGO_SCOPE`
narrows the same check to the crate at hand, the same way it narrows `lint`
and `test` above:

```bash
make doc-warnings CARGO_SCOPE="-p stella-core"
# equivalent to:
RUSTDOCFLAGS="-D warnings" cargo doc -p stella-core --no-deps --document-private-items
```

It compiles, so it stays a `make gate` step rather than moving into
`make guards-fast` — CARGO_SCOPE is what makes it seconds instead of the
full workspace. CI runs it, and it is not run on this machine.

### The gate — what every push is held to

A red gate is an automatic "not yet". CI is where it runs. On the
maintainer's laptop an agent session does not run `make gate`, a build, or a
test of any size. It pushes and reads the run
(CLAUDE.md, "CI builds and tests; this laptop does not"). The list below is
the contract CI enforces and the command a contributor with their own
machine runs before pushing:

```bash
make gate                # = no-scratch + no-secrets + design-refs
                         #   + action-pins + cargo-install-pins
                         #   + untrusted-checkout (no workflow_run job
                         #     checks out a ref its trigger does not
                         #     vouch for)
                         #   + license-allowlist-parity + repro-wiring
                         #   + shellcheck + invariants + doc-links
                         #   + adr-numbering
                         #   + command-docs + brand-case + file-size
                         #   + website-inputs (a Rust test's website/ inputs
                         #     are declared, and ci.yml's filter is built
                         #     from that declaration)
                         #   + god-files
                         #   + gate-parity
                         #   + schema-tier-parity (a -schema step runs at the
                         #     same rung as its base step; #5139)
                         #   + guard-trigger-coverage (prose, hue-separation,
                         #     transcript-surfaces, closing-keywords and
                         #     cargo-flags each
                         #     run, in some workflow, from a job neither a
                         #     paths: filter nor a needs.*.outputs.*-gated
                         #     if: can skip)
                         #   + cargo-flags (no Makefile recipe hands cargo a
                         #     flag pair cargo refuses; #5992)
                         #   + release-wiring (auto-tag.yml still asks
                         #     for a run on the commit it merges; #5857)
                         #   + release-retry (release.yml's publish step
                         #     retries once on a mid-publish 5xx; #5698)
                         #   + priority-scheme (the issue priority scheme is
                         #     stated once, in AGENTS.md, and the triage guard's
                         #     regex covers exactly the levels it names)
                         #   + left-behind
                         #   + retired-model-keys (no shipping Rust
                         #     spells a key #3908 retired)
                         #   + stat-portability + module-reachability
                         #   + core-reachability (a stella-core module is
                         #     reachable from the engine's step path; down-only)
                         #   + core-no-io (no shipping stella-core source or
                         #     dependency names an I/O surface, a timer or a
                         #     clock; Instant::now() is a down-only count, at 0)
                         #   + typed-errors
                         #   + tool-error-class (#3167 unclassified-ToolOutput::error ratchet)
                         #   + dead-code-allows
                         #   + measured-constants (a MEASURED: constant is pinned by a test)
                         #   + diagnostic-codes
                         #   + consumer-sites (Behavioral 'site' strings point at live code)
                         #   + bench-suites
                         #   + wire-paths (the hook derives wire-schema.yml's filter)
                         #   + tokens (hue clamp + no retired hex)
                         #   + hue-separation (30° OKLCH, web tokens)
                         #   + contrast (WCAG, down-only ratchet)
                         #   + light-clamp (a shipped light SURFACE against
                         #     the clamp its family declares — the other
                         #     three colour rulers all read the token table,
                         #     and so did both enforcers of `warm-paper`,
                         #     which is why that clamp governed nothing that
                         #     ships; down-only ratchet)
                         #   + transcript-surfaces
                         #   + prose (no content-free constructions added)
                         #   + line-citations (prose cites code by symbol
                         #     name; a pinned line number drifts silently)
                         #   + deck-fit-all-test (the deck enumeration)
                         #   + deck-paths (the decks' code-map citations)
                         #   + css-vars (every var() in a token sheet resolves)
                         #   + reserved-paths (no Windows device name in a path)
                         #   + rendering-facts (no v2 rendering draws a
                         #     fact SPEC.md retired)
                         #   + plugin-graded (every plugins/ directory is
                         #     spawned by an in-tree test, so a wire change
                         #     reddens this repo rather than an install)
                         #   + wire-schema
                         #   + lockfile-sync (cargo metadata --locked)
                         #   + format-check (fmt --check)
                         #   + doc-warnings (rustdoc -D warnings)
                         #   + doc-warnings-schema (the same, for the
                         #     `schema`-gated wire-contract modules the
                         #     default-feature run never compiles)
                         #   + lint (clippy -D warnings)
                         #   + lint-schema (the same, for those modules —
                         #     an `#[expect]` there is policed by nothing
                         #     else, because rustc does not evaluate a tool
                         #     lint's expectation with the tool absent)
                         #   + test (test --workspace)
                         #   + tool-docs (docs/tools/ vs the declarations)
                         #   + self-driving-test (the shell harness)
```

That list is not maintained by hand: it is `GATE_STEPS` in the `Makefile`, and
`gate-parity` (`scripts/check-gate-parity.sh`) fails if this block or
CONTRIBUTING.md's stops matching it. The block had already drifted twice before
that guard existed, both times by under-reporting a newly added guard, which is
the direction that misleads — a reader runs the short list, sees green, and
believes the gate is green (#1437).

Deliberately no total: the guard checks each step by name, so two PRs adding
different guards merge cleanly, while a spelled-out count is one shared cell
both must write — and two of them collided on it twice in a day, each time
leaving `main` red for everyone (#1883).

CI enforces the same steps split across four workflows:
`/.github/workflows/ci.yml`'s required job runs everything except `invariants`,
`doc-links`, `prose`, `line-citations`, `hue-separation`,
`transcript-surfaces` and `cargo-flags`, and adds a
`Cargo.lock` sync check, `stella context
validate`, a release smoke build (thin LTO), and the deleted-test guard
(`scripts/check-deleted-tests.sh`);
`docs-guards.yml` runs those two plus a second run of `command-docs`,
`website-inputs`, `brand-case`, `gate-parity`, `god-files` and `design-refs`,
because all of them trigger on the `docs/**`, `website/**` and `*.md` paths
`ci.yml` skips — `website-inputs` was the last to join, after a website-only PR
was found able to move a file a Rust test reads and land green, leaving `main`
red on a test nobody had run (#4632, and #3888 is the same shape one boundary
over: a docs-only PR moving a document into the `docs/design` scratchpad and
invalidating every Rust comment citing it); and
`wire-schema.yml` runs `wire-schema` on `docs/wire/**` and the protocol crates,
because a PR that hand-edits a generated schema and nothing else starts neither
of the other two (#1439) — and `doc-warnings-schema` beside it, because
`ci.yml`'s `cargo doc --workspace` runs with default features and every module
that describes the wire format sits behind an off-by-default `schema` one, so
rustdoc compiled none of them anywhere (#4584); this workflow already builds
those three crates with the feature on; and `guard-self-tests.yml` runs the
gate steps ci.yml's job cannot — `prose`, `line-citations`, `hue-separation`,
`transcript-surfaces` and `cargo-flags`; it is skipped for a prose-only diff,
which is the diff `prose` exists to judge — alongside the hermetic suites that
prove a guard can still fail (#3820, #4427). `cargo-flags` is there for a
sharper version of the same reason: it reads the `Makefile`, and the one
workflow that runs `doc-warnings-schema` cannot be started by a `Makefile`
edit at all — its `paths:` list asks whether the diff could have made
`docs/wire/` stale, which a recipe edit cannot. That is how
`doc-warnings-schema` came to ship a first line cargo refuses and stay dead
for seven hours with every run green. Which workflow runs a step is a
judgement; *that* one does is checked, by `gate-parity` against every `run:`
in `.github/workflows/`. That check stops at "does some workflow run it" — it
says nothing about which files reach it, so a `paths:` filter narrowing
`guard-self-tests.yml`'s `pull_request:` trigger to `docs/**` would still read
as green, and those gate steps would run nowhere for a scripts-only pull
request. Nothing held that absence in place except a comment.
`guard-trigger-coverage` reads the trigger back: each watched guard must run,
in some workflow, from a job with no `paths:`/`paths-ignore:` filter above it
and no `if:` of its own that reads a `needs.*.outputs.*` value — the second
half added once a guard reached `ci.yml`'s `check` job, whose own
`if: needs.changes.outputs.rust != 'false'` skips it for a prose-only diff
even though `ci.yml`'s trigger carries no `paths:` key at all, because that
filter moved out of the trigger and into the job so the required contexts
still report for a skipped job. So a later edit narrowing the trigger, or
moving a guard into a job gated that way, cannot reopen the gap silently.
That workflow's `gate-steps` job — named `gate
steps no other workflow runs` — is now one of `main`'s required status
checks too, added after a red run of it merged into `main` and reddened
every open PR.

A fifth workflow, `deck-fit.yml`, owns the decks under
`website/public/presentations/`. Its measurement — every slide against the
fixed 1600x900 canvas the decks are authored in (`scripts/deck-fit.mjs`) —
needs a browser, which is why that half is not in `make gate`, and it has its
own file rather than a job in `docs-guards.yml` because that workflow triggers
on `**/*.rs` and would launch a browser on nearly every PR — the same
disjoint-paths reasoning that gave `wire-schema.yml` its own file. It is
deliberately not a required check yet (#2425).

The browser is what is expensive, not the deck directory, so the two checks
over these files that need no browser are gate steps and run here as well:
`deck-fit-all-test` covers the enumeration the workflow drives
(`scripts/deck-fit-all.sh` — inline in the `run:` block until #3404, which is
why the enumeration bug #3376 had no regression test), and `deck-paths` holds
the decks' code-map citations to files that still exist. `deck-paths` runs in
this workflow rather than only in the gate because `ci.yml`'s required job
skips its Rust half for a diff confined to `website/**` (#1892), and a diff
confined to `website/**` is exactly a deck edit (#3573).

A sixth, `main-canary.yml`, is the only one that runs **after** the merge, and
it exists because some guards cannot be settled before one. A guard enforced
against a *shared cell* — one thing every PR of a shape must write, like
`Cargo.lock`, `scripts/file-size-baseline.txt` or the next free **ADR
number** — can be satisfied correctly by two branches that still compose into
a broken tree once both land. No pre-merge
run can catch that: neither author's tree is wrong. So the canary re-asks the
composition questions on `main` itself (push, plus a daily backstop for the
breakage no commit caused, such as a yanked dependency), and reports by opening
one labelled issue — closing it again when `main` recovers, because a monitor
that only ever files gets muted and is then worse than none (#1464 is what
silent failure costs here). `make main-canary` runs the same check locally
without filing anything; `scripts/main-canary.sh`'s header carries the full
argument, including why it deliberately does not open a fix PR (#3332).

The ADR number is the newest row there, and the only shared cell with no file
to conflict on. `adr-numbering` is a gate step and a pull request's checkout is
the merged tree, so it does ask the composed question — once. Nothing re-runs a
green check when `main` moves, so the second branch to merge carries a verdict
taken while the number was still free. 0027 was claimed by two open pull
requests at once and 0030 by two more; 0030 showed up only as a git conflict in
`docs/adr/README.md`, which two numbers sorting apart would not produce. The
canary runs `adr-numbering` after the merge for that reason, and the guard's
failure now names the next free number and every file writing the old one in
prose — `check-doc-links` and `make line-citations` both read past a bare
number, so 0031's renumber hunted seven of those by hand (`#5930`).
`docs/adr/README.md` § "The number is a shared cell" carries the rest,
including why id citations for ADRs are a stated non-goal today.

It answers "is `main` **known broken**". A second job in the same workflow —
`scripts/check-main-verified.sh` (`make main-verified`) — answers the question
nothing else here asks: is there a commit on `main` that nothing **verified**?
Those are different states, and every other mechanism reads the second as
green. The canary files only when its own job runs and fails, so a
`startup_failure`, a cancellation, or a run that was never created produces no
issue; `main-red-hold.yml` passes when no issue is open; and `gh run list`
shows no row at all for a run that never existed. On 2026-08-26 an Actions
outage landed four commits with no completed `ci` run between them and `main`
sat unchecked for 85 minutes with every surface reading green (#5027). A
failing run is a **verified** commit and stays the canary's business; this
reports only the absence of an answer, and fails open at every unknown so it
can never be the thing blocking a repair.

**A run still going is not an answer either.** Counting one as an answer is
what this script did for the whole 45-minute stuck window, and it then printed
"each of the last N commits on main has a completed ci run" over commits with
no completed run. That window fills up under ordinary load, not only during an
outage: fourteen open pull requests fanning out across these workflows put
every `main` run 24 to 27 minutes behind a runner on 2026-09-05, and eleven
commits went unanswered while a repaired tree still read as broken. So the
script reports three states rather than two. `pending` names the commits whose run has not
concluded, counts how many of the repository's 100 most recent runs are
unfinished, exits 0, and closes no open `MAIN-UNVERIFIED` issue — a recovery
is claimed off an answer, never off the absence of one.

**A commit missing from that list gets one more read before it counts as
missing.** The list can hold rows without holding the newest ones: on
2026-09-14, 2026-09-15 and 2026-09-24 a populated list still reported ten
commits as `missing`, each with a completed `ci` run a day old. A
commit the list does not hold gets asked for by its own sha, on a second
endpoint the list read does not use. A run found there turns the verdict
`verified` or `pending` and says the list missed it; an empty answer or a
failed read leaves the list's verdict standing. Either way the log names what
the list held, so a stale read leaves a trace instead of a silent `missing`.

It is a separate job because it was the third step of the compile job, so an
answer that costs seconds waited on a toolchain, a cache and
`cargo check --workspace`, and a timeout there took it away entirely. Its
checkout asks for thirty commits: the default shallow one gave `--limit 10`
exactly one commit, so every CI run of this guard had reported on the tip
alone. Hosted runners have no priority lane, so neither change makes the
answer immune to a full queue — they stop it waiting on this repository's own
slowest job, and the `pending` state is what keeps the wait from reading as
green.

**Both jobs file, under different labels.** The first job's `--announce`
opened an issue; the second printed its finding into a step log and
exited 1, and the composition job can pass on the same run — so the
finding never reached anything a person reads. That happened twice, both
times on a `chore(release): sync versions` commit whose run concluded
`failure` with no `MAIN-RED` issue open either day.
`check-main-verified.sh --announce` now files on the same shape — one issue
found by label, a comment while the condition recurs, closed on the next run
that answers clean — under its own `MAIN-UNVERIFIED` label rather than
`MAIN-RED`. "Nothing verified this commit" is a different state from "a check
said no about this commit," and `main-red-hold.yml` reads only `MAIN-RED`, so
an unverified-main issue never blocks a merge on an absence of information the
way a known-broken `main` does.

A third question sat unasked between the two above: `ci.yml` runs the whole
test suite, on every push to `main`. It reports pass/fail on the commit and
stops there — it neither files nor blocks anything. `main` failed the same
test three times running across two days and the `main-red` chain never fired
once, because nothing in it had ever asked `ci.yml` what it found.
`scripts/main-canary.sh`'s `ci-tests` row (`scripts/check-ci-tests.sh`, `make
ci-tests`) asks it cheaply. It never runs the suite twice. The `compile` row
already pays to ask whether the tree *builds*, and a second full test run on
every push is the cost `main-canary.yml`'s header argues against. The row
reads the CONCLUSION `ci.yml` already wrote for the newest commit that has a
finished run. It answers "nothing to say" — not red — on a queued run, a
cancelled one, a `startup_failure`, or a run it does not know. That is the
fail-open rule `check-main-verified.sh` uses for the question above. It is a
row of the canary's `checks` array, not a fourth workflow step, so a green
suite closes the same `MAIN-RED` issue a red one opened, through the
one-issue code the other four rows already share. No second actor races the
canary to open or close it.

One cause of that absence is a push that raised no event, and the canary
cannot see it from the inside: it is suppressed by the same rule.
`auto-tag.yml` merges the release version write-back with the token GitHub
hands a workflow run, and a push made with that token starts no workflow at
all. So `ci.yml` and `main-canary.yml` both stayed quiet on every
`chore(release): sync versions` commit, and the daily schedule was the only
thing that ever asked. `scripts/dispatch-main-verification.sh`
(`make dispatch-main-verification`) asks for the run instead: it reads the tip
of `main`, counts the `ci` runs for that exact commit, and starts `ci.yml` and
then `main-canary.yml` only when there are none. `auto-tag.yml` runs it after
every merge attempt, which is safe because a tip that already has a run gets
nothing. It fails open like its sibling. The run it starts carries the event
`workflow_dispatch`, and `auto-tag.yml` acts only on a `ci` run whose event
was a push, so it cannot loop. `make dispatch-main-verification-test` covers
it, the case where the tip already has a run included.

**A red scheduled run opens an issue too.** A scheduled run has no pull
request and no author. When one fails, it shows only in the Actions tab. The
triage sweep failed on every run that way. `scheduled-red.yml` starts on
`workflow_run` after each workflow with an `on: schedule` trigger. It acts
only when that run's event was `schedule`. It runs `scripts/scheduled-red.sh`,
which keeps one open issue per workflow, labelled `SCHEDULED-RED` and marked
in its body with the workflow's name. A second red run adds a comment, and the next green
run closes the issue. A cancelled or skipped run changes nothing. The script
fails open, with a `::warning::` line, when `gh` is missing, the tracker
errors, or two issues match one workflow. `workflow_run` finds a workflow by
its `name:` field, so `scripts/check-scheduled-red-coverage.sh` holds that
list to the scheduled workflows, in both directions. `make scheduled-red-test`
covers both scripts. `guard-self-tests.yml` runs it on every pull request, and
it runs the coverage check on this tree.

A seventh, `main-red-hold.yml`, is the canary's other half: the canary *detects*,
and this is what consumes the detection at the point a merge is still a
decision. It runs on `pull_request`. Each run asks the tracker whether a
`MAIN-RED` issue is open at that moment, and fails if one is — naming it. That
answer is a snapshot, and the paragraph below is how it gets re-taken when
`main` moves under a pull request that is finished and waiting.
On 2026-08-19 the canary
worked exactly as designed and it did not help: it filed its issue at 16:57:01,
and four more PRs merged onto the non-compiling tree over the next 35 minutes,
the first of them **twelve seconds later** (#3917). Once `main` is red every
PR's checks are red too, so red stops distinguishing "your change is broken"
from "the base is" — which is how one composition break became four breaks in
three crates, each hiding the next. The `UNBLOCKS-MAIN` label is the designed
way through, so the hold never blocks its own repair, and an unreachable
tracker fails **open** because this is the second line of defence and the
canary's issue is the first. Compiles nothing. `make main-red-hold` asks by
hand; `make main-red-hold-test` covers it, blocking branch included. Reporting
became holding on 2026-09-02, when `main is not known-broken` joined `main`'s
required status checks: a throwaway PR went red and unmergeable while a
hand-filed, `MAIN-RED`-labelled issue stood, and green again once
`UNBLOCKS-MAIN` landed on it.

**A hold goes stale in both directions unless something re-asks it.** Branch
protection reads the last check run for that name on that commit, and the hold
fires on `pull_request` — so a pull request that is finished and waiting has no
event left to correct it, while `main` breaks and gets fixed underneath.

The stale failure blocks work that should land. On 2026-09-05 `main` broke, a
repair landed, the canary closed the issue, and ten open pull requests stayed
unmergeable on a check whose own question now answered the other way. The stale
pass is the dangerous one: `#5928`'s hold ran at 09:41, the `MAIN-RED` issue
for that outage was filed at 10:07, and it merged onto the broken tree during
the red window with that 26-minute-old green as its required check. Both are
one bug — the hold is a point-in-time answer that branch protection reads as a
standing one. A push to the branch fixes either; the two moves a session
reaches for first, an empty commit and close-and-reopen, are the two this
repository forbids.

`scripts/refresh-main-red-holds.sh` re-asks for them. One tracker query decides
what every hold should be saying — failing while a `MAIN-RED` issue is open,
passing while none is — and it re-runs the hold on each open pull request whose
last run says the other thing, which reports under the same name on the same
commit. One sweep rather than two, because it is one question: a second script
for the break direction is a second copy to drift. It has two callers because
neither sees every transition — `main-canary.yml`, on the push run that files
or closes the issue, since GitHub starts no workflow from an event
`GITHUB_TOKEN` raised; and `main-red-clear.yml`, when a person closes the issue
or takes the label off it. Both fail open, and running it twice re-runs nothing
the first pass already moved. `make refresh-main-red-holds` prints what a sweep
would re-run without re-running it; `make main-red-hold-test` covers both
directions beside the blocking one.

**The same staleness reaches `dod-check`, one gate over.** That check reads the
linked issue's checklist and fires on pull request events, so the object it
judges and the events it hears are two different things. Tick the last box on
the issue — the remedy its own failure message names — and nothing happens. The
red `dod / dod` is still the last run on that commit. On 2026-09-05 four pull
requests sat red on that check alone, and three had to be nudged by editing a
pull request body somebody else wrote (`#6079`). `dod-recheck.yml` is the missing
event: on an edit to any issue it runs `scripts/dod-recheck.sh`, which finds the
open pull requests whose body names that issue and runs the failed check again
on each. Running the old run again, rather than reporting a new check, is what
settles the awkward half — the new run lands under the same name on the same
commit, so nothing here has to report a check against a head the issue event
does not own. The failure is the scope too: a pull request whose `dod / dod`
already passes is left alone, which is what stops one body edit fanning out
over every pull request that ever named the issue. It fails open, like the rest
of this chain. `make dod-recheck N=6079` prints what a sweep would re-run;
`make dod-recheck-test` covers it, both negative controls included.

The chain has a third link, and it is not a workflow: **before you repair a
red `main`, check whether somebody already is.** On 2026-08-24 three sessions
each wrote the same two-line fix for the same break and merged them 95 seconds
apart (#4672, #4673, #4674). None was wrong — the hold means every session
with an open PR notices the red at once, and they all reach the same correct
conclusion. The canary's signal says `main` is broken; nothing said it was
being fixed. `scripts/main-red-claim.sh` is that second signal, the
`dispatch_claims` mechanic (#4300) with the tracker as the table:

```bash
./scripts/main-red-claim.sh check   # exit 0 proceed, 1 stand down
./scripts/main-red-claim.sh claim   # check, then post the claim
```

A claim is a comment, so it carries an author and a timestamp, and it lapses
after twenty minutes — an assignee would never lapse, and a crashed session
would then hold the repair of a red `main` shut. Every unknown proceeds
loudly: no `gh`, an unreachable tracker, an unreadable identity, two open
`MAIN-RED` issues at once. That direction is the whole safety argument, since
a claim check that can block a repair is worse than the duplication it
prevents. `make main-red-claim` asks by hand; `make main-red-claim-test`
covers it, standing-down branch included.

A claim carries a third fact, a session word, because one person runs several
agent sessions and the login cannot tell them apart. On 2026-09-02 three
sessions of one author each read the others' claims as their own, each
proceeded, and each opened a pull request splitting the same file the same
way, eight minutes apart. The word is `STELLA_CLAIM_SESSION` when a fleet sets
it, and otherwise a token kept in the clone's git dir, which answers per
worktree; `./scripts/main-red-claim.sh session` prints the one this clone
claims under. A run that has no word, and a claim comment written before the
word existed, both proceed on the old author-only rule, since an unknown here
proceeds like every other.

**The same collision happens over an issue, and `scripts/issue-claim.sh` is
the same mechanic pointed at one.** Two sessions implemented #5045 in
parallel and one merge kept one tree, dropping the other implementation with
no conflict to report; #4336 and #5054 are the same shape, three in one
afternoon (#5224). Every signal said that branch was abandoned — it existed
only locally, in a stale worktree, clean, with no remote branch and no PR.

```bash
./scripts/issue-claim.sh check 5045   # exit 0 proceed, 1 stand down
./scripts/issue-claim.sh claim 5045   # check, then post the claim
```

It asks the **pull requests first**, because that is the stronger signal and
the one the issue itself never shows: a sweep PR can close forty issues at
once while each of them still reads unassigned, unlabelled and open. A hit
only blocks while it can actually still be the live work: a `Closes #N` PR
that is OPEN or MERGED stands the session down; one that is CLOSED unmerged
is a dead attempt — reported, not blocking, because that is the state where
the next session most needs to proceed. A `Refs #N` PR — the carrier when a
fix uses no closing keyword so `dod-check` does not hold an unrelated
issue's checklist against it — is named too, but only as a weaker signal
that never blocks by itself. Then the issue's own state: a closed issue
stands the session down and names the reason, because an audit that folds
an issue into a batch leaves no PR and no claim behind. Then the claim comments,
on the red-`main` rules — the tracker is the table so a peer in another
worktree can see it, a comment carries its author and timestamp, a claim
lapses so a crashed session cannot hold an issue shut, and every unknown
proceeds loudly. `make issue-claim N=5045` asks by hand; `make
issue-claim-test` covers it, both blocking branches included.

It carries the same session word, and for the same reason: one login is one
account, and the thing that has to be identified is the session. Comparing
the login alone read a peer session's claim as this session's own and cleared
both to work one issue (`#5875`). `scripts/lib/claim-session.sh` resolves the
word for every claim script here, so a fleet sets `STELLA_CLAIM_SESSION` once
rather than once per script, and they all fail open the same way: a run with
no word of its own, and a claim comment carrying none, fall back to the
author-only rule.

Run it **before writing code and again before opening the PR**. The gap
between those two is enough: a peer's PR can merge inside one issue's worth of
work, and then the check that was clean at the start is stale at the end.

**A pull request is the third thing two sessions take at once, and
`scripts/pr-claim.sh` is that mechanic pointed at one.** Three sweep sessions
read one pull request in eight minutes, each worked out the same merge
conflict, and each posted it; a fourth stopped, because it read the comments
first. Duplication here does not lose work, it publishes it, and the
maintainer is left to diff three long comments to learn they say one thing
(`#5861`).

```bash
./scripts/pr-claim.sh check 5835    # exit 0 proceed, 1 stand down
./scripts/pr-claim.sh claim 5835    # check, then post the claim
./scripts/pr-claim.sh post 5835 --finding conflict:5828 --body-file note.md
```

The claim half takes the rules above: a lapsing comment, a session word beside
the login, and every unknown proceeding loudly. A merged or closed pull request
stands a sweep down too, since neither one takes a comment.

`post` is the half that would have stopped all three. It asks the claim
question too, then asks whether the same finding already stands, and writes
only when neither answer is yes — the finding question alone can only see what
somebody already published, so it turns a second sweep away after it has spent
its diagnosis rather than before. `--ignore-claim` posts over a live claim, for
the operator who read it and said on the pull request why. The caller names the
finding, because two sessions that find one thing write it up two ways, and a
digest of the words would call them different. A key that has to go stale
carries what it depends on: a finding about the head commit puts the head sha
in the key. A read that failed says so and posts anyway, rather than reporting
that nothing stands.

Take the claim when you start to read the pull request, not when you are ready
to write. Each of those three sessions spent twenty minutes on the conflict
before it had anything to say, so a claim taken at the end would have saved
none of it. `make pr-claim N=5835` asks by hand; `make pr-claim-test` covers
both gates, the blocking branches included.

**None of the three claim checks can run in the agent container, and all
three now say so.** They need `gh` to reach the tracker and `jq` to read the
claims out of the reply, and that container ships neither. So the check every
session is told to run printed `ok  proceed (could not ask)` — a line a reader
takes for a clean check — and two sessions then implemented one issue twice,
four repaired one red `main`, and two resolved one merge conflict, each pair
paying for a full required-CI run as well as the work (`#5934`). Each script
opens with a tool pre-flight now, in the `shellcheck: UNAVAILABLE` register
above and for the same reason: a check that did not run must not read as a
check that found nothing. The banner names the missing tool, says what went
unasked, and lists the by-hand questions — the open pull requests, the
issue's state, the claim comments. `scripts/lib/claim-tools.sh` holds it, so
one message serves all three scripts, and each suite drives it with the tool
masked off `PATH`.

`pr-claim.sh` arrived (`#6377`) pre-flighting `gh` alone while its own claim
reader ran a real `jq` filter, which is the half-checked state
`claim-tools.sh` exists for: with `gh` there and `jq` gone, the script blamed
the comments for a missing tool. It takes the shared pre-flight on the same
terms as its two siblings, and `post` keeps its own answer — a mode that owes
the caller a write exits non-zero rather than reporting a claim it never sent.

**The image is out of this repository's reach, so the rule is best-effort
there.** Nothing in this tree defines the container, exactly as with
`shellcheck` above (`#3830`) — the two wants are the same want and are
tracked together. Until the image carries them, a session without `gh` owes
the by-hand check and, more importantly, the claim comment: posting one is
the half such a session can still do, and it is what lets the next session
stand down rather than collide.

An eighth, `windows-check.yml`, is the only compiler in this project that
looks at a `#[cfg(windows)]` arm: `ci.yml` runs on `ubuntu-latest` and
`release.yml`'s matrix is two Apple targets and two Linux ones, so every
non-unix body in the tree — `rootfd.rs`'s and `durable_write.rs`'s string
resolvers, and the Job Object half of `exec::GroupKillGuard` (#3550) — was
code no toolchain here or in CI ever parsed. It runs
`cargo clippy -p stella-tools -p stella-runtime -p stella-core` on a Windows
runner, on the paths that reach those three crates — the shipping code,
deliberately not
`--all-targets`, because several `#[cfg(test)]` bodies import
`std::os::unix::fs::PermissionsExt` unconditionally and would fail the job on
a fixture rather than on the platform split. Those fixtures are #3497's
subject. `stella-core` is on the list because a Windows defect lands there as
a `std::path` assumption — a skill path separator was one — and because it
already compiled here as `stella-runtime`'s dependency, so naming it costs a
lint pass rather than a build. `stella-cli` stays out, as the crate most
likely to need real work before it compiles there. It then **runs** two
of them: `stella-runtime`'s `wrapper_socket` and
`wrapper_transport_limits`, which stopped being `/bin/sh` scripts when #3497
gave the crate a portable in-tree plugin binary
(`crates/stella-runtime/tests/fixtures/wrapper-plugin-fixture.rs`). That is the
Windows path being run rather than argued — the socket's stdio exchange, its
`env_clear()`, and the Job Object group kill #3550 added, which shipped with
"it compiles" as its whole evidence. A target list rather than the whole
suite, because the rest of it is still `#![cfg(unix)]` and a green over
nothing is worse than no green. Not a required check, and its own file rather
than a job in `ci.yml` for the reason `wire-schema.yml` has one — a Windows
runner is minutes a diff touching neither crate has no use for.

Its first run paid for itself: `git checkout` failed before the build, on
`crates/stella-cli/src/config/aux.rs` — `AUX` is a Windows device name, so
the repository was unclonable there and had been for as long as that module
existed. `reserved-paths` (`scripts/check-reserved-paths.sh`) is the fast
half of that finding, because a failed checkout reports one bad path per run
and there were two.

`windows-check.yml`'s other leg is `macos-check.yml`, same shape and the
same reason: `crates/stella-cli/Cargo.toml` carries a
`cfg(any(target_os = "macos", target_os = "windows"))` dependency table for
`cpal`, the microphone-capture crate `command_deck::voice` needs (ADR 0020),
and `ci.yml`'s `ubuntu-latest` job never resolves it. `release.yml` does
build macOS targets, but only on a tag push, well after a PR has already
merged — so a dependabot bump to `cpal` merged with `main` broken on macOS,
with nothing in the required check having ever compiled it. This job runs
`cargo check -p stella-cli --all-targets --locked` on `macos-15`,
path-triggered on `crates/stella-cli/**`, `Cargo.lock` and the workspace
`Cargo.toml`. Not a required check.

A ninth, `rebase-replay.yml`, is the only check here that reads a branch's
**history** rather than its tree, and it exists for a composition hazard the
shared-cell paragraph above does not cover: **rebasing a stale branch can
silently revert somebody else's change** (#4979).

Two branches make the same edit to one file — which a mechanical sweep split
across several pull requests does by construction. Branch B then undoes its
copy, so B's tree matches base and `git diff base -- <file>` is empty: B reads
as never having touched the file. Once A lands, rebasing B onto the new base
deduplicates B's edit (`warning: skipped previously applied commit`) and keeps
B's undo. The inert pair becomes a bare revert of A's change, B's diff for that
path goes from empty to a live revert, and it squash-merges cleanly. Merging B
*without* rebasing is safe, which is what makes this a rebase hazard rather
than a merge one — and this repository rebases constantly, because branches go
stale behind required checks. It happened to #4954 against #4951, and
`check-rebase-replay.sh` fires on #4939's merged head today.

**A path can drop out of the branch's diff for two reasons, and only one is
this hazard.** The branch removed it — an edit undone, or a file created and
deleted. Or the base branch renamed or deleted it and the branch absorbed that
through a merge, which is the ordinary way a long-lived branch survives a
refactor. Tree state cannot tell them apart: a file the branch created and
deleted is absent at the merge base and at the head, exactly like an inherited
rename. What differs is who removed it, so the guard asks that instead — a
suspect is dropped only when it is gone at the head *and* no non-merge commit
of the branch's own deleted it. An inherited removal is not in the range at
all, because merging the base advances the merge base past it. The record-plane
extraction is what forced this: it fired the guard on every open branch that
had correctly followed the move, and the printed remedy would have charged each
one a history rewrite for a hazard that was not there.

**The remedy is to flatten**, so the path is absent from the branch's history
rather than present as an edit and an undo. The branch's tree is identical
either way, so flattening costs nothing and the guard offers no
acknowledgement. `make rebase-replay` asks by hand;
`make rebase-replay-test` covers it, and reproduces the rebase itself so the
hazard is demonstrated rather than asserted. Its own workflow because ci.yml's
guards job checks out at `fetch-depth: 2` — right for `check-deleted-tests.sh`,
which compares two trees, and useless for a question about every commit on a
branch.

**A partition can also split something atomic**, which per-pull-request CI does
catch — each branch fails on its own — but only after the plan is already
wrong. `crates/stella-serve/src/accept.rs` and
`crates/stella-observatory/src/accept.rs` are byte-identical duplicates whose
`the_two_copies_of_this_policy_have_not_drifted` compares them with
`include_str!` from **both** crates, so a per-crate split of a repo-wide sweep
put one copy in #4951 and the other in #4954 and reddened both. Before
partitioning by crate, directory or owner, ask whether anything in the set has
to change atomically. `rg -l 'INTENTIONALLY DUPLICATED'` names today's only
such twin.

A tenth, `lock-recheck.yml`, re-asks one pre-merge question after `main`
moves. `ci.yml` checks out `refs/pull/N/merge`, so its `Cargo.lock` step
already reads the merge result — but the merge GitHub computed when the pull
request last changed, and `strict` is off, so a green check outlives the tip it
was true of. On 2026-09-06 a release sync bumped every version at 09:51, a
branch adding the `stella-learn` crate merged at 09:59 with a lock entry at the
old version, and every `--locked` build on `main` broke (`#5939`). Nothing was
wrong with either tree. `scripts/recheck-lock-compositions.sh` runs on a push
to `main` that writes the lock or a manifest, merges each open pull request
head into the new tip, and runs `ci` again on the ones whose merged lock stops
resolving. The new run reports under the same name on the same commit, so the
required check goes red and the merge waits. A pull request that writes no lock
is skipped without asking, which is what bounds the cost. It fails open at every
unknown. `scripts/check-merge-lockfile-sync.sh` is the shared question, asked
from all three sides now — the sweep, `ci.yml`'s pull request step, and
`auto-tag.yml`'s own merge, which asked it of the sync branch alone until `#5943`.
`make merge-lockfile-sync` asks by hand; `make merge-lockfile-sync-test` and
`make recheck-lock-compositions-test` cover both, the two-branch collision
built rather than described.

An eleventh, the `branch-drift` job in `release-reconcile.yml`, asks a
question about branches rather than releases or locks: is a merged pull
request's branch still on origin, and has it moved past the commit that was
actually merged? GitHub most often deletes a pull request's branch when it
merges. A branch still there and ahead of its own merge means somebody pushed
to it afterward. That work is not part of any pull request and is not on
`main`. That is exactly what happened to `fix/arenabench-dind-host-netns`:
seven commits landed on the branch after GitHub recorded its merged head,
survived nowhere but a local clone and a runner image built from the branch,
and the loss stayed invisible for two days. The job runs hourly beside the
`reconcile` and `tap` jobs that `RELEASING.md` describes. It checks every
branch on origin, however long ago its pull request merged. For each drifted
branch it reports the name, the PR number, the commit that merged, and the
branch's live tip. It skips the release bot's `bot/version-sync`, which stays
on origin after each merge because the next release reuses it. It also skips
a pull request from a fork, whose branch lives in the fork.

**After a pull request merges, its branch is dead.** Do not push more commits
to a branch once its pull request has merged, even to the same lane or issue.
Open a fresh branch from `main` instead. A branch that keeps receiving
commits after merge is invisible to review and to CI, and is one deletion away
from losing whatever it carries; `branch-drift` above catches it only if it
runs before that deletion happens.

**A stacked PR's evidence is the same CI run — but confirm it started.** No
workflow's `pull_request:` trigger carries a `branches:` filter (`push:`
triggers do, and only for the workflows above's own post-merge behavior), so a
PR whose base is another branch rather than `main` is meant to start the same
required contexts as a `main`-based one, and normally does: a throwaway PR
opened against a fresh non-`main` base on 2026-09-05 started `ci`, `msrv`,
`docs-guards`, `file-size`, `guard-self-tests`, `dependency-review`,
`duplicate-claims`, `rebase-replay`, `main-red-hold`, `bench`, `empty-diff` and
`dod-check` within 20 seconds of opening.

It did not always. A PR based on `fix/4917-observatory-plugin-skills` once
started only `cla` (`pull_request_target`) — every `pull_request`-triggered
workflow never ran at all, nine days before the throwaway PR above proved the
opposite. `gh api repos/<repo>/commits/<sha>/check-suites` is what tells the
two apart: for that PR's head commit, across its whole time on a non-`main`
base, GitHub created exactly three `github-actions` check suites (two `cla`
runs and one manually dispatched `ci`) and none for `ci`/`msrv`/`file-size`/the
rest — the `pull_request` event was never delivered for those workflow files,
so there was nothing to fail or even skip. Closing and reopening the PR did
not recover it. No repository setting explains it: `actions/permissions`
allows every action, and this repository's one ruleset targets only the
`main` branch — so treat it as a rare platform gap rather than a policy, and
use the check-suites query above to tell the two apart if it recurs.

**If `gh pr checks` on a stacked PR shows only `cla`/`Sourcery review`, its CI
evidence has not started yet — a hand-run `workflow_dispatch` of the missing
workflow is not a substitute**, because it runs the branch head rather than
the merge commit that would actually land, which is exactly the gap a
hand-dispatched stand-in left open the day this was first observed. Push a
new commit (a fresh
`synchronize` event is a second attempt) or wait for the branch this PR is
stacked on to merge and retarget it at `main`, which is what produces a real
run.

**Cite a document by its id, not its path.** Every document under `docs/` that
anything cites carries frontmatter with a stable `id`, and a citation names that
id — `doc:context-reuse §4`. Moving the file cannot break it. A document with no
`id` is deliberately not citable; `make doc-adopt DOC=…` gives it one. Legacy
path citations still work and repair themselves: `docs/manifest.json` records
id → path, so `make doc-links-fix` repoints them after a move. Anything outside
this repository is cited by URL. See `docs/README.md § How to cite a document`,
and `make doc-report` for what has gone stale.

This replaces two path-based guards (`check-normative-home.sh`,
`check-doc-citations.sh`) that were brittle in exactly the way their subject
was, and that only ever read Rust comments — 16 dead markdown-to-markdown links
had accumulated underneath them.

Four rungs, each a superset of the one above:

| Target | Runs | Honours `CARGO_SCOPE` |
| --- | --- | --- |
| `make guards-fast` | the toolchain-free guards + `lockfile-sync` + `fmt --check` — nothing compiles at all | — |
| `make guards` | ...plus `wire-schema`, whose two schema exporters do compile | — |
| `make check` | ...plus clippy — `lint` and `lint-schema`, both. No rustdoc at all | clippy |
| `make gate` | ...plus rustdoc and the tests — `doc-warnings` and `doc-warnings-schema`, both | clippy, rustdoc, test |

A `-schema` step and its base step move together across `check`. Both run
there, or neither does. That rule went unwritten, and it broke: `lint` ran
at `check`; `lint-schema` did not. So `GATE=fast git push`, and a hand-run
`make check`, never reached the three `schema`-gated crates. A broken
import there passed here and failed only in CI.
`schema-tier-parity` (`scripts/check-schema-tier-parity.sh`) now holds every
such pair to that rule. It reads `GATE_STEPS`/`CHECK_STEPS`, so a future pair
that splits the same way fails here first, not in CI. `doc-warnings-schema`
stays `gate`-only on purpose, paired with `doc-warnings`: at `check`, rustdoc
never runs, for either feature set.

`doc-warnings-schema` also wipes the doc output before each run
(`cargo clean --doc`). `cargo doc`'s own freshness check can call a stale
prior run "up to date" — and print nothing — even after the source changed.
That let a broken doc link in `stella-plugin` pass a local
`make doc-warnings-schema`, and show up only after a hand-run
`rm -rf target/doc`.

That clean takes no package filter — cargo refuses `--doc` alongside `-p` —
so an unscoped one empties the whole `target/doc` tree, `doc-warnings`'
workspace rustdoc included, and every later gate run rebuilds it. The scope
cargo does offer is the target directory, so this step builds and cleans
under its own `CARGO_TARGET_DIR` (`target/doc-schema`) and touches nobody
else's cache. `schema-tier-parity` holds that rule beside the rung one:
a recipe line running `cargo clean --doc` without `CARGO_TARGET_DIR` on it
fails the gate, because dropping the variable leaves a command that still
works and quietly costs everyone the cache.

**Every rung needs `shellcheck` on `PATH`, and it is not vendored.** It is the
gate's one external binary, so a machine or container image without it stops at
that step on the lowest rung — `make guards-fast` included, despite compiling
nothing. The step refuses out loud rather than passing (`shellcheck:
UNAVAILABLE — THIS STEP DID NOT RUN`, #3615), because a lint that did not run
must not read as a lint that found nothing. `./scripts/setup-dev-env.sh --check`
reports it with the rest of the tooling, and the target itself names the install
command for each platform. #3830 is where "the image agents run in should carry
it" is tracked — that image is not defined in this repository, so nothing here
can install it.

**The pre-push hook is off on this machine.** Every mention of the hook below
describes a clone where a contributor installed it with `make hooks`. On this
machine CI runs every rung, and nothing runs at push time.

`guards-fast` is not a rung you choose by hand; the pre-push hook picks it for
a push that reaches no crate *and* cannot have touched the wire contract — a
website-only or workflow-only push, which used to pay for a cargo build it had
no use for (#1439). `wire-schema` is conditional there, never dropped:
`docs/wire/` is generated and committed, so a hand-edit to it still takes the
dearer rung, and `.github/workflows/wire-schema.yml` covers the same paths
server-side because `ci.yml` ignores `docs/**`.

`CARGO_SCOPE` narrows only the compile tiers, and defaults to `--workspace`, so
`make gate` and CI are unchanged unless a caller asks for less (#1135):

```bash
make gate CARGO_SCOPE="-p stella-cli"   # that crate and its dependents
make impacted RANGE=origin/main..HEAD   # what the hook would pick for your branch
```

The global guards are never scoped: a 1500-line file or an unpinned action is a
fact about the repository, not about a crate.

`no-scratch` runs first because it costs milliseconds: it asserts no tracked
file matches a `.gitignore` rule. **Session scratch must never reach the
remote** (#448) — your reflections, plans, repro trees, and memory files stay
on your disk. Add the ignore rule *and* `git rm -r --cached` the path, because
git honours ignore patterns only for paths it is not already tracking. A
failure can also mean an ignore rule is too broad to accept new files; the
script's output tells you which case you're in.

**`make hooks` is not run on this machine.** On another clone it installs a
`pre-push` git hook (`core.hooksPath=.githooks`) that runs `make gate`
automatically on every push and aborts the push if it fails. The point is
*when* it fails: on your machine,
in thirty seconds, instead of an hour into `ci.yml` and a review round-trip.
It is advisory and per-clone (bypassable with `SKIP_GATE=1 git push` or
`git push --no-verify`), so it complements the required server-side checks
rather than replacing them. Before 2026-09-02, `enforce_admins` was off, so an
admin or auto-merge could still land gate-failing code, and the hook was the
only thing that caught that on the author's push. That gap is closed:
`enforce_admins` is on, an admin cannot merge past a red required check, and
branch protection is the backstop rather than the hook. `main-red-hold.yml`
now blocks the merge it once only reported, because `main is not
known-broken` and `gate steps no other workflow runs` both joined the
required contexts in the same change. It is also the only place some guards
run for long stretches:
`wire-schema` lived only in `make gate` until #1185 merged with stale generated
artifacts. When Actions is unavailable entirely (an org billing hold has
happened before — see RELEASING.md's local-release path), it is the only gate
running at all.

All of which holds only in a clone where `make hooks` has been run, and an
uninstalled hook announces itself in no way at all: `git push` simply runs
nothing and says nothing. So every rung of the ladder below ends by checking
`core.hooksPath` and printing a notice when it is not `.githooks`
(`scripts/check-hooks-installed.sh`) — silent when installed, and never a
failure, because it is a fact about the clone rather than about the change.
That is the cheap half of #3887 (#3932, #5587): the expensive half — whether
an admin merge past a red required check is permitted at all — is decided
now. `enforce_admins` is on, so it is not permitted, and branch protection
enforces that rather than any file in this tree.

The hook derives `CARGO_SCOPE` from the pushed diff via
`scripts/impacted-crates.sh`, so a change confined to one crate compiles and
tests that crate and its dependents rather than every member (#1135). It
widens to the whole workspace for a push to `main`, a tag, a diff touching a
workspace-root manifest / `Cargo.lock` / a build script / the gate machinery,
and for anything it cannot narrow with confidence. Two escape hatches sit
*above* `SKIP_GATE`, because the choice under time pressure should not be
binary:

```bash
GATE=fast git push       # make check — guards + fmt + clippy, no rustdoc, no tests
GATE=full git push       # the whole workspace, whatever the diff says
SKIP_GATE=1 git push     # nothing at all (emergencies)
```

`make impacted-test` covers the scoping rules; it is hermetic and deliberately
not part of `gate`.

The same diff also decides whether the hook runs `make bench-test` — the Python
bench suites, which are gated by `.github/workflows/bench.yml` and are not a
`make gate` step because they cost minutes. The hook selects on that workflow's
own scope filter, read from it by `scripts/bench-suites.sh filter` rather than
copied, so a push touching `bench/**`,
`crates/stella-model/src/catalog.rs` or the workflow itself runs them before it
leaves the machine. `GATE=fast` skips them out loud, on the same "no tests"
contract it applies to cargo. This existed nowhere until #2847: the workflow ran
seven pytest suites, `make bench-test` ran three, and `main` went red on
2026-08-11 on a deterministic failure in the arenabench suite (in-tree then,
ejected to its own repository since — #2380) with no local command that would
have caught it.

Supply-chain checks run as a separate CI job: `make supply-chain` (or
`cargo deny check advisories bans sources licenses`). All four are real
gates. (The CI job is still named "cargo deny + cargo audit" to match main's
branch-protection required check, even though cargo-audit itself was dropped
in #919 — cargo-deny's `unmaintained`/`yanked` settings are a strict superset
of what it added.) The license gate matters more than it looks: the workspace is
AGPL-3.0-only and dual-licensed, so a dependency carrying any further
restriction (non-commercial clause, field-of-use limit, or no license at all)
breaks both AGPL redistribution and the commercial track. **If `cargo deny`
rejects a new dependency, drop the dependency — do not widen the allow-list in
`deny.toml` without a licensing decision.**

**CodeQL reads the code, and it stays advisory.** `.github/workflows/codeql.yml`
runs it over rust, python, javascript-typescript and the workflow files. Its
header carries the two things a later session needs: why it is not a required
check, and the three shapes `rust/cleartext-logging` gets wrong here — a
correlation id read as a session token, a guard read as a leak, and a keyboard
key read as a cryptographic one. Every alert that rule had open was read
against the code and dismissed with its own written reason, in `#6388`. Read
that header before you dismiss a new alert, and before you assume a new one is
noise.

---

## Architecture: ports, not direct dependencies

The central architectural invariant. Every design decision in the codebase
flows from this. If a PR breaks one of these, it will be asked to restructure
regardless of how good the feature is.

**This is the normative home.** The invariants are stated here and nowhere else;
`CONTRIBUTING.md` and `README.md` point at this section rather than restating it
(they used to carry their own copies, which had already drifted — one dropped
#8 entirely). **The numbering is an address:** Rust doc
comments, runtime error strings, and crate READMEs cite these by number, so
inserting or reordering an entry silently repoints every one of those citations.
Append; do not renumber. `scripts/check-invariants.sh` enforces both halves.

1. **Ports, not direct dependencies.** `stella-core` never imports a provider SDK, a
   filesystem API, or a terminal library. Models go through the `Provider`
   trait (`stella-protocol`), tools through `ToolExecutor` (`stella-core::ports`).
   A new vendor or tool is an adapter, never a rewrite.
2. **No I/O in the engine.** Decision logic (compaction, eviction, loop
   detection, budget, skill selection, hook matching) is plain synchronous
   functions over owned data inside `stella-core`. That's what makes it
   property-testable. Anything that spawns processes, reads files, or hits the
   network belongs in `stella-tools`, `stella-model`, `stella-cli`, or
   `stella-store` — injected as a port/trait, not called directly.

   Enforced by `scripts/check-core-no-io.py` (`make core-no-io`), which
   reads the crate's shipping source — `#[cfg(test)]` bodies, `tests/`
   directories and `tests.rs` files stripped — and its `[dependencies]`.
   Three questions. A **floor**: no line names the filesystem, a process,
   the network, the environment, a standard stream, the wall clock
   (`SystemTime::now`), a thread sleep, tokio's timer, a hidden clock read
   (`.elapsed()`), an entropy source, or a print macro, and no dependency
   is an I/O or entropy crate (`tokio` may take only `sync`, `macros` and
   `rt` — not `time`). There is no baseline for the floor: the tree has
   none and gains none. A **ratchet**: `Instant::now()` reads are counted
   per file in `scripts/core-no-io-baseline.txt`, down-only, because the
   monotonic clock is ambient state a replay cannot reproduce even though
   it is not I/O. The count reached zero on 2026-09-10 and
   `make core-no-io-update` refuses to add a file or raise it, so any read
   fails. The engine's time comes through one port, `retry::Sleeper`: `now`
   for every deadline and every elapsed time, `sleep` for every wait, and
   `retry::bounded` — the port's sleep racing a call — for every timeout.
   The guard was written on 2026-09-09 over two breaches this rule had
   carried unread: the retry ladder drew its jitter from `rand::rng()`, and
   the hook bus stamped every event from `SystemTime::now()`, while each
   file's header said the crate reads nothing directly. Both take a port
   now — `retry::Sleeper::jitter` and the `Clock` handed to
   `bus::HookBus::new`.
3. **Zero telemetry egress by default.** Community/default Stella sends no
   telemetry anywhere; model-provider traffic remains the normal network
   exception selected by the user. The sole additional egress is an explicitly
   enrolled Oxagen Enterprise managed mode: a signed org-managed document may
   authorize a minimal operational rollup to one exact allowlisted HTTPS sink,
   and only while the process-free execution authority is active. Prompts,
   paths, tool payloads/results, reasoning, errors, git state, memories, rules,
   and local identifiers are never exportable. Update checks and anonymous
   analytics remain prohibited.

   This is **enforced, not assumed** — `crates/stella-store/src/content_free.rs` holds
   the reviewed allowlist of hub `telemetry` columns and a sentinel harness
   every egress encoder registers with. Adding a hub column, or a key to an
   encoder, fails `make gate` until the allowlist is edited in the same PR, so
   a human has to answer "is this content?". A new encoder implements
   `ContentFreeEncoder` and joins `registered_encoders()`; an unbuilt drain
   format is a declared gap in `DRAIN_FORMATS`, not a silent omission. A leak
   here is a privacy incident, not a bug.
4. **Serde-first.** Every type crossing a crate boundary round-trips through
   `serde_json` byte-for-byte. Add a round-trip test when you add a type to
   `stella-protocol`.
5. **Typed errors, no panics.** Library code returns typed, named errors —
   never a bare `String`, never `.unwrap()`/`.expect()` on runtime data
   (network payloads, tool arguments, parsed source files are all runtime
   data). `unwrap` is fine in tests.

   **"Library code" is the literal thing: a crate that exposes a `src/lib.rs`.**
   `stella-cli` is a binary — it prints a message and exits, so a `String`
   there is the finished product, not an unnamed error. That was left implicit
   long enough to matter in both directions: an audit read all 421 of the CLI's
   `Result<_, String>` signatures as violations and reported a number five
   times the real one, while the genuine violations sat unchallenged because
   the rule looked hopeless to enforce.

   The test for whether a `String` is a defect is **whether a caller has to
   branch on it**. `crates/stella-runtime/src/error.rs` states the case, and had
   been quietly documenting this rule's own breach for as long as it existed: a
   session-create failure must tell a bad model slug (the caller's fault, a 400)
   from a misconfigured host (a 500), and a caller reaching that answer via
   `err.contains("model")` is parsing prose. Variants make the decision
   possible; a string makes it a guess.

   Enforced by `scripts/check-typed-errors.py` (`make typed-errors`), which
   fails the gate on a `pub fn` in a library crate returning
   `Result<_, String>`. It is a **down-only ratchet**
   (`scripts/typed-errors-baseline.txt`), for the one reason a ratchet is ever
   legitimate here: the rule predates the guard, so the baseline records a debt
   that already existed rather than granting new permission. It refuses to
   raise a count — `make typed-errors-update` errors rather than write a bigger
   number — so the only way past it is to type the signature. It is meant to
   reach empty; the remaining 43 conversions are tracked in #2392, and adding a
   crate to that file to turn the gate green is the expedient CLAUDE.md forbids.

   Internal (`pub(crate)` and private) helpers are deliberately **not** covered:
   the hazard is a caller that cannot branch, and those have no callers outside
   the crate that wraps them. Widening the guard to them is a separate
   judgement, not an oversight.
6. **Budget aborts at safe boundaries only** — never mid-tool. `run_turn`
   consults the budget guard only between model calls, never interrupts a
   tool in flight.
7. **Byte-stable prompts.** Anything that feeds the system prompt must be
   deterministic — prompt-cache hits are a feature, and nondeterminism there
   is a cost regression. Memories are loaded once per session and concatenated
   in sorted filename order; recalled context rides as a volatile message
   *after* the stable prefix (see `crates/stella-cli/src/agent/prompt.rs::build_system_prompt`
   and `crates/stella-cli/src/memory.rs` for the L-E8 discipline).
8. **Provider feature parity is declared, not assumed.** Providers diverge
   in sneaky ways, and this is guarded on **six axes** today in
   `crates/stella-model/src/provider_parity.rs`:
   - **`CachePosture`** — how the prompt cache is engaged/observed
     (Anthropic's cache is explicit opt-in; DeepSeek spells its cache-hit
     telemetry differently; OpenRouter needs a request-root `cache_control`
     plus a sticky `session_id`).
   - **`ReasoningPosture`** — how reasoning/thinking is controlled on the
     wire (`Controllable`/`FixedOn`/`FixedOff`/`Unsupported`). Only Z.ai
     (`thinking`), OpenRouter (`reasoning`), Anthropic/Gemini/Vertex
     (thinking budget / `thinkingLevel`), OpenAI and now xAI
     (`reasoning[_]effort`) honor a pinned effort; the shared adapter drops
     it for `Unsupported` providers (bedrock/deepseek/local) — and a pinned
     effort against one surfaces a one-line boot notice, never a silent drop.
   - **`StreamFallbackPosture`** — how a provider recovers when its
     streaming path is broken (a stream hung before its first byte, or a
     200 with an empty stream). Every streaming dialect arms a bounded
     per-session latch and re-issues the retried attempt as a unary request
     — the shared chat-completions adapter first (#2686), then Messages,
     Responses and `generateContent` (#2746). Bedrock is already unary, and
     that row names a witness like every other (#4557): "no stream to fall
     back from" holds only while the single unary path classifies its own
     read-bound expiry as terminal rather than as a retryable transport
     fault, which is #547's retry storm.
   - **`OverflowPosture`** — whether this provider's context-overflow
     rejection is recognised as one, so the engine's reactive recovery
     fires instead of aborting the turn (#2680). `Detected` names the wire
     signature *and* the test proving that exact body shape classifies as
     `ContextOverflow` (Anthropic's `prompt is too long: N tokens > M
     maximum`, OpenAI's `context_length_exceeded`, …). `BestEffort` is a
     declared gap, not a silence: errors still funnel through the shared
     classifier, so an overflow phrased in a detected dialect is caught
     opportunistically and anything else degrades to a safe unrecovered
     abort. Verifying the real wire shape upgrades the row.
   - **`OutputBudgetPosture`** — whether this provider refuses the
     *requested output ceiling* rather than billing what is spent, and
     whether that refusal is recognised, so the engine clamps
     `max_output_tokens` and re-asks instead of aborting the turn. It
     diverges hardest at the gateways: a gateway prices the request against
     the ceiling the caller asks for, so OpenRouter refuses a 128K ask
     (`can only afford M`) against a balance that would fund the real call
     several times over. `Detected` today for `openrouter` alone, witnessed
     on its exact recorded body; every direct vendor is a declared
     `BestEffort` gap. Unrecognised, this failure killed three benchmark
     runs outright.
   - **`ParallelToolCallPosture`** — whether several tool calls ride one
     assistant message (#4163). The engine dispatches consecutive read-only
     calls concurrently and the system prompt asks the model to use that
     ("send independent tool calls together"), so both halves of the working
     surface already depend on this — and nothing declared it or tested it.
     Alone among the axes it records **two** facts, because they have
     different kinds of evidence and collapsing them would let a row claim
     more than it can show: `ParallelAdmission` is about a vendor's live API
     and can only be settled by *observing* a run, while `fan_in_witness` is
     about this tree's own adapters and is settled by a wiremock test — which
     every row names, gap rows included. `DefaultOn` today for `openrouter`
     and `zai`, each citing a census of this repository's own store.db
     (grouping `tool_start` events by the preceding `step_manifest`); the
     other eight are `Undetermined` rather than assumed to match a sibling
     dialect. The measurement is also what decided the fix: both settled
     routes already emit parallel calls in volume with **no opt-in ever
     sent**, so no `parallel_tool_calls` request field was added.

   Each provider id declares a posture on **every** axis and, for a
   controllable/opt-in/implicit/fallback posture, names the **witness test**
   proving it on the wire. Tests enforce each matrix from both sides: `stella-cli`'s
   config tests fail if a seeded provider lacks a row on any axis, and
   `stella-model`'s parity tests fail if a row's witness test no longer
   exists. Adding a provider — or a new divergent feature axis — means
   updating the matrix in the same PR. Born from a real defect: OpenRouter
   ran Claude models with ZERO prompt caching for months because nothing
   enforced the cache axis; the reasoning axis was added after the same
   silent-drop shape recurred for pinned `effort`.
9. **Tool-first, single-purpose.** Every capability the agent has is a tool,
   and a tool does exactly one thing. A parameter may *scope* the operation
   (a key, a path, an offset); it may never *select* the operation —
   `update_task(delete=true)` is two tools wearing one schema and gets split
   (`edit_task` + `delete_task`). Enforced at review for two reasons: the
   model decides whether to call a tool on `ToolSchema::description` alone,
   and a two-verb tool teaches neither verb well; and per-tool policy
   (`tools.<name>` toggles, the `command.started` gate) must be able to
   withhold the destructive verb without withholding the benign one. A read
   tool with a mutating arm also cannot declare `read_only` honestly, which
   corrupts the engine's concurrency contract. The scratch state plane
   (`save_state` / `get_state` / `list_state` / `delete_state`) is the
   reference shape.

   **The forge tools are the bounded exception, and `doc:adr/0044-a-forge-tool-groups-verbs-over-one-object`
   is what bounds them.** `pull_request` and `issue` each carry several
   verbs under one `action`, because a schema rides the byte-stable prefix
   (`invariant 7`) on every call of every session and eleven of them is a
   standing cost. The record states the four conditions that let a tool
   group this way: one object named by one key, no read-only action so
   `read_only: false` describes every arm, one `ACTIONS` list that the
   schema enum and the unknown-action error both read, and a policy asked
   per action. That last one is how the second reason above is met rather
   than waived: `ToolPolicy::allows_action` takes a `"<tool>.<action>"` key,
   so `"pull_request.merge": "off"` withholds one verb and leaves the other
   five running. It can only narrow, because it asks `allows` first. Nothing
   else in the tree groups verbs, and a candidate whose actions take
   different objects is two tools.
10. **Every emitted signal names its consumer.** An `AgentEvent` variant that
   nothing reads is allowed, but only as a **declared, issue-cited gap** —
   never as a silence nobody noticed. The ledger is
   `crates/stella-protocol/src/event/consumers.rs`: one row per wire tag, each
   declaring a `ConsumerPosture` (`Behavioral` names the code that branches on
   it, `Surfaced` names the surfaces that select it, `RecordedOnly` and
   `Unclassified` each cite the issue where the gap is being decided). The
   rows are generated from the same table as `KNOWN_TYPE_TAGS` and
   `type_tag()` (`crates/stella-protocol/src/event/tags.rs`), so adding a
   variant without declaring what consumes it is an `E0004` — a build error,
   not a red test (#2730). `MAX_UNCLASSIFIED` is a down-only ratchet on the
   unaudited backlog.

   Born from a repeated real defect, every instance of which was found by a
   bench run paying for it rather than by a test: `flip.json` written with
   nothing reading it (#1536); `verify_done` confirmations tallied but not
   feeding the halt, which cost `solved_then_timeout` four times on one
   certification panel before #2661 wired it; the flip transition still
   emitting nothing durable, so a shipped halt cannot be measured in the
   field. This is invariant #3's discipline pointed at consumption instead of
   egress — a reviewed table plus enforcement from both sides (#2701).

   What it does **not** prove: that a `Behavioral` row's `site` still points
   at live code. That string is prose for a reviewer. The enforced half is
   totality (by the compiler) plus issue citation and posture coherence (by
   test) — enough to make a PR author answer "what reads this?" before the
   merge.
11. **Every way Stella changes itself is declared.** Stella evolves through
   several object classes — framework, memory, skill, tool, workflow, model —
   and each one used to answer "when may this change, on what evidence,
   published by whom, and how is it undone?" in a different file or nowhere.
   The ledger is
   `crates/stella-parity/src/evolution.rs`: one row per surface, declaring a
   posture, a timing, an impact class, a rollback artifact, and — for a live
   posture — the witness test proving the surface can actually be changed.
   `EvolutionSurface` and its rows are generated from one macro table, so a
   surface with no row does not compile.

   The `evidence` and `authority` columns are **not stored**. A row declares
   what a wrong change to it can break (`ImpactClass`), and the required
   provenance grade and publication authority are read out of
   `crates/stella-protocol/src/provenance.rs`. One policy, read in two places,
   with no second copy to drift (#2780, #2782).

   That policy is the other half of this rule, and it says that
   **aggregation never promotes evidence**. N model critiques agreeing remain a
   model critique; only re-deriving a claim against a stronger source moves it.
   A prompt hint may be trialled from a mined trajectory, and a blocking guard
   or an executable tool needs deterministic proof plus a person — because
   those two break a teammate's session, and blast radius is what the grade
   rations. #2569/#2570 is why vote-counting is not an alternative: ablating
   the verifier turned every run into a PASS and the count never noticed.

   What it does **not** prove: that a live path actually asks the gate before
   publishing. The ledger declares the terms and the policy can answer them;
   wiring `authorises` into each publication path is tracked separately, and
   the rows say plainly where today's evidence falls short of what they
   require.
12. **`stella-core` holds the step path.** A module that lives there is one the
   engine reaches — from `driver`, `step` or `ports`, transitively, through
   paths it actually names. Anything else is in the crate because somebody put
   it there, and belongs in its own.

   Reachability from the **crate root** is not this: `search.rs` is reachable
   from `lib.rs`, which is why `module-reachability` passes on it, and how a
   15k-LOC subsystem lands here behind a `pub mod` line. That is how the
   record plane arrived, and it has since left for
   `stella-records` (#5113, #5117); the learning plane left for
   `stella-learn` the same way.

   A `#[cfg(test)]` reference does **not** count. A subsystem the engine
   touches only from its own tests is a subsystem the engine does not need —
   that is what made the whole skill catalog look like engine code while the
   step path only ever called the invocation vocabulary beside it.

   Enforced by `scripts/check-core-reachability.py` (`make core-reachability`),
   a **down-only ratchet** over `scripts/core-reachability-baseline.txt`. The
   baseline records the residents that predate the guard, so it lands green;
   `--update` refuses to add an entry, so a red run is cleared by moving the
   module or by making the engine genuinely use it, never by recording it. It
   is meant to reach empty, and each eviction under #5113 deletes a line.
---

## The definition of done: witness tests

This repository holds every contribution to its own gate: a PR ships a test
that **fails on the old code and passes on the new**. That is
`CONTRIBUTING.md`'s contract for a change to *this* repo, and it holds
regardless of anything below — it is not what base Stella promises a user.

For a behavior change or feature, a PR should include a **witness test**:

- It **fails** on `main` without your change (the feature is genuinely absent).
- It **passes** with your change (the feature is genuinely present).

Tests are not run on this machine, so check it in CI. Push the witness test
alone and read the failing run, then push the change and read the passing
one. Pure refactors, docs, and CI changes don't need a witness — say so in the PR
template. If a witness is genuinely impractical (e.g. TUI rendering), explain
how you verified the change instead.

**What follows described the staged pipeline's own witness/verify machinery,
a different thing from the contract above — the built-in path this section
described has been deleted from this workspace (#3865, the last slice of
`docs/spec/pipeline-as-plugins.md` §7's extraction plan; see this branch's
history for the deletion itself). It is kept here, rewritten to the
post-removal state, because the *shape* it names — a demand-driven witness
stage, a flip oracle, a terminal verify ladder — is what
`doc:pipeline-as-plugins` §8 ports into `plugins/stella-witness`, the open
plugin shipped here, rather than reinventing. Vera is the paid superset
built on it.** Host-run verification is no
longer something Stella ships in-tree: `stella run --pipeline classic` is
refused outright (`crates/stella-cli/src/wrapper_plugin.rs`'s
`PipelineChoice::resolve`), and the three verification flags split two ways
in the same file's `reject_verification_flags_without_pipeline`:
`--keep-witness` and `--require-verified` are refused on every resolution,
because what they asked for was host-run machinery that no longer exists
here; `--test-command` is refused on the raw default and **passed through**
under `--pipeline <variant>`, where it hands the bound plugin's own
`[oracle]` a command to check against. Each refusal names `stella plugin
install` — an installed verification plugin — as the remedy rather than a
flag this repository ships. When such a
plugin is installed, `stella run --pipeline <plugin-id>` hands it the turn;
the plugin's own `[oracle]` runs the check and reports its evidence, which
Stella evaluates against the plugin's declared verdict rule and does not
re-run or re-check (see AGENTS.md's opening). What used to be host-run
mechanics — an independent model (never the worker) authoring the failing
witness test, tracking its fail→pass flip in a flip oracle, refusing to
credit the flip if the worker modified the witness files (tamper exclusion),
authored on demand once the warrant found something worth proving, ordered
by a `[wrapper]` manifest rather than hardcoded — is now the shape a
verification plugin implements on its own side of the wrapper socket, not
code this repository runs. `stella-cli`'s surviving glue for that surface
(the candidate-grant/tamper-watch minting logic a witness-flavoured plugin's
flip crediting depends on) lives in `crates/stella-plugin/src/candidate_grant.rs`
now, not in a deleted `stella-pipeline`.

**Verification itself buys no model call, and that constraint transfers to
the plugin path unchanged.** The witness *author* is the one verifier-tier
call a verification plugin spends, and it survives because it creates the
oracle rather than substituting for one — its test either goes fail→pass or
does not, and that is decided by running it. Everything downstream of a
plugin's evidence is meant to stay deterministic on the plugin's own side:
`ladder_decision`'s terminality — no arm escalates to a model — was the
built-in pipeline's own invariant (`LadderDecision`'s doc comment, historical
now that the enum shipped in the deleted crate) and is what
`doc:pipeline-as-plugins` §8 asks `plugins/stella-witness`, and Vera's paid
superset, to preserve as it ports the logic rather than copies it. This file
deliberately does not restate a variant
count for a type it no longer hosts, because a number copied into a second
file drifts — that happened once already while `LadderDecision` still lived
here (#3473) and is the reason to name the risk rather than repeat the
number. The model verdict and the distress-guidance call are gone (#2584),
structurally rather than by default — `Roster::apply` rejects both keys as
`NotAssignable`, so no configuration restores them; this holds independent
of the deletion above. See `website/content/docs/inference-pipeline.mdx` for
the historical stage flow and the plugin path that replaces it.

**A witness that no longer exists cannot fail.** Three times a PR has landed
that silently deleted a test another PR added to the same file hours earlier —
both branches green, the merge textually clean, git with no conflict to report
because one side simply does not contain the other's lines (#1976, and the same
shape in #1860). `check-deleted-tests` runs in CI on `pull_request` only,
because it is the one question here about *two* trees: it compares the base
branch tip against the merge result and names any `#[test]`/`#[tokio::test]`
that did not survive. Deleting a test is not forbidden — renames and deliberate
removals are ordinary — it just has to be **named in the PR description**, which
turns an invisible deletion into a sentence a reviewer reads. It is deliberately
not a `make gate` step: locally there is no second tree to compare.

---

## Fix over file — a finding is fixed in the PR, and filed only when it cannot be

The standing rule for every session, human or agent, and the companion to the
witness-test contract above: work is not finished while a defect you noticed
lives only in your head, a chat transcript, or a worktree that is about to be
deleted. The durable place for a finding is the fix itself, and the issue
tracker is the fallback, not the default.

- **Fix it in the PR you are already making.** A defect you can fix gets
  fixed, whether or not it is what the PR set out to do. Two unrelated fixes in
  one PR is fine; say what each one is in the description so a reviewer can
  read them apart. A PR that ships scaffolding wires it up in the same change
  rather than filing the wiring for later.
- **Defer to an issue only when a fix cannot responsibly ride the PR.** Three cases:
  it needs a decision only the maintainer can make; it needs a rig, a
  credential, or real spend; or it is larger than the session, so a partial
  fix would leave the tree worse than the defect. Say which case applies in
  the issue.
- **Log nothing that does not eat at a pillar.** An issue earns its place
  only if fixing it moves at least one of stability, reliability,
  maintainability, innovation, efficiency, or performance, and the issue
  names which. These are not issues: an open design question with no defect
  behind it (decide it in the PR, or record the decision as an ADR); a
  record of a choice already in effect; a measurement or bench run that
  cannot change a decision; a test for a path nothing reaches; bookkeeping
  about the tracker itself; and a follow-up the PR that would file it has
  already made moot.
- **Write every issue you do file as a handoff.** Assume the reader is a
  fresh agent with none of your session's context: state the problem, the
  files involved (paths, not descriptions), how to reproduce or verify, the
  constraints you already discovered (gates, invariants, related PRs and
  issues), which pillar it moves, and what "done" looks like. A one-line
  issue that needs your memory to interpret is a note to yourself, not a
  handoff.
- **Search before filing** (`gh issue list`, `gh search issues`) and link
  related issues instead of duplicating them. Reference the issues you filed
  from your PR description so what was deferred, and why, is auditable.

The judgment half of this rule — did you notice a defect and neither fix nor
file it — is not mechanically decidable, and the PR template asks a human.
Its most common *residue* is checked: `left-behind`
(`scripts/check-left-behind.sh`) fails the gate on a `TODO`/`FIXME`/`XXX`/
`HACK` in code that names no issue, because a marker with no `#1234` beside
it is by definition a thing left behind with no handoff (#1454). A marker
that names an issue is tracked work and passes. The fix is to fix the thing
the marker names; failing that, file the issue and reference it — never
delete the marker, and never add a baseline entry: that baseline started
empty and is meant to stay empty.

---

## Workspace layout — where a change goes

Every crate lives under the `crates/` directory (`crates/stella-core`,
`crates/stella-cli`, …; the two bench members stay under `bench/`); the
`members` list in the root `Cargo.toml` is the roll. The
one-sentence rule of thumb below routes you to the right one; **each crate's
own `README.md`** (linked from the table) then covers its boundary, layout,
invariants, gotchas, and extension recipe in depth. Read that before changing
code inside a crate you don't already know — its "Boundary" section answers
whether your change belongs there at all, and its "God files" section names
the files you must plan around (see below).

| You want to… | Crate | Notes |
|---|---|---|
| Change the agent loop (plan / retry / compact / budget / loop-detect / hooks) | [`stella-core`](crates/stella-core/README.md) | **No I/O allowed.** Decision logic only. Skills and rules live in `stella-learn`. |
| Add/fix a model provider (SSE, tool-call dialect, pricing) | [`stella-model`](crates/stella-model/README.md) | One file per adapter (`anthropic.rs`, `openai.rs`, `gemini.rs`, `vertex.rs`, `bedrock.rs`, `zai.rs`). Copy an existing adapter's shape. |
| Add/fix a built-in tool (`bash`, `read_file`, `edit_file`, `search`, `task_create`, `save_state`, `get_environment`, `pull_request`, …) | [`stella-tools`](crates/stella-tools/README.md) | Implement the `Tool` trait, register in `ToolRegistry`, declare one line in `stella-tool-facts`'s `catalog.rs`. The forge tools (`src/forge/`) reach a provider through a host-filled slot, because their adapters live a crate above in `stella-cli`. |
| Change the tool table, an operator's tool switches, the environment a child process must never inherit, or the index-readiness policy | [`stella-tool-facts`](crates/stella-tool-facts/README.md) | **Near-leaf: `stella-protocol` is its only workspace dependency.** Data and pure predicates about the tool surface, with no executor behind them — which is what lets [`stella-tui`](crates/stella-tui/README.md) draw a tool row, an approval card and an index hold without linking the code-graph index. `stella-tools` re-exports every item at its former path. |
| Change CLI commands, flags, or agent wiring | [`stella-cli`](crates/stella-cli/README.md) | This is the shipping binary. |
| Change REPL rendering / panels / keybindings | [`stella-tui`](crates/stella-tui/README.md) | Pure-fold ratatui REPL — the Command Deck, the default interactive shell on a TTY. The v2 redesign (`design/tui-v2/SPEC.md`) landed **in place**: its surfaces are `src/views/`, its palette is the `stella-tui-theme` crate, and `src/palette.rs` re-points the v1 names at v2 tokens. There is no `src/v2/` directory — an earlier plan for one was dissolved. |
| Change a **v2 colour, state glyph, or the wordmark** | [`stella-tui-theme`](crates/stella-tui-theme/README.md) | **A near-leaf: `ratatui` is its only dependency**, so every v2 surface can take it without cost. The v2 palette plus the hue clamp that holds it — gold must clear `g >= 0.78 r` or it is orange, grays must be neutral or blue-tipped or the scheme reads sepia — enforced as unit tests on the shipped table. Deliberately **not** a superset of `stella-tui::palette`: v1 is warm-neutral by design and v2's clamp rejects a warm gray outright, so the two coexist until each surface migrates. |
| Touch shared types crossing a crate boundary | [`stella-protocol`](crates/stella-protocol/README.md) | **Zero logic, zero I/O — types only.** |
| Resolve where `~/.stella` is — home dir, stella home, the user-tier data dir | [`stella-home`](crates/stella-home/README.md) | **A leaf with NO dependencies at all**, which is what lets `stella-store`, `stella-observatory`, `stella-cli`, `stella-model` and `stella-tools` all share it (the observatory must not link the store). Every resolver has a pure `resolve_*` half that reads no environment. |
| Parse/validate a plugin's manifest, or change the wrapper socket's **wire contract** — the request/response types a non-Rust plugin speaks (`before_turn`/`after_turn`, `EvidenceSet`, `VerdictRule`) | [`stella-plugin`](crates/stella-plugin/README.md) | **Near-leaf: `stella-protocol` is its only workspace dependency** (#3245 slice A; #3310) — pure parsing/validation over borrowed text, plus `src/wire.rs`'s serialized shapes (#3380, `doc:wrapper-socket` §2). The engine never learns plugins exist: the host binds these grants to the engine's gates, and `stella-core` must never depend on it. The one edge it does take is what lets it share `HookEvent` with the engine instead of mirroring it by hand. |
| Change the wrapper socket's **trait** — `TurnWrapper`, `admissible`, `judge`/`again`, the in-process/subprocess transports | [`stella-runtime`](crates/stella-runtime/README.md) | `src/wrapper/` (#3380, landed #3479, `doc:wrapper-socket`). Lives one layer above `stella-core` because `before_turn`/`after_turn` do I/O, which invariant 2 bans in the engine; consumes `stella-plugin`'s wire types rather than redefining them. It is reached four ways now: a `--pipeline` run, a goal round, a fleet attempt, and an auto-resolved plugin — see the crate's own README. |
| Change how a plugin is **installed, listed, removed, or trusted** — `.stella/plugins/` and `~/.stella/plugins/` resolution, install consent, the project-tier trust gate | [`stella-cli`](crates/stella-cli/README.md) | `src/plugin_cmd.rs` + `src/plugin_cmd/{roster,process}.rs` — renders `stella_plugin::consent_text` before anything executes, gates a cloned repository's plugins on `project_code_execution_trusted()` (#3509), and is the one place `LoopGrant::permits_hook`/`permits_point` get consulted against an installed manifest. |
| Decide whether a human is present to see/answer a mid-run prompt | [`stella-tty`](crates/stella-tty/README.md) | **A leaf with NO dependencies at all** (#3036) — one pure `human_can_answer(interactive_output, stdin_is_terminal, prompt_is_visible)`, which is what lets `stella-cli`'s approval prompts and `stella-model`'s credential prompt share one derivation without `stella-model` depending on `stella-cli` (invariant 1). |
| Read the real clock, wait on the real timer, or stand in for either under test, behind `stella-core`'s `Sleeper` and `Clock` ports | [`stella-time`](crates/stella-time/README.md) | **Near-leaf: `stella-core` is its only workspace dependency.** `TokioSleeper` (the engine's real sleeper and `now`), `WallClock` (Unix epoch, for a stamp another process reads) and `MonotonicClock` (one origin per process, for a span compared as a number), plus `test_util`'s `PausedSleeper` and `NoopSleeper` behind the `test-util` feature. One home, because `stella-serve` may not link `stella-cli` or `stella-runtime` and `stella-core` may not carry a timer (ADR 0042); `stella-core` tests against it through a dev-dependency cycle, the tokio / tokio-test shape. |
| Emit a diagnostic — a record explaining *why* the program did something | [`stella-diag`](crates/stella-diag/README.md) | **A leaf: `serde` only, so anything may depend on it.** Field values cannot hold a `String`, a `Path`, or model output — that is a compile error, not a review question. Design: [`docs/spec/diagnostics.md`](docs/spec/diagnostics.md). |
| Compute a line-oriented unified diff (`@@` hunks, git's exact shape) | [`stella-diff`](crates/stella-diff/README.md) | **A leaf with NO dependencies at all** (#1511) — pure functions over borrowed strings, which is what lets [`stella-observatory`](crates/stella-observatory/README.md) and [`stella-cli`](crates/stella-cli/README.md) share one differ without costing the observatory its isolation. |
| Strip ANSI escape sequences from tool output | [`stella-ansi`](crates/stella-ansi/README.md) | **A leaf with NO dependencies at all** — one pure function over a borrowed `&str`, extracted from `stella-tui` so [`stella-observatory`](crates/stella-observatory/README.md) could strip a colourised tool's output before it reaches the journal route's `<pre>` without linking `ratatui`. `stella-tui`'s `ansi` module re-exports it and keeps only the `ratatui`-shaped emission half. |
| Render a session transcript — folds, digests, diffs, chips — on the web or a character grid | [`stella-transcript`](crates/stella-transcript/README.md) | **Near-leaf: [`stella-diff`](crates/stella-diff/README.md) is its only workspace dependency.** One information model, two renderers, no I/O. Both surfaces render from the same folds and the same diff rows — the Observatory used to re-implement the TUI's painter in JavaScript, and that copy had drifted to having no diff rendering at all. |
| Turn text into a vector, or compare two vectors honestly | [`stella-embed`](crates/stella-embed/README.md) | **A leaf with NO workspace-crate dependencies** — the `Embedder` seam, the fingerprint every stored vector is stamped with, the `SimilarityPosture` a backend must declare, and a pure deterministic ranker. Shared by [`stella-context`](crates/stella-context/README.md) (retrieval) and [`stella-graph`](crates/stella-graph/README.md) (semantic code search) so neither has to depend on the other. |
| Change the record plane — the typed record taxonomy, the ingestion boundary, or the registry that merges markdown rules and TOML records | [`stella-records`](crates/stella-records/README.md) | Pure value logic, no I/O. It left `stella-core` because the engine reached the whole plane through one hash call, which now goes to `stella_protocol::hash::record_hash`. It takes the markdown rule parser and the redactor from `stella-learn`, and still depends on `stella-core` for the steering candidate types `adapt` maps onto; the re-layering epic tracks inverting that last edge. |
| Change what the agent learns and what steers it — skills, rules, the miner behind both, secret redaction, A/B comparison, the significance test | [`stella-learn`](crates/stella-learn/README.md) | **Near-leaf: `stella-protocol` is its only workspace dependency.** Pure value logic, no I/O; `RuleSource` and `SkillSource` are the ports, implemented in `stella-cli`. It left `stella-core` because the engine reached only the skill-invocation vocabulary, which stayed behind as `stella_core::skill_invocation`. |
| Persistence: executions, events, telemetry (SQLite) | [`stella-store`](crates/stella-store/README.md) | |
| Retrieval: graph, embeddings, episodic memory | [`stella-context`](crates/stella-context/README.md) | |
| Tree-sitter code indexing | [`stella-graph`](crates/stella-graph/README.md) | |
| MCP client (external tool servers) | [`stella-mcp`](crates/stella-mcp/README.md) | |
| Multi-agent fan-out, worktree isolation | [`stella-fleet`](crates/stella-fleet/README.md) | |
| Change the self-driving loop's decision math (AIMD cycle sizing, the aperture ladder, the dry-streak oracle, the finding-dedup digest, the `runs.jsonl` fold) | [`stella-autonomy`](crates/stella-autonomy/README.md) | **A leaf with no workspace-crate dependencies** (`serde`/`serde_json`/`sha2` only), shared by [`stella-cli`](crates/stella-cli/README.md)'s self-driving verbs and [`stella-observatory`](crates/stella-observatory/README.md)'s dashboard so the two cannot drift (#1613) — the observatory must not link `stella-core`. |
| The Observatory telemetry dashboard (`stella observe`) | [`stella-observatory`](crates/stella-observatory/README.md) | Loopback-only, read-only, embedded HTML. |
| The headless engine server a host process drives over the wire | [`stella-serve`](crates/stella-serve/README.md) | Its **own binary**, not linked into [`stella-cli`](crates/stella-cli/README.md). Every model/tool call is remoted back to the host; the engine holds no ambient authority. Design: [`docs/spec/serve-surface.md`](docs/spec/serve-surface.md). |
| Drive the engine one step at a time from a durable host (checkpoint/resume) | [`stella-engine`](crates/stella-engine/README.md) | Re-export-only facade over `stella-core`'s step loop (#971); no logic, no I/O. Consumed by [`stella-serve`](crates/stella-serve/README.md) and external hosts — `stella-cli` does not link it. |
| Share the engine-assembly bottom half (provider, registry, store, budget), or the wrapper socket built on top of it | [`stella-runtime`](crates/stella-runtime/README.md) | `RuntimeSpec` → `RuntimeBuilder` → `SessionRuntime`, construction only. Reads no ambient environment by contract (`tests/no_ambient_reads.rs`). Also owns the wrapper socket — see the dedicated row above. |
| Declare CLI-vs-API capability parity (witnessed, ratcheted) | [`stella-parity`](crates/stella-parity/README.md) | The cross-surface capability matrix: every engine capability carries a posture + named witness test per surface, so a feature cannot ship on one surface and silently miss the other. |
| Context Graph Protocol (wire types / host / conformance) | external repo: [`context-graph-protocol`](https://github.com/oxageninc/context-graph-protocol) | Split out of this workspace; Stella depends on it as registry crates (`contextgraph-*`) pinned with exact `=` version requirements in the root `[workspace.dependencies]`. Stays dependency-light by contract. |

### When a new crate is justified

**This is the normative statement of the rule.** Six crate READMEs used to
carry their own paraphrase of it, each worded differently, with nothing for
them to point at (#3721); they now cite this section and keep only their own
answer to it. Cite it as *AGENTS.md § "When a new crate is justified"*.

A new crate is warranted only when functionality (a) sits behind a port/trait
and would otherwise drag heavy dependencies into a crate that is deliberately
light, (b) needs a dependency direction the current graph forbids, or (c) is a
genuinely separate deliverable with its own binary and release cadence.

Absent all three, extend an existing crate. A new one costs a row in the table
above, an impacted-crates scope, CI time and a README, and a wrong split is
harder to undo than a wrong merge. A justified one updates that table and the
root `Cargo.toml` members list in the same PR.

### God files — plan around them, never into them

Read this **before** planning any change, because it constrains where new
lines may land. The gate's `file-size` guard (`scripts/check-file-size.sh`)
enforces a 1500-line ratchet with a grandfather list
(`scripts/file-size-baseline.txt`). Two rules follow, and both are planning
inputs, not review afterthoughts:

- **No new god file can exist.** A new file that crosses 1500 lines fails the
  gate outright, and the baseline accepts no new entries — a file approaching
  the limit gets split, not grown over it.
- **The grandfathered god files below are closed to growth: do not add lines
  to them.** Plan work so new logic lands in a sibling submodule instead
  (`crates/stella-core/src/driver/settlement.rs`, split out of `driver.rs`,
  is the pattern). A ceiling moves only via `make file-size-update`, which
  lands as a reviewable baseline diff to be justified like any other change —
  an escape hatch for a genuinely irreducible line (a module declaration in
  an already-oversized `lib.rs`), never something a plan may assume. It moves
  a ceiling and nothing else: `--update` **refuses to add** an entry for a file
  that is not already in the baseline, naming it and pointing at the split
  remedy (#3441). Before that it recorded every over-limit file it could see,
  so a run clearing an unrelated ceiling drift would quietly grandfather
  whatever first-time crossing happened to be sitting in the tree — inside a
  diff whose stated purpose was the bump, and green forever after. If a
  crossing is genuinely irreducible, say so out loud with
  `./scripts/check-file-size.sh --update --grandfather <path>` and justify it
  in review.
- **`make file-size-update` raises; `make file-size-retighten` lowers** (#4657).
  The update moves the ceilings that must move for your tree to pass and leaves
  every other entry at the number it had, so a PR repairing a red `main` edits
  exactly the lines it needs. It used to lower them all to their size on the
  branch it ran on, which made the repair PR the carrier of the next break: it
  is the one PR guaranteed to be racing every other merge, because main is red
  and everyone is waiting on it. #4652 repaired `driver.rs` and `usage.rs` and
  in the same run lowered `command_deck.rs` from 3752 to 3656 against a main
  whose copy was 3737; that is #4654, and it held every open PR for half an
  hour. Reclaiming the slack a split earned is `file-size-retighten`, and it is
  a PR of its own — safe precisely when nothing is blocked on it. Both modes
  still retire an entry whose file dropped under the limit or is gone, because
  the check hard-fails on those and names the update as the only remedy.
- **A passing run names the files nearing the line** (#4897). `check-file-size`
  used to say nothing about a file until the moment it failed, so a file eight
  lines under its ceiling and a file at four hundred produced the same green
  line — and the author who then met the ceiling was the one whose change was
  about something else and who had no room to design a seam. The run now lists
  the crowded files, tightest first, and exits 0 either way: it reports, it does
  not judge. Grandfathered files are left out, because a baseline entry sits at
  its ceiling by construction and is already named here and in its crate README.

**The ratchet judges your change, not the tree** (#2004). A file over the line
fails only when `current > max(its own limit, size in the base tree)` — where
that limit is the baseline entry for a grandfathered file and the 1500 lines
above for every other (#2397). So a violation that was already there before
your branch existed is reported as drift and does not fail you, while anything
your change grows past what it inherited fails exactly as it always did.
Inherited drift is survived, never absorbed: a first-time crossing you walked
past still wants splitting, and still gets no baseline entry.

The baseline's own bookkeeping is judged the same way (`#2311`). An entry whose
file is already under the limit at the base, or already gone there, is
somebody else's split or rename that left the entry standing: it is reported
as drift and does not fail you. An entry your change makes obsolete or stale
does fail, and `make file-size-update` is its remedy, because retiring it is
part of the work that made it obsolete. The base is the
merge commit's first parent on a pull request, the merge base locally, and
nothing at all in a shallow clone or a fresh repository — where the guard falls
back to the strict whole-tree check, because an unresolvable base must make it
stricter, never weaker. This exists because the baseline is one shared cell
every growing PR must write, and three times running two PRs that each wrote it
correctly composed into a red `main` that then failed everyone downstream. Two
consequences for planning: **do not "fix" a red ratchet you did not cause** by
folding a baseline regeneration into an unrelated PR — land it on its own from
a fresh `main`; and note that splitting a god file buys structure, not slack
until someone runs `make file-size-retighten`, which is a separate PR.

The workspace's Rust god files, by crate (the bench harness's Python offenders
sit in the same baseline). Each file's ceiling lives in
`scripts/file-size-baseline.txt` and is deliberately not repeated here: that
file is generated and gate-enforced, so it is the only copy that can stay
correct. This table names *which* files are closed to growth, which is the part
a plan needs and the part that rarely changes:

| Crate | God files |
|---|---|
| `stella-cli` | `src/command_deck.rs` |
| `stella-core` | `src/driver/tests.rs`, `src/driver.rs`, `src/bus.rs` |
| `stella-model` | `src/zai/tests.rs`, `src/anthropic/tests.rs` |
| `stella-store` | `src/tests.rs`, `src/lib.rs`, `src/usage.rs` |
| `stella-tui` | `src/deck_ui.rs` |

Every crate not named there carries no god files — keep it that way. Each crate's
README repeats its own list under "God files — do not add lines", so the
constraint is in view wherever planning starts.

All three copies — this table, those README lists, and each clean crate's "no
god files" claim — are checked against `scripts/file-size-baseline.txt` by
`god-files` (`scripts/check-god-files.sh`). `make file-size-update` rewrites the
baseline and touches no prose, so before that guard existed the next split or
rename stranded every copy silently (#1435). The baseline is the tiebreaker: it
is generated and gate-enforced, so the prose follows it and never the reverse.
Only *which* files are named is checked — the ceilings stay in the baseline
alone, because a number in two places is how the last limit died.

**Status — what ships.** The live runtime path is
`stella-cli` → `stella-core` → `stella-model` / `stella-tools` / `stella-store` /
`stella-context` (recall only) / `stella-mcp`, and the CLI also drives
`stella-fleet` (`stella fleet`) and `stella-tui` (the Command Deck, the
default interactive shell on a TTY). Verification is opt-in on every door via
`stella run --pipeline <variant>`, naming an installed wrapper plugin — the
built-in staged pipeline this flag used to be able to name (`classic`) has
been deleted from the workspace (#3865) and is refused outright; the raw
step-loop is the default with or without the flag. The fuller
`stella-graph` retrieval + context plane (`stella init` builds the code-graph
index; recall fans out through the CGP host) is also wired. `stella-serve` is
the exception: it builds its own binary and nothing in `stella-cli` links it,
so a change there never reaches a `stella` user.

---

## The `.stella/` directory (per-workspace state)

The CLI reads and writes a `.stella/` directory at the workspace root. An agent
editing Stella's own code should know what lives where:

| Path | Purpose |
|---|---|
| `.stella/memories/*.md` | Durable lessons baked into the byte-stable system prompt prefix. Sorted by filename, loaded once per session. Written by hand. |
| `.stella/skills/<slug>/SKILL.md` | Auto-promoted skills from recurring reflection lessons. Never enforced — selected and injected as volatile context. |
| `.stella/rules/*.toml` | Published **context records** — this repository's own steering policy, one record per file ([`docs/spec/adaptive-context/context-pr.md`](docs/spec/adaptive-context/context-pr.md)). The one part of `.stella/` that is **tracked in Git**, because a record only steers a teammate's session if it travels with the repository. Beside them, `governance.toml` sets the governance mode (this repo is `regulated`) and `promotions.jsonl` is the hash-chained ledger of enforcement grants and record lifecycle events (retirements and supersessions, #2728); `stella context validate` re-verifies both in CI on every PR. Edit through `stella context keep` / `promote`, not by hand. |
| `.stella/tools/*.toml` | Developer-defined custom script tools. Also scanned at `~/.stella/tools/`. |
| `.stella/issues/<provider>.toml` | The active tracker's provider manifest: which raw statuses mean open, how each resolution is spelled, and which labels mean which issue class (`doc:agent-native-delivery` §4.1). GitHub's and Linear's both ship embedded in the binary (`crates/stella-cli/src/issue_provider/github.toml` and `linear.toml`, listed in that module's `BUILT_IN` table) and a file here of the same name shadows one, key by key. Adding a tracker is a `.toml` beside those two and a row in that table — no code branches on a provider name. `stella.toml`'s `[issues]` says which provider is active. |
| `.stella/settings.json` | Project-scope provider config (overrides built-ins or defines new providers) and tool switches (`tools.delegate: "off"` withholds the sub-agent delegation tool — every built-in is registered by default since #710). Merged per-field with the user and org-managed scopes, and wins over both. A launch's `--config-overlay` file wins over it. Org-managed ceilings cap both. |
| `.stella/mcp.toml` | MCP server config — extra tools merged into the registry at session start. `~/.stella/mcp.toml` holds servers for every repository, and an entry here with the same name replaces that one whole (`stella-cli`'s `mcp_cmd::scopes`). An installed plugin may also ship one (`<plugin_dir>/mcp.toml`, declared as `[[mcp]]`, #4733); a server of yours keeps its name on a collision, and the package's copy is dropped with a notice. |
| `.stella/domains.toml` | Domain taxonomy for memory/reflection tagging, inferred by `stella init`. |
| `.stella/workspace.json` | Durable per-workspace telemetry identity (`workspace_id`), written by `stella cloud register`. Deliberately **outside** `private/` and safe to commit — sharing it makes every clone/machine report under one `workspace_id` to a cloud org. |
| `.stella/private/` | Owner-only generated local state (`0700`; files `0600`). The generated `.stella/.gitignore` excludes this whole directory. |
| `.stella/private/reflections.jsonl` | Per-turn reflection mining log (one JSON object per line). |
| `.stella/private/store.db` | Canonical local SQLite telemetry (executions, events, cost/tokens). Community/default has zero telemetry egress; an enrolled Enterprise seat may derive only the documented content-free operational rollup. Retention is opt-in via `stella stats prune` (`Store::prune`): dropping an execution explicitly cascades to the 13 tables keyed off `executions.id` — the schema declares no foreign keys — and never destroys telemetry the usage hub has not replicated yet without `--force`. |
| `.stella/private/context.db` | Recallable memories, episodes, facts, and temporal context. |
| `.stella/private/codegraph.db` | Tree-sitter code-graph index, built on `stella init`. |
| `.stella/private/fleet.db` | Fleet run, attempt, commit, and spend ledger — plus the `dispatch_claims` lease table, which is **not** the fleet's alone: `stella self-driving drive` claims `issue:<n>` there for as long as a turn is in flight, so two loops against one clone can see each other (#4300). A workspace that has never run `stella fleet` can therefore still have one. |
| `.stella/private/mcp_oauth.json` | MCP OAuth tokens. Secret local state; never commit it. |
| `.stella/private/mcp_auth_probes.json` | Connect-time 401 cache for MCP auth-probe suppression (#2687): server names + timestamps, 15-minute TTL, fails open. Not secret, but lives with the rest of the MCP auth state. |

Older releases wrote these private artifacts directly under `.stella/`. Path
resolvers migrate a safe, closed legacy file into `.stella/private/`; unsafe
permissions or live SQLite WAL/SHM sidecars fail closed with an actionable
error and leave the legacy files untouched.

Everything **user-global** lives under `~/.stella` on every platform (like
Claude Code's `~/.claude`) — no OS-specific data dir. `STELLA_HOME` moves the
whole home; the narrower `STELLA_DATA_DIR` still wins for the data tier where
it always did. Those two are the entire list of redirecting overrides
(`stella_home::OVERRIDE_ENV_VARS`), which is exact in both directions — a name
on it that resolves nothing declines the legacy-layout migration for a process
sitting on the defaults, which is what `STELLA_CONFIG_DIR` did until #2442
retired it. Key entries: `settings.json`, `credentials.toml`,
`skills/`, `agents/`, `rules/`, `tools/` (config); `usage.db` (the
cross-project telemetry hub), `sessions/`, `notifications/`, `catalog.db`,
`enterprise-telemetry.db`, `installation-id`, `cloud.json` (data). On first
run the CLI migrates the legacy split layout (platform data dir +
`~/.config/stella`) into `~/.stella`, per-entry and best-effort — an entry
that already exists at the new home is never overwritten.

| Global path | Purpose |
|---|---|
| `~/.stella/usage.db` | Cross-project **telemetry hub**: full-fidelity per-call rows replicated from every project's `store.db` via a durable per-project cursor, scoped by `org_id`/`workspace_id`/`repo_id`. Reads never touch project stores. |
| `~/.stella/cloud.json` | Stub cloud-account registration: `org_id` (+ a reserved `oauth_token` slot for the future login). `org_id`/`workspace_id` are NULL until `stella cloud register`. |

`stella usage report` reads the hub (per org/provider/model totals); `stella
usage sync [--all]` replicates above the cursor and heals projects whose
best-effort end-of-turn sync failed; `stella cloud status|register` manages
the identity that scopes it.

---

## Glossary — the identifiers that look alike

Six different ids in this workspace can all be read as "one thing the agent
did", and they are genuinely distinct entities owned by different crates. The
join keys are correct today (`crates/stella-observatory/src/db.rs` joins both
`execution_id` and `run_id`), so this is a naming hazard, not a bug — but read
this before assuming two of them mean the same thing:

| Term | Identifier | Owner | What it is |
|---|---|---|---|
| **session** | `SessionRecord::id` | `crates/stella-store/src/sessions.rs` | One run of the CLI, tracked in the cross-process registry under `~/.stella/sessions/`. Stamped onto `executions.session_id` (schema v8) so `Store::session_events` can reassemble a session's whole journal across its turns. |
| **execution** | `execution_id` | `crates/stella-store/src/ddl.rs` | One row in the `executions` table — the store's unit of work (one goal/turn) with its prompt, provider/model, outcome and cost. The foreign key every child telemetry table hangs off. |
| **dispatching execution** | `executions.parent_execution_id` | `crates/stella-store/src/dispatch.rs` | Which execution asked for another one (schema v36). A deck worker lane opens a real execution row of its own; this says whether a *turn* dispatched it or a person did, and NULL is the second answer, not a gap. A `delegate` child opens no row at all and is attributed by `sub_agent_id` on its events instead — the two mechanisms answer the same question about two different things. |
| **turn** | `turn_instance` | `crates/stella-protocol/src/event.rs` | One `run_turn` — a prompt through the model/tool loop to an answer. Monotonic per session; groups the steps of that turn in `step_manifest`/`step_receipt`. In the store one turn is one execution. |
| **step** | `(step, call_seq)` | `crates/stella-protocol/src/event.rs` | One iteration inside a turn: one model call plus the tools it requested. `call_seq` disambiguates the several calls that can share a `(turn_instance, step)` — the engine's worker call is 0, and the overflow summarizer and a plugin's declared seats take 1, 2, … Both `step_manifest` and `step_usage` carry the pair, so what a call saw and what it cost join on it; a `step_usage` line recorded before #4793 carries neither and is unjoinable, which it says by leaving both absent rather than defaulting `call_seq` to the worker's 0. |
| **fleet run** | `run_id` | `crates/stella-fleet/src/ledger.rs` | One multi-agent fan-out, top of the fleet hierarchy: run → task → attempt → commits/spend. **Not** an `execution_id` and **not** a session. |
| **task** | `stella_fleet::TaskId` / `stella_protocol::TaskId` | `crates/stella-fleet/src/plan.rs`, `crates/stella-protocol/src/task_id.rs` | One word, two entities, and since #5039 both of them have a type with the same name — read the crate. In the **fleet** ledger it is one unit of work dispatched to a worker within a run (a `String` alias). In the **board** it is a row of the agent's own task-board snapshot: the per-session ordinal `"1"`, `"2"`, …, mirrored from `TaskUpdate` events into the store's `tasks` rows keyed `(session, task id)`, and carried on the events that represent work (`events.task_id`) so a task has an evidence ledger and a per-task cost. `TaskItem::id` is still a `String` spelling of the second one (#5159). |

---

## Code style and conventions

- **`rustfmt` settles all formatting** — default config, no arguments. Don't
  hand-format. CI runs `cargo fmt --check`.
- **Clippy at `-D warnings`** across all targets. Do **not** `#[allow]` your way
  past a lint without a comment saying why the lint is wrong *here*.

  For `dead_code` and `unused_imports` this is **enforced**, by
  `scripts/check-dead-code-allows.py` (`make dead-code-allows`). Clippy cannot
  check it — silencing clippy is the attribute's whole job — so nothing in the
  gate could tell one of these from any other line, and the tree reached zero
  suppressions twice and drifted back both times (#3949).

  - **A floor.** Every suppression in production source carries an in-band
    `reason = "..."` or a comment line directly above it. Absolute, not
    ratcheted: unexplained at any count is a defect. A module doc (`//!`) does
    not count — it describes the file, not the item under it.
  - **A down-only ratchet** (`scripts/dead-code-allows-baseline.txt`), for the
    one reason a ratchet is ever legitimate here: the rule predates the guard,
    so the baseline records the debt #3872 left rather than granting new
    permission. `make dead-code-allows-update` refuses to raise a number or add
    a crate. A justified suppression still counts — a comment makes one
    *reviewable*, not *free*, and this tree accumulated twenty of them one
    reasonable-sounding paragraph at a time.

  **`#[cfg(test)]` is the better answer** whenever the only callers really are
  tests, and the guard is built to push you there: it does not count it.
  `#[allow(dead_code)]` asserts *the lint is wrong*; for an item nothing ships
  a call to, it is not. `#[cfg(test)]` asserts *this exists for the tests*,
  keeps it out of the binary, and is compiler-enforced — a later production
  caller becomes a build error instead of silently re-justifying the allow.
  Deletion is the other answer. Test paths, `#[cfg(test)]` bodies, and the
  platform-conditional `cfg_attr` form are excluded by construction rather than
  by allowlist. `make dead-code-allows-test` covers the guard's own directions.
- **A constant set by a measurement carries `/// MEASURED:` and a test.** The
  marker line says what was measured, when, and over how many samples; some
  test then names the constant, so a merge that reverts the value fails
  something. Enforced by `scripts/check-measured-constants.sh`
  (`make measured-constants`), which fails on a marked constant no test
  mentions, on a marker recording no measurement, and on one sitting above
  something that is not a `const` or a `static`. It has no baseline, because
  the marker is opt-in and a marked constant is one somebody marked in the same
  change; `make measured-constants-test` covers the guard's own directions.

  This is #2495's option 2, chosen over per-constant assertions as an unwritten
  policy for the reason the issue gives: an unwritten policy is opt-in and the
  next tuned constant forgets. The failure it exists for already shipped —
  #2414 moved a triage latency ceiling from 10s to 30s after measuring that
  27 of 34 triage calls burned the full 10s and returned nothing; #2462
  rewrote the surrounding struct literal from a branch that predated it and
  carried the 10s back over the top. Git reported no conflict, no test failed,
  and the field's own doc comment was left describing a number the struct no
  longer had. It was found weeks later, by someone starting the follow-up
  issue that depended on the 30s ceiling.

  What the marker is **not** for: a bound, a protocol value, or a number
  chosen by taste. Marking one of those makes the marker mean less everywhere
  it appears, and the guard cannot tell the difference — a reviewer can.
- **Name things for what they are, not what they were.** If you rename a
  concept, chase it through comments and docs in the same PR — stale comments
  are treated as bugs in review.
- **A module with submodules is `foo.rs` beside `foo/`, never `foo/mod.rs`.**
  `src/anthropic.rs` next to `src/anthropic/` is the layout Rust 2018
  introduced and the one this workspace uses: the parent declares its
  children and the children live in the folder named for it. It is what
  nearly every module here already does, and it is the form the Rust book
  presents as current.

  `mod.rs` is the pre-2018 spelling and is not used for library code. Its
  cost is what the book names: a tree where a dozen open editor tabs are all
  called `mod.rs` and only the directory tells them apart.

  **The one exception is an integration test's shared helper**, which must be
  `tests/common/mod.rs`. Cargo compiles every top-level file in `tests/` as
  its own test binary, so `tests/common.rs` would be built as a test crate of
  its own; putting it one level down as `mod.rs` is how cargo itself says to
  avoid that. The `tests/common/mod.rs` files in this tree are correct and
  stay.

  This is also how a file near the size limit gets its room: more hierarchy
  under `src/`, smaller files, same public names.
- **Doc comments on public items**, and on any function whose *why* isn't
  obvious from its body. No comments that narrate the next line.
- **No new dependencies casually.** Every new crate in `Cargo.toml` gets a
  sentence in the PR description justifying it.
- **Match the neighborhood.** Every crate has an established idiom — copy the
  patterns around you before inventing new ones. The module-level doc comment
  (`//!`) is the established entry point for each file; study a sibling before
  writing a new one.
- **Edition 2024, MSRV 1.90.** Workspace deps are centralized in the root
  `Cargo.toml` `[workspace.dependencies]` — reference them as
  `serde.workspace = true` in per-crate manifests.

### Commits

[Conventional Commits](https://www.conventionalcommits.org), with the crate or
surface as the scope, matching the existing history:

```text
feat(stella-model): add mistral provider adapter
fix(stella-tui): restore terminal on panic in raw mode
docs(readme): correct provider table
ci(release): sign macOS binaries
```

One logical change per PR. There is **no per-commit DCO sign-off** — this
project uses the CLA instead (see CONTRIBUTING.md's "Sign the CLA once"; the
CLA's license grant is what lets a contribution ship in commercial builds,
which a DCO sign-off cannot do). A `Signed-off-by` trailer is harmless but
carries no meaning here.

### Closing the issue on merge

Referencing an issue as `(#367)` in the **PR title** does not close it. GitHub
never parses the title for closing keywords — only the PR *description* and
*commit messages*. This repo accumulated a backlog of already-shipped issues
that stayed open for exactly that reason, so treat it as a hard rule:

> Put `Closes #N` in the PR description **and** as a trailer on a commit.

Both are required because the two merge paths read different text:

- **Squash** (the default here) composes the commit body from
  `COMMIT_MESSAGES`, *not* the PR body — so a `Closes #N` that exists only in
  the description never reaches the commit.
- **Rebase** (also enabled) replays your commits verbatim; the PR body is
  likewise never turned into a commit message.

The PR description's link closes the issue through GitHub's linked-issue
mechanism, and the commit trailer closes it through commit-message parsing on
the default branch. Belt and braces — either one alone is a silent single point
of failure, and the failure mode is invisible until someone audits the backlog.

```text
fix(stella-core): stop the step loop spinning on a wedged tool

The dispatch timeout never armed for tools that block before their first
poll, so a headless run could hang forever.

Closes #367
Signed-off-by: Ada Lovelace <ada@example.com>
```

Use `Closes` for bugs and completed features, `Refs #N` when a PR advances an
issue without finishing it — `Refs` deliberately does not close. One issue may
be closed by exactly one PR; if a fix spans several, close on the last and
`Refs` the rest.

**One keyword per issue.** `Closes #A, #B` closes `#A` and leaves `#B` open:
GitHub parses the keyword and the reference immediately after it, and reads the
rest of the list as prose. Write `Closes #A, Closes #B`. This is the same
failure the section opens with — an issue whose work shipped, staying open, with
nothing to notice it but an audit — reached by a different wrong guess about
what the parser reads, and #5210 is where it happened.

**A negation in front of the keyword is invisible to the same parser.**
`#6180`'s trailer had `Refs #6155`, the right spelling for "this helps but
does not finish the issue." Its body also said "This does not close
`#6155`." GitHub still closed `#6155`. The parser reads `close #6155` and
skips the three words in front of it. A person had to reopen the issue by
hand. `scripts/check-closing-keywords.py` now checks every pull request. It
reads the body and every commit message. It fails when a negation word
(`not`, `never`, `without`, `doesn't`) sits in front of a closing keyword and
its issue number, in one sentence. Its fix is the safe spelling: put the
issue number in backticks, or write "advances #N" instead of a closing
keyword.

**A `Refs` demotion is not complete while a commit still says `Closes`.**
Editing the description from `Closes #N` down to `Refs #N` — the remedy this
section already names for a PR that advances an issue without finishing it —
only edits half of what closes the issue. Squash reads the commits, not the
description, so a commit anywhere in the branch's history still saying
`Closes #N` reaches `main` and closes it regardless. `#6333` demoted its
description to `Refs #6308` while a later commit still said `Closes #6308`;
the issue closed on merge, and only a separate sweep that had already
reopened its members kept that from mattering. `check-closing-keywords.py`
checks this too: it fails when the description names an issue only with
`Refs` while any commit message carries a genuine `Closes`/`Fixes`/`Resolves`
for that same issue. The fix is not a history rewrite — squash-merge with a
hand-edited commit message, or push a follow-up commit spelling that
trailer `Refs #N` instead.

---

## Testing approach

- **Property tests** for pure decision logic (`proptest`): loop detection and
  retry history (`stella-core`), skill selection (`stella-learn`), the task
  board (`stella-tools`), retrieval fusion (`stella-context`), fleet planning
  (`stella-fleet`), and render/scroll (`stella-tui`). These run on every `cargo test`. Compaction,
  eviction, and budget arithmetic are covered by unit tests, not properties —
  a property test for them is a welcome contribution. Witness-verification
  property tests (`flip_requires_a_prior_failing_observation` and its
  siblings) lived here through `stella-pipeline`; that crate is deleted
  (#3865), and the property carries over to whatever verification plugin
  ports it (`doc:pipeline-as-plugins` §8) rather than living in this
  workspace.
- **Witness tests** for features — see above.
- **Wiremock-based adapter tests** for provider SSE parsing and HTTP error
  classification (`stella-model`, `stella-mcp`).
- **Integration tests** with fixture MCP servers (`crates/stella-mcp/tests/`).
- **Golden frames** for the command deck
  (`crates/stella-tui/tests/deck_render_snapshots.rs`). Each tab and overlay renders
  into a fixed-size `TestBackend` and the whole character grid is compared
  against a committed snapshot under `tests/snapshots/deck/`. This catches what
  a `contains` assertion cannot — a column that shifted, a panel that moved, a
  row that vanished. Regeneration runs
  `BLESS=1 cargo test -p stella-tui --test deck_render_snapshots`, which
  compiles, so it is not run on this machine. Wherever it runs, **read
  the diff**: a golden blessed without looking is a changelog, not a test.

CI runs the tests, one crate or the whole workspace. They are not run on this
machine.

---

## Gotchas

- **`Cargo.lock` is tracked.** Stella ships a binary and `install.sh` builds
  with `--locked`, so the lockfile must be committed and reproducible. Nothing
  you run day to day passes `--locked`, which is what makes a stale lock
  invisible until release time — so `lockfile-sync`
  (`scripts/check-lockfile-sync.sh`) resolves it on every gate run, including
  the `guards-fast` rung. It compiles nothing. CI runs it, and it is not run on
  this machine, where the pre-push hook is off.

  It catches the lock you forgot to regenerate. It cannot catch the other
  shape: two branches that are each correct and collide only once both land —
  the lockfile is one shared cell every version-bumping PR writes, exactly like
  `scripts/file-size-baseline.txt` above. That happened twice on 2026-08-16
  (#3311, then the 0.9.50 sync against it) and left `main` red for every
  `--locked` build. One tree cannot see it, because neither author's tree is
  wrong. `scripts/check-merge-lockfile-sync.sh` merges the two and then asks,
  and `lock-recheck.yml` asks again each time `main` moves (`#5943`); the answer
  is still a snapshot, so `main-canary.yml` re-asks after the merge and files an
  issue when it changed (#3332). The halves are separate on purpose: one stops
  you shipping a stale lock, one stops a stale green merging, and the last
  bounds how long `main` stays broken when both miss.
- **A grep over cargo's output is not a build result; the exit code is.**
  Cargo colourises when it thinks it is talking to a terminal, which puts the
  escape *before* the word — a line that reads
  `error[E0624]: method is private` on screen is
  `\x1b[1m\x1b[91merror[E0624]\x1b[0m…`, so `rg '^error'` matches nothing and
  prints a reassuring blank. That is not "no errors"; it is a filter that
  cannot see them. In PR #3005 a `cargo build --workspace` was declared clean
  on exactly that filter while `stella-cli` was failing to compile with six
  `documentation comments cannot be applied to function parameters` errors, and
  the mistake survived two more commands before an exit code contradicted it.
  A pipe compounds it: `$?` becomes the filter's status, so `cargo build … | rg
  …` reports on `rg`. Redirect to a file and read `$?`; pass `--color=never`
  (or `CARGO_TERM_COLOR=never`) when you filter deliberately; anchor on
  `error\[` rather than `^error` if you filter coloured output anyway.
- **`.cargo/config.toml` is gitignored** — it holds per-developer cargo aliases
  (`tc` = test stella-core, etc.). It's not committed.
- **Settings scope merge**: user → org-managed (`STELLA_MANAGED_SETTINGS`) →
  project (`.stella/settings.json`) → launch overlay (`--config-overlay` or
  `STELLA_CONFIG_OVERLAY`). A later scope wins per field, so the overlay wins
  over the project file. Org-managed ceilings still cap every scope, the
  overlay included.
- **`context.db` vs `codegraph.db`**: `stella-context` and `stella-graph` used
  to share `.stella/private/context.db` — they now use separate files
  (`.stella/private/context.db` and `.stella/private/codegraph.db`
  respectively). Don't revert this.

## Demo recordings — what a "demo" of Stella means

A demo video shows **Stella itself working**: the TUI running a real agent
task — planning turns, fanning out tools, editing files, passing tests on
something it is building. It is sales/marketing material.

- Footage of *this repo compiling* (`cargo build`, `cargo test`, clippy) is
  **never** demo content. `scripts/demo-scenario.sh` (the build marathon) is a
  recorder stress-test for `scripts/record-demo.sh`, nothing more.
- Stella is BYOK: a real demo needs a provider API key. If none is configured,
  **stop and ask for one** before recording — do not substitute footage of
  something else that happens to run without credentials.
- Before recording anything intended for an audience (demo, docs, social),
  confirm what the video must *show*, not just what command to run.

---

## Standing decisions — apply without asking

These rules are standing decisions. Each one is held as a context record in
the Oxagen workspace this repository is linked to. The repository keeps no copy
of the records. Oxagen [ADR-137](https://github.com/oxageninc/product/blob/main/docs/adr/ADR-137-standing-decisions-are-workspace-context-records.md)
retired `docs/scr/` in every repository. Every agent loads this summary at
session start. Claude Code loads it through the `@AGENTS.md` import in
CLAUDE.md, and Stella reads AGENTS.md directly.

- **SCR-001 — Tests/builds
  (inner loop):** Never compile or run the full test suite while developing.
  Build and test only the crates/packages/modules touched by the change
  (plus direct dependents on interface changes). The full suite is CI's job.
  Here: CI runs every build and test, and none of them runs on this machine.
- **SCR-002 —
  Architecture decisions:** Do not ask. Choose the most durable option — the
  one that can't be questioned in 10 years as the right move. Cheap-and-easy
  only wins when it is also the excellent durable choice. Record every such
  decision as an ADR in `docs/adr/`; the ADR replaces the question.
- **SCR-003 — Definition of
  done:** An issue closes only when every DoD checklist item is satisfied
  and verified. Reference-grade includes tests, code comments, docs, and
  CI — not just the implementation. A PR that advances an issue without
  finishing it links it with `Refs #N` rather than `Closes #N`: `Refs`
  does not close, so the merge gate does not hold that PR against the
  issue's DoD. A PR may carry both, and is gated only on what it closes. A
  PR that closes nothing is waived by a label, and which one is a claim:
  `NO-ISSUE` for a trivial change, `CLOSES-NOTHING` for a substantial one
  that closes no issue by design.
- **SCR-004 — Fix over
  file:** Fix what you notice in the PR you are making; two unrelated fixes
  in one PR is fine. File an issue only when a fix cannot responsibly ride
  the PR (a maintainer decision, a rig or spend, or work larger than the
  session), and only when fixing it moves stability, reliability,
  maintainability, innovation, efficiency, or performance. Apply ONLY the
  `TRIAGE` label.
- **SCR-005 — Triage
  separation of duties:** Never apply a priority, `MODEL:`, `SIZE:`,
  `KIND:`, or `AREA:` label. A dedicated triage agent owns them, and a
  guard workflow strips creator-applied priorities. The triage agent only
  sizes and orders the work. It never implements anything and never closes
  an issue. The priority scheme below the list names the levels.
- **SCR-006 — A schema change is labelled, and its migration is
  applied before or with its deploy:** A pull request that changes a schema carries
  `MIGRATION-REQUIRED`, and the migration reaches production before or with
  the deploy of that change, never after. Say in the PR which store changed
  and what must be applied. Where a repo has no automation to apply the label
  from the diff, apply it by hand. Do not add an automatic apply to a deploy
  pipeline under this record; that is a separate decision, made per repo.

Priority scheme: `P0` drop everything · `P1` this cycle · `P2` next cycle ·
`P3` backlog · `P4` someday, speculative. Rule: every open issue carries
either a priority label or `TRIAGE` — never neither, never both.

## Issue fields and reflection

Mac set this on 2026-09-28 for every repository. Every issue in Mac's repositories belongs on the `All issues` project board in the `macanderson` account. The board carries six fields. Keep all six correct on every issue you work on.

| Field | Values | Meaning |
|---|---|---|
| Prompt | Text | The prompt that starts an agent on the work |
| Model Tier | Ultra, Pro, Standard, Lite | The model tier the work needs |
| Size | XS, S, M, L, XL | The size of the change |
| `agent_mins_est` | Number | Agent minutes the work should take |
| `agent_mins` | Number | Agent minutes the work took |
| Resolution | Shipped, Won't ship, Duplicate | How the issue closed |

- **Add the issue to the board when you file it.** Set Prompt, Model Tier, and `agent_mins_est` at the same time. Set Size too, unless a triage rule in this repository gives sizing to the triage agent.
- **Stamp your minutes when your run ends.** Add the minutes your run spent on the issue to `agent_mins`. Add to the value already there, because several runs can share one issue.
- **Write a reflection when your run ends.** Post it as a comment on the issue. Give your run's minutes, say what shipped, compare `agent_mins` with `agent_mins_est`, and say what the next agent should know. The reflections are the record of minutes. If two runs write `agent_mins` at once and one value is lost, rebuild the sum from the reflections.
- **Set Resolution when the issue closes.**
- **Fix any field you find wrong** on any issue you touch.
- **Use the reflection until the board exists.** If `gh project list` shows no `All issues` board, or your token lacks the `project` scope, write the six values in the reflection instead. Copy them to the board once it exists.

These commands find the board and set a field:

```sh
gh project list --owner macanderson                                  # the board titled "All issues"
gh project field-list <number> --owner macanderson --format json     # field and option ids
gh project item-add <number> --owner macanderson --url <issue-url> --format json --jq .id   # the item id
gh project item-edit --project-id <project-id> --id <item-id> --field-id <field-id> --number 42
```
