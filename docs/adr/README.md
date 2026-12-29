---
id: adr-readme
title: "Architecture Decision Records"
status: living
---

# Architecture Decision Records

This is Stella's numbered, ratifiable decision record. **ADRs 0001–0012 are one
series** — the Phase 0 baseline for the adaptive-context work — and the notes
below are about that series. From 0013 the directory also carries decisions
outside it; an ADR that is not part of the Phase 0 series says so in its own
header.

(A bare "ADR-033" in `stella-serve` is not from this directory at all. It means
the *Oxagen* ADR in the private `oxagen-platform` repository; `docs/spec/serve-surface.md`
is the self-contained Stella-side account.)

## Phase 0 — Adaptive Context (0001–0012)

These ADRs capture the baseline decisions for the adaptive-context work in
Stella. ADRs 0001–0009 mostly *record* a decision the 2026-07 planning bundle
already made, rather than making a new one; each grounds its claims in those
source docs and, where relevant, in the current Stella code.

**That bundle has been superseded** and removed from the tree (it remains in
git history). The current specification is
[`../spec/adaptive-context/adaptive-context.md`](../spec/adaptive-context/adaptive-context.md), with phases in
[`../spec/adaptive-context/adaptive-context-plan.md`](../spec/adaptive-context/adaptive-context-plan.md).
References to the old plan/lifecycle pair in ADRs 0001–0009 are left as written:
they are accurate records of what was decided and why, and rewriting them to
cite a document that did not exist at the time would falsify the record.

The current spec annotates two ADRs whose conclusions did not survive contact
with the shipped code — 0003 (the point-in-time cutoff reached adjacency only,
one layer below `recall`) and 0006 (the compiled frame is now reached by
extending the step manifest, not by building a parallel aggregate). Read those
notes alongside the ADRs. 0003's gap was **closed on 2026-07-26** by Phase 1
(#712); 0006's amendment **landed the same day** (#713 deliverable 6), in the
ADR's own body — the original text is left as written, per the rule above, with
the amendment recorded beside it.

ADRs 0002 and 0007 originally FLAGGED open questions for human sign-off; the
repository owner **ratified both on 2026-07-23**, so all Phase 0 ADRs are now
Accepted. The ratified resolutions: `SharingScope` is the 4-value set
(`user, repository, workspace, organization`); `DirectiveEnforcement` is the
2-value set from the 4→2 mapping. The related `Origin`-arity item (ADR 0001) was
spec-verified as the full 5-value set for all families.

ADR 0009 (Phase 1) resolves the seven decisions flagged in issue #483 that
blocked the Phase-1 enum/validator freeze — four resolved by existing
spec/ADRs, three ratified by the owner on 2026-07-24 (including the
`informational → advisory` edge amended into ADR 0007).

ADR 0010 amends ADR 0005: the destination is unchanged, but the route from
big-bang cutover becomes incremental transfer. The owner **ratified it on
2026-07-26** (issue #711), settling its second open question in the same act —
`node`, `edge`, and `embedding` are a derived index and never transfer
authority, so `lineage_id` lands on `memory` and `episode` only. Its first open
question (whether the backfill ever becomes mandatory) is left
open; nothing before Phase 3 forces it.

| # | Title | Status |
|---|---|---|
| [0001](0001-semantic-taxonomy.md) | Semantic Taxonomy | Accepted (Phase 0) |
| [0002](0002-scope-vs-sharing.md) | Scope vs. Sharing | Accepted — ratified 2026-07-23 (4-value SharingScope) |
| [0003](0003-bitemporal-semantics.md) | Bitemporal Semantics | Accepted (Phase 0) — recall-layer gap closed 2026-07-26 (#712) |
| [0004](0004-record-revision-identity.md) | Record Revision Identity | Accepted (Phase 0) |
| [0005](0005-storage-authority.md) | Storage Authority | Accepted (Phase 0) |
| [0006](0006-contextframe-vs-compiledcontextframe.md) | ContextFrame vs. CompiledContextFrame | Accepted (Phase 0) — amended 2026-07-26 (extends the step manifest) |
| [0007](0007-immutable-promotion-history.md) | Immutable Promotion History | Accepted — ratified 2026-07-23 (enforcement 4→2); amended 2026-07-24 (`informational`→advisory) |
| [0008](0008-markdown-canonical-rules.md) | Markdown Repository Rules Remain Canonical | Accepted (Phase 0) — surface superseded by [0011](0011-context-records-are-toml.md) |
| [0009](0009-enum-freeze-resolutions.md) | Enum-Freeze Resolutions (issue #483) | Accepted — ratified 2026-07-24 |
| [0010](0010-incremental-authority-transfer.md) | Incremental Authority Transfer (amends 0005) | Accepted — ratified 2026-07-26 (index tables do not transfer) |
| [0011](0011-context-records-are-toml.md) | Context Records Are TOML (supersedes 0008's surface) | Accepted — ratified 2026-07-30 (hash-neutral; legacy `.md` rules keep loading) |
| [0012](0012-context-record-field-schema.md) | The Context-Record Field Schema, and Records-Live-in-Files | Accepted — ratified 2026-07-30 (memories in the database, context records in files; `personal` → `user`) |

## Outside the Phase 0 series

| # | Title | Status |
|---|---|---|
| [0013](0013-session-artifact-boundary.md) | The Session Artifact Boundary | **Proposed** — awaiting ratification |
| [0014](0014-memories-join-the-record-control-plane.md) | Memories Join the Context-Record Control Plane | **Proposed** — awaiting ratification |
| [0015](0015-the-task-tag-rides-the-event.md) | The Task Tag Rides the Event | Implemented — landed with #5039 |
| [0016](0016-guard-exceptions-are-a-field-not-a-pattern.md) | A Guard Exception Is a Field, Not a Pattern | Accepted |
| [0017](0017-plan-graph-persistence.md) | The Plan Graph Is Persisted in the Store, Not the Context Plane | **Proposed** — awaiting ratification |
| [0018](0018-mcp-capability-grants.md) | MCP Servers Are Withheld Until Their Handshake Is Granted | **Proposed** — awaiting ratification |
| [0019](0019-graph-session-touch-tags.md) | A Graph Node's Touch Tag Comes from the Session's File Ledger | Implemented — landed with #5211 |
| [0020](0020-voice-dictation-push-to-talk.md) | Voice Dictation Is a Held Spacebar, and Transcription Is BYOK | Proposed |
| [0021](0021-a-memory-event-names-one-memory.md) | A Memory Event Names One Memory | Implemented — landed with #5032 |
| [0022](0022-adopt-standing-decisions-scr-corpus.md) | Adopt Org Standing Decisions as a Steering Context Record Corpus | Accepted |
| [0023](0023-autonomous-tool-foundry.md) | Reconnect the Gap Detector; the Foundry Runs Autonomously Behind Standing Controls | Accepted |
| [0024](0024-release-builds-unwind.md) | Release Builds Unwind on Panic | Accepted |
| [0025](0025-nested-frontmatter-refusal-scope.md) | Refuse a Nested Key Where It Widens a Grant | Accepted |
| [0026](0026-context-editing-ships-off-until-measured.md) | Context Editing Ships Off Until Its Trigger Is Measured | Accepted |
| [0027](0027-a-fleet-worker-gets-its-own-worktree.md) | A Fleet Worker Gets Its Own Worktree | Accepted |
| [0028](0028-panel-cells-are-glyphs-in-the-contract.md) | A Panel Cell Is a Glyph in the Contract and a Column in the Host | Accepted |
| [0029](0029-branch-protection-stays-non-strict.md) | Branch Protection Stays Non-Strict | Accepted |
| [0030](0030-the-wrapper-socket-is-the-plugin-sdk.md) | The Wrapper Socket Is the Plugin SDK | Accepted |
| [0031](0031-a-turn-has-no-step-cap-by-default.md) | A Turn Has No Step Cap by Default | Accepted |
| [0032](0032-a-loop-rung-reads-structure.md) | A Loop Rung Reads Structure, Not Progress | Accepted |
| [0033](0033-free-text-is-not-evidence.md) | Free Text Is Not Evidence | Accepted |
| [0034](0034-silence-is-not-a-grant.md) | Silence Is Not a Grant | Accepted |
| [0035](0035-a-wrappers-verdict-lands-on-the-round-that-earned-it.md) | A Wrapper's Verdict Lands on the Round That Earned It | Accepted |
| [0036](0036-a-driver-takes-a-pull-request-out-of-draft.md) | A Driver Takes a Pull Request Out of Draft | Accepted |
| [0037](0037-a-credit-balance-lives-outside-the-engine.md) | A Credit Balance Lives Outside the Engine | Accepted |
| [0038](0038-a-night-that-mostly-died-is-not-a-run.md) | A Night That Mostly Died Is Not a Run | Accepted |
| [0039](0039-a-live-smoke-provider-is-armed-or-declared-unarmed.md) | A Live Smoke Provider Is Armed or Declared Unarmed | Accepted |
| [0040](0040-host-does-not-pick-the-tests.md) | The Host Does Not Pick the Tests | Accepted |
| [0041](0041-the-turn-clock-reaches-dispatch-by-value.md) | The Turn Clock Reaches Dispatch by Value | Accepted |
| [0042](0042-the-engine-reads-time-through-the-sleeper-port.md) | The Engine Reads Time Through the Sleeper Port | Accepted |
| [0043](0043-background-indexing-never-gates-prompts.md) | Background indexing never gates prompts | Accepted |
| [0044](0044-a-forge-tool-groups-verbs-over-one-object.md) | A forge tool groups verbs over one object | Accepted |
| [0045](0045-retire-ad-hoc-build-time-and-model-tier-labels.md) | Retire the ad hoc build-time and model-tier labels | Accepted — label part amended by [0046](0046-one-uppercase-label-scheme.md) |
| [0046](0046-one-uppercase-label-scheme.md) | One uppercase label scheme | Accepted |
| [0047](0047-native-session-request-context.md) | Native session request context | Proposed |
| [0048](0048-an-appraisal-reads-a-window-of-control-trials.md) | An appraisal reads a window of control trials | Accepted |
| [0049](0049-the-serve-caps-sit-far-above-one-hosts-load.md) | The serve caps sit far above one host's load | Accepted |
| [0050](0050-recorded-context-says-what-it-knows.md) | Recorded context says what it knows | Accepted |

ADR 0013 draws the line between what Stella owes a caller that moves a session
between machines (an artifact, a fingerprint, a version contract, a visible
fork) and what a control plane owns (identity, storage, transport, auth,
retention). It decides a boundary, not a feature: nothing in it is implemented,
and the parity rows `turn.checkpoint` and `turn.checkpoint_resume` defer to it
by number.

ADR 0015 records the four choices behind SPEC 7.1's evidence ledger and
per-task cost: the tag is a field on the event rather than an envelope around
it, it is applied at send through a slot every clone of an `EventSender` shares,
the store projects it into a column, and `est remain` is absent where nothing
measured supports it. It describes shipped code (#5039) rather than proposing a
boundary.

ADR 0014 brings workspace memories under the context-record control plane —
one enumeration, one lifecycle, one suppression trail — while keeping their
Markdown document representation per ADR 0011's field/document line. It
governs an existing surface rather than adding one; the epic is #2283.

ADR 0017 answers the one question #5037 left open: which store owns the plan
graph SPEC §7.4 specifies. It routes the record to `store.db` beside the
execution it describes rather than to the retrieval plane in `context.db`, and
argues the shape (edge rows, not a JSON column) from the auditability the
issue asks for. Unlike 0013 it is implemented in the change that files it.

ADR 0018 makes `McpServerEntry::granted` a three-state field, so an entry says
which door its server came through: a grant, a registry install, or a human
editing `mcp.toml`. Only the middle one withholds, and `CapabilityGrants` then
keeps an ungranted server out of `schemas()` and refuses its calls before the
transport — on both hosts, so the property does not depend on which surface is
driving.

ADR 0024 sets `panic = "unwind"` for the release profile. Every panic boundary
in the workspace was inert in shipped binaries, including the two that are
promises to a person: a panel that panics paints an error card instead of
killing the process, and a panic in one server connection ends that connection
rather than the server. An example binary run with `--release` in CI is what
holds the profile there.

ADR 0027 makes a `git worktree` per task the fleet default. Two workers in one
checkout can revert each other's uncommitted files: one runs `git checkout`,
git restores every tracked file in the tree, and the other's edits are gone
with no error printed. The shared root and its cooperative file claims stay,
as something a plan names — a claim guards one path, and a branch switch
rewrites all of them.

ADR 0028 settles what a panel frame's cell count measures. The wire contract
counts glyphs; the host counts terminal columns. A row of wide glyphs the
contract admits is cut at the lease's edge, and the two tests named in the
record hold both halves of that.

ADR 0029 records that `main`'s branch protection keeps
`required_status_checks.strict` off, read from the protection API rather than
assumed. Many concurrent agent sessions merging at once make the `strict`
up-to-date requirement serialize merges to a handful an hour; the composition
risk it would have caught is left to `main-canary.yml` and
`main-red-hold.yml` as an after-the-fact backstop, with the durable close
tracked at `#4998` rather than a merge queue enabled here.

ADR 0030 answers the last step of the plugin platform's sequencing plan: this
repository ships no language SDK. A plugin author writes against the manifest,
the JSON-over-stdio socket, and the three generated declarations under
`docs/wire/` — one of which, `wrapper.schema.json`, is language-neutral. The
decision rests on the plugins under `plugins/` being spawned by tests here, so
a wire change reddens this repository's CI rather than a stranger's install,
and `check-plugin-graded.sh` is what holds that in place.

ADR 0031 removes the 200-step default from every turn. A count cannot tell a
long productive run from a wandering one, so it ended both; what ends a
wandering turn is loop detection, the stall rung, the budget, the deadline and
the goal predicate, each of which reads evidence. `max_steps` is now
`Option<usize>`, `None` by default, and a host that means a count still sets
one.

ADR 0032 draws the edge of loop detection. A rung reads structure — a repeat,
a cycle, a constant answer, a wrapped sweep — and never asks whether the turn
is getting closer to the goal. Three candidate signals for the turn `#3292`
names were each measured against 497 recorded trials and none of them
separates it from the trials that succeeded, because what is wrong with it is
not in its calls. The recorded trace is committed with a pin that no rung
fires on it.

ADR 0033 settles how a goal-mode verifier's free text reaches a wrapper
plugin's host. It does not reach `EvidenceSet`: that type stays closed so
`judge`'s totality is the compiler's job, `met` rides as a `0`/`1`
measurement, and the verifier's own sentence rides as the advisory
`ObservedEvidence::detail` that no verdict is decided from. The half the
record adds is a reader for a passing verdict, which had none.
ADR 0034 settles what a plugin with an empty `[[capabilities]]` list may call.
It may call nothing of the host's. Its grant is what its manifest declared and
a person took, which also covers the tools and MCP servers the package ships.
A worker turn the host runs for a plugin gets a caller name of its own, so one
list is not asked to bound both the plugin's reach and the tools a candidate's
model picks.

ADR 0035 settles where a wrapper plugin's judged verdict is recorded. Each
round of `stella run --pipeline` closes its own execution row and its own
channel before the verdict is decided, so the events reached no store at all.
The row now travels back to the caller through the door it already threads in,
and `Store::append_event` writes the verdict beside the file changes it is
about, which is what the dataset export's one-execution fold needs. The wrapper
socket's `DrivenTurn` is untouched.

ADR 0036 gives the driver channel a fifth `deliver` verb, `deliver_ready`. A
pull request opens as a draft. The pure machine answers `MarkReady` for a green
one, and the loop had no ask to follow that with, so a person took every pull
request it opened out of draft by hand. The host reads the forge and runs the
machine over its own answer before it acts, on the rule the merge already
followed. The draft still holds back a pull request that never goes green.

ADR 0037 settles who holds a customer's credit balance and support tier. The
seller does. A user owns the disk, so a file there cannot be the record of what
a customer owes, and this repository grows no ledger for money. The engine's
part is to report what a turn cost, which the enterprise export path already
does under the content-free rule.

ADR 0038 gives `loop-bench` a third gate. Most nightly trials are killed on
harbor's agent timeout, and that count read no gate — so a night where three of
four trials never finished could report green over the fourth. The gate is a
proportion, not a tuned count: red when more than half the requested trials
raised. Against 29 observed nights it fires nine times and changes one verdict.

ADR 0039 settles what the live provider smoke suite says while it cannot reach
eight of its nine endpoints. A provider is armed, or a row names what is
missing, when that was checked, and the issue that owns it. The reason is
re-asked on every run, so a row goes red the moment it stops being true — a
credential that appears, one that vanishes, or an empty account that gets
funded. A provider declared unfunded still calls its endpoint, because an empty
account is refused for free and only a refusal naming the balance passes.

ADR 0040 answers who may choose the tests that verify a change. Not the host:
picking which tests decide "done" is authoring the proof the host then
evaluates, and the same refusal already covers deriving a witness artifact from
a runner's convention. A verification plugin holding the granted root may narrow
for itself, and what it reports is graded as its own claim. `run_test` keeps
running the invocation the grant carried, which is why its ask carries a
workspace handle and nothing else.

ADR 0041 decides how the wall clock reaches a tool call. A `bash` call carries
its own time limit, and nothing weighed it against the time the turn had left,
so a ten-minute call could start with four minutes to go and be killed from
outside with every edit lost. The clock is read once per step boundary and
passed down by value; the executor declares the bound it would enforce through
a defaulted port method, because the key that carries it belongs to one tool.
A call that cannot finish and still leave room to report back is refused before
it starts, which is the only moment AGENTS.md #6 leaves.

ADR 0042 records how the engine reads time at all: every instant, wait and
timeout goes through `retry::Sleeper`, whose `now` joined `sleep` and `jitter`
because one double has to answer all three from one timeline. The real sources
live in one crate, `stella-time`, below every host, and the two test doubles
ship from it behind a `test-util` feature.

## The number is a shared cell

Take the number one past the highest in the table above. Two branches doing
that at once both take the same one, and each is right against its own base —
the shape AGENTS.md names for `Cargo.lock` and
`scripts/file-size-baseline.txt`. It has happened twice: 0027 was claimed by
two open pull requests at once, and 0030 by two more. The second one showed up
as a git conflict in this file and in `docs/manifest.json`, which is luck
rather than a guard — two records whose numbers sort apart share no line.

`make adr-numbering` is what asks. A pull request's checkout is the merged
tree, so it answers there; `scripts/main-canary.sh` runs it again after the
merge, because nothing re-runs a green check when `main` moves under it and
the second branch to merge carries a verdict taken while the number was still
free (`#5930`).

**Renumbering moves more than the file.** The `id:`, the heading, the
`docs/manifest.json` key, every `doc:` id citation of the record, and every
sentence anywhere in the tree that writes "ADR NNNN". That last set is the one
nothing reads: `check-doc-links` follows ids and links, `make line-citations`
reads line numbers, and a bare number in prose is invisible to both. 0031's
renumber repointed seven of them by hand. So `check-adr-numbering.py` lists
them itself when it fails, beside the number to renumber to.

**Writing those prose citations as `doc:` ids instead is a stated non-goal
here.** It would make `check-doc-links` catch a missed one, and it is the
right end state, but it is not a guard change — it is an edit to every ADR
citation in the tree and a rule for the next one, which belongs with the
larger question of whether an ADR should be numbered at authoring time at
all. Listing the citations costs nothing and answers the same need today.
