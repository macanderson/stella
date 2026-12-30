# stella-tools

The built-in tool set the agent loop calls, and the mechanisms every session
tool — built-in, custom, or MCP — runs through. Every tool implements the
[`Tool`](src/registry.rs) trait, takes model-produced JSON in, and returns a
`ToolOutput` — success, or an error whose message names the failure.
`ToolRegistry` is the crate's public face and the adapter behind
`stella-core`'s `ToolExecutor` port.

The dispatchable surface is the rows of [`catalog`](../stella-tool-facts/src/catalog.rs) —
that table is the count — in the groups below. The first three are
the **working surface** — the rows that touch the world outside the process,
and the reason the risk column in [`catalog`](../stella-tool-facts/src/catalog.rs) earns its
keep; the rest are coordination state that dies with the session:

- **The shell** — `bash` ([`src/bash.rs`](src/bash.rs)), the one built-in that
  runs a command nobody bounded, and the only non-delegation row graded `High`.
- **File CRUD** — `read_file` ([`src/read.rs`](src/read.rs)), `write_file`
  ([`src/write.rs`](src/write.rs)), `edit_file` ([`src/edit.rs`](src/edit.rs)),
  `delete_file` ([`src/delete.rs`](src/delete.rs)), every path confined by the
  held root descriptor in [`src/rootfd.rs`](src/rootfd.rs) rather than by a
  `starts_with` on a resolved string.
- **Code search** — `search` ([`src/search.rs`](src/search.rs)), read-only but
  deliberately *not* speculation-safe: its semantic rung writes embeddings
  through while it ranks, so it is not free to run twice.
- **Sub-agent delegation** — `delegate` ([`src/subagent.rs`](src/subagent.rs)),
  which spawns read-only child turns through a host-attached dispatcher.
- **The session task board** — `task_create` / `task_list` / `task_start` /
  `task_complete` / `task_cancel` / `task_assign`
  ([`src/tasks.rs`](src/tasks.rs), over the board in
  [`src/tasks/board.rs`](src/tasks/board.rs)); `task_assign` additionally queues a
  sub-agent spawn request the session driver drains.
- **Session scratch state** — `save_state` / `get_state` / `list_state` /
  `delete_state` ([`src/scratch.rs`](src/scratch.rs)), backed by a
  self-deleting `TempDir` the registry owns.
- **The environment report** — `get_environment`
  ([`src/environment.rs`](src/environment.rs)).
- **One question back to the driver** — `ask_question`
  ([`src/ask.rs`](src/ask.rs)), answered through the host-attached responder
  in [`src/registry/question.rs`](src/registry/question.rs).
- **The forge** — `pull_request` / `issue` / `watch_ci`
  ([`src/forge.rs`](src/forge.rs)), over host-attached provider ports. Eleven
  verbs on three schemas, and every body signed in Rust on the way out.

## Direction — this surface is closed

Stella's product goal is an extensible turn loop whose extension happens *outside*
the binary: capabilities arrive as MCP servers, workspace custom tools, or plugins
(`doc:turn-loop-wrappers`, #3246), never as one more built-in. The list above
is the set of verbs an agent needs to do work in a repository — run a command,
read and change files, find code, coordinate itself — and nothing beyond it. It
is closed rather than merely short: a built-in is a thing every
embedding host pays for whether it wanted it or not, and the mechanisms in this
crate (the registry, the sandbox, the read-only contract, the subprocess-env
scrub) are what a third-party tool inherits by going through the same door.

### The one row added since that was written, and why it could not be a plugin

`ask_question` (#4212) is the exception, and it is recorded here rather than
quietly absorbed, because "the surface is closed" is only worth anything if
crossing it costs an argument. The test the rule sets is whether the
capability is one an agent *fundamentally cannot work without*. Three
properties make this one structurally un-outsourceable rather than merely
desirable:

- **It needs the host's driver, which no plugin has.** Answering means
  rendering a card on the Command Deck's own render loop, or on the plain
  TTY's stdin — surfaces inside this binary. An MCP server can ask a question
  of *its* operator; it cannot ask the human watching this turn.
- **It needs the attribution stack to know who is asking.** The
  agent-to-agent case is the whole point, and it is resolved from
  `HookBus::current_agent()` — runtime state a tool outside the process
  cannot read and, more importantly, that a model must not be able to forge.
- **It reaches a sub-agent only by being `read_only`.** `ReadOnlyTools`
  filters the child's surface on that flag. A delegated child's tool set is
  assembled by the engine, so a capability that is not a built-in is not in
  it at all — an MCP `ask` tool would be invisible to exactly the agent that
  most needs to ask.

What the rule still buys, and what this row honours: it is one tool, not a
family (`ask_question`, not `ask` + `confirm` + `choose`), and it is
single-purpose — the batch is one operation, and no parameter selects a
different one.

Two rules that follow, and that this crate is the enforcement point for. The
**single-purpose rule** (invariant #9) is not style: per-tool policy has to be able
to withhold a destructive verb without withholding a benign one, so a parameter may
scope an operation and never select one. And `read_only` is a **contract the engine
concurrency model relies on** — a read tool with a mutating arm cannot declare it
honestly, and the speculation pump will happily run that tool several times in one
step.

Any capability *beyond* those verbs reaches the model as a **custom script tool**
([`src/custom.rs`](src/custom.rs) — a TOML manifest beside a script, no
registry edit), an **MCP tool** (`stella-mcp`, merged above this registry by
the CLI), or a CLI session-layer tool. This crate is also where the tool
*mechanisms* live regardless of which surface a tool arrives on: operator
tool policy ([`policy`](../stella-tool-facts/src/policy.rs)), skill `allowed-tools` grants
([`src/skill_grant.rs`](src/skill_grant.rs)), the tool-foundry
adoption plane ([`src/foundry_gate.rs`](src/foundry_gate.rs),
[`src/foundry_witness.rs`](src/foundry_witness.rs)), the extension hook
runner and its approval bridge ([`src/hook_runner.rs`](src/hook_runner.rs),
[`src/hook_bridge.rs`](src/hook_bridge.rs)), and the subprocess hygiene
every spawn path shares ([`subprocess_env`](../stella-tool-facts/src/subprocess_env.rs),
[`src/exec.rs`](src/exec.rs)).

## Where it sits

Depends on `stella-protocol` (`ToolOutput`/`ToolSchema`), `stella-core` (the
`ToolExecutor` port, the hook bus, the task board, the MCP-usage ledger),
`stella-store` (the foundry adoption ledger), `stella-home` (the
user-global custom-tools directory), and `stella-diff` (the differ
`write_file` and `edit_file` run over the bytes they read and wrote —
[`src/own_change.rs`](src/own_change.rs) — so a change the work-tree
measurement cannot see still carries its diff). It builds no binary.

`stella-cli` is the real consumer: it constructs the registry and layers
custom script tools and MCP tools around it. `stella-tui` and `stella-fleet`
depend on the crate for exactly one thing —
`subprocess_env::scrub_sensitive_env`, so their own spawns share the single
credential deny-list rather than growing a second one that drifts.

### The `graph` feature

`stella-graph` and `stella-embed` sit behind a `graph` cargo feature. It is
on by default, so `stella-cli` and every shipped build resolve the same
dependency set they always did.

Turn it off and this crate builds with no tree-sitter grammar. That drops 22
edges from the dependency tree, which is what an embedding host or a
plugin-only build is trying not to compile. It also drops the `search` tool,
because every rung of `search` ranks over the code-graph index. The catalog
declares that rather than leaving the row quietly unregistered:
`stella-tool-facts` grades it `Availability::BuildFeature("graph")`, this
crate publishes what it built as `BUILD_FEATURES`, and
`tests/graph_feature_witness.rs` checks that the two agree in both builds.

A build with no index still answers the mutation tools' graph questions. It
answers `None` to all of them, through `graph_fact::Unindexed`, which is what
the trait already means by "no index answered".

`.github/workflows/tools-no-graph.yml` compiles, documents and tests the
feature-off configuration, and `make no-graph-tree` asserts the tree-sitter
edges are really gone. rusqlite is not gone: `stella-store` is still an
unconditional dependency, and `#6423` tracks that seam.

## Boundary — does this change belong here?

This crate owns the built-in tools — everything the model can invoke by name
through `ToolRegistry::execute` — and the mechanisms above. If a planned
change gives the model a new callable capability, changes what an existing
tool does, or must apply to every tool call (a hook stage, a policy check on
the dispatch path), it lands here. A new built-in tool is a new module in
this crate — implement `Tool`, register it, add its catalog line (the recipe
under Extending it) — never a new crate, and never an engine edit, because
the engine sees only `schemas()` and `execute(name, input)`.

Two neighbours take what this crate must not. Deciding *whether* or *when* a
tool runs — speculation, retry, compaction, budget, hook *matching* — is
I/O-free engine logic and belongs in [`stella-core`](../stella-core) behind a
port (AGENTS.md invariant #2): this crate implements `ToolExecutor`; it never
drives it. The test is whether the engine asks the question. It does not ask
what a session may write, which is why
[`src/workspace_scope.rs`](src/workspace_scope.rs) came here from
`stella-core`: the file tools enforce that policy and `stella-cli`'s
`--allow-dir` reads the same answer through this crate, so one copy serves
both. A tool whose
implementation lives in an external server process is an MCP tool, reached
through [`stella-mcp`](../stella-mcp)'s client — do not teach this crate a
wire protocol just to reach a tool. Cheaper than either, a tool that needs
no Rust is a custom script tool and costs no code here (see Extending it).

## God files

This crate has no god files: no file exceeds the gate's 1500-line ratchet
(`scripts/check-file-size.sh`), and none may appear — a new file crossing
1500 lines fails the gate outright, and `scripts/file-size-baseline.txt`
accepts no new entries. When a file here approaches the limit, split it
before it crosses: new registry logic goes in a sibling submodule
(`src/registry/approval.rs`, `src/registry/executor.rs`, and
`src/registry/validate.rs` are the precedent), with only the call site
landing in `registry.rs`.

## Layout

Four modules moved out. The tool table, the tool switches, the environment
scrub, and the index-readiness policy now live in
[`stella-tool-facts`](../stella-tool-facts). A screen reads them. A screen
must not link an executor to do that. This crate re-exports each one, so the
old path still works.


| File | What it holds |
|---|---|
| [`src/lib.rs`](src/lib.rs) | The module list and the crate doc — what is dispatchable and what is mechanism. |
| [`src/registry.rs`](src/registry.rs), [`src/registry/approval.rs`](src/registry/approval.rs), [`src/registry/executor.rs`](src/registry/executor.rs), [`src/registry/validate.rs`](src/registry/validate.rs) | The `Tool` trait, `ToolRegistry`, construction, and the single `execute` path all cross-cutting behaviour hangs off. `approval.rs` is the `tool.call.requested` blocking policy chain plus the #2676 interactive approval flow (a `RequireApproval` parks on an injected responder with a TTL instead of dead-ending); `executor.rs` is the `ToolExecutor` port impl (`schemas`/`execute` plus the drains and aggregations the engine reads); `validate.rs` is dispatch-time input validation against the advertised schema (#3144). |
| [`catalog`](../stella-tool-facts/src/catalog.rs) | The canonical tool table. Open it to add a tool or to answer "is this name taken / is it read-only / how is it graded". |
| [`src/contracts.rs`](src/contracts.rs) | The trust boundary in one function (#2716): a name in the catalog resolves to a **reviewed** `ToolContract` carrying its declared risk; every other name — MCP, a customer's manifest, one this build never heard of — resolves to an untrusted contract graded `High`, whose `read_only` claim buys it nothing. Sound only because `RESERVED_NAMES` is aliased to `ALL_NAMES`, which its tests assert rather than assume. |
| [`src/gated.rs`](src/gated.rs) | `GatedToolSet` — where an `AuthzGate` is actually called. A decorator rather than registry-internal logic, because the registry sees only the built-ins while custom and MCP tools (the ones most worth governing) are layered above it. Enforces at `execute()` and deliberately not at `schemas()`: an authorization decision can depend on the input, which does not exist while building the advertised list. |
| [`src/bash.rs`](src/bash.rs) | The `bash` tool: one shell command in the workspace root, with the timeout backstop, the scratch-dir export, and the same subprocess hygiene every other spawn path here goes through. |
| [`src/read.rs`](src/read.rs), [`src/write.rs`](src/write.rs), [`src/edit.rs`](src/edit.rs), [`src/delete.rs`](src/delete.rs) | The four file tools. Split one-per-verb rather than one `file` tool with a `mode`, because invariant #9 requires a policy to withhold `delete_file` without withholding `read_file`. |
| [`src/rootfd.rs`](src/rootfd.rs) | Path confinement by *held directory descriptors* (#938) — `openat(… O_DIRECTORY \| O_NOFOLLOW)` per component, `..` popping the descriptor stack, bounded symlink expansion re-walked from the root. The reason a rename or a planted symlink cannot re-point a path between the check and the open; `resolve_within_root` in `lib.rs` answers about a *name* and is not sufficient on its own. |
| [`src/durable_write.rs`](src/durable_write.rs) | Durable in-place replacement for `write_file` and `edit_file`. A plain `O_TRUNC` write destroys the old bytes before the new ones land, so a crash in that window left the *user's own source file* truncated with the replacement nowhere on disk. Deliberately not the temp+rename helper Stella uses for its own state: rename replaces the inode, and #617 ruled that out for files the user owns. |
| [`src/search.rs`](src/search.rs), [`src/search/`](src/search) | The `search` tool and its strategy rungs, including the semantic rung whose embedding write-through is why the tool is read-only without being speculation-safe. [`src/search/budget.rs`](src/search/budget.rs) is the depth ladder and the character budget behind it — pure sums, no I/O; it came down from `stella-core`, where the engine never called it. |
| [`src/subagent.rs`](src/subagent.rs) | The `delegate` tool: sub-agent delegation over a host-attached dispatcher (#922), with turn controls and a spend ledger the engine drains at step boundaries. |
| [`src/tasks.rs`](src/tasks.rs) | The six `task_*` tools over the session board, plus `task_assign`'s spawn queue. |
| [`src/tasks/board.rs`](src/tasks/board.rs) | `TaskBoard` — the transition rules those six tools enforce; records `SpawnRequest`s rather than spawning. It left `stella-core` because the engine names the board through a closure and never the type. |
| [`src/scratch.rs`](src/scratch.rs) | The scratch state plane: `ScratchDir` and the four state tools. |
| [`src/environment.rs`](src/environment.rs) | `get_environment` and the shared environment-identity probes the CLI prompt renders from (#2697). |
| [`src/forge.rs`](src/forge.rs), [`src/forge/`](src/forge) | The three forge tools and the redirect that keeps `gh` from going around them. `pull_request` and `issue` carry the write verbs, `watch_ci` reads one branch's checks, and every body goes through `stella_autonomy::sign` after the model has stopped having a say — the reason these are tools rather than prompt instructions, since a hook may deny a `gh` call but may not rewrite it. |
| [`src/forge/redirect.rs`](src/forge/redirect.rs) | Why `gh pr create` in `bash` is refused and `gh pr view` is not: a `bash` command is refused only where a forge tool covers the same verb *and* a provider is attached. The refusal names the tool and the action rather than saying no, because a bare denial teaches a model to reach for `gh api` instead. |
| [`policy`](../stella-tool-facts/src/policy.rs) | `ToolPolicy` — the operator's `"tools"` switches, resolved exact-name-first, then group, then wildcard; scope composition by union of denials. |
| [`src/skill_grant.rs`](src/skill_grant.rs) | A skill's `allowed-tools` grant as `ToolPolicy` algebra (#2682): the grant policy, per-name `operator ∧ grant` intersection, and resolution against an advertised surface. |
| [`src/custom.rs`](src/custom.rs), [`src/validate.rs`](src/validate.rs) | Developer-defined TOML script tools — lenient discovery for a session, strict validation for `stella tools --validate` — and `CustomToolSet`, the decorator that layers them over an inner executor. |
| [`src/foundry_gate.rs`](src/foundry_gate.rs), [`src/foundry_witness.rs`](src/foundry_witness.rs) | The tool foundry: the adoption gate that keeps a staged tool withheld until a human adopts them (re-checked at launch), and the witness run that proves a staged tool works. Staging the `<name>.toml` + `<name>.sh` pair under `.stella/tools/proposed/` is a hand step — the machine-authoring pass was retired in #3629 for want of a caller. |
| [`src/command_words.rs`](src/command_words.rs) | Which program a shell command runs, and which subcommand of it. The forge redirect reads it for `gh`, and the refusal of a person's decision reads it for `stella`. |
| [`src/exec.rs`](src/exec.rs) | Shared subprocess plumbing for the three spawn paths this crate owns (`bash`, custom tools, shell hooks): the capped two-stream capture, the process-group cancellation backstop (`GroupKillGuard`), and the one model-facing middle-out elision. |
| [`subprocess_env`](../stella-tool-facts/src/subprocess_env.rs) | The credential deny-list and env hygiene applied as the last env mutation before any model- or repo-controlled spawn. Downstream crates use this, never a copy. |
| [`src/hook_runner.rs`](src/hook_runner.rs) | The real-I/O half of the hooks framework (`stella-core` owns matching and blocking). |
| [`src/hook_bridge.rs`](src/hook_bridge.rs) | The shell-hook → approval-flow bridge (#2684): implements the engine's `ApprovalRoute` port over the #2676 `ApprovalBroker`. |
| [`src/input.rs`](src/input.rs) | Typed reads of a tool's JSON input (#1267) — the "absent" vs "present but wrong type" distinction the dispatch validator and the tools share. |
| [`src/loop_comparability.rs`](src/loop_comparability.rs) | One row per catalog name declaring how its output relates to loop comparison (#2706), plus the sentinel that drives every non-exempt tool twice through the real registry and compares what came back. The `stella-core` loop detector's input contract, enforced instead of assumed — see the Gotchas entry below. |
| [`src/agent_use.rs`](src/agent_use.rs) | The per-session agent-invocation ledger. |
| [`src/workspace_scope.rs`](src/workspace_scope.rs) | What a session may see and what it may change: reads are open, writes are confined to the workspace plus operator grants, and the origin project of a worktree session is hidden from both. Pure predicates over already-resolved paths — [`src/rootfd.rs`](src/rootfd.rs) does the resolving, and closes the race this cannot. |

## Key concepts

**One dispatch path.** `ToolRegistry::execute`
([`src/registry.rs`](src/registry.rs)) is the only way a built-in runs, and
everything cross-cutting lives in that one function, in order: the
`tool.call.requested` blocking hook chain (a `modify` decision replaces the
input, and every later stage must see the replacement); dispatch-time input
validation against the advertised schema; execution; observer events. New
cross-cutting behaviour belongs here, not sprinkled into tools.

Since #2793 the hook-chain-and-approval half of that list is reachable as a
**port** rather than only from inside this function: `ToolRegistry` implements
`stella_core::ports::DispatchGate`, and `execute` runs through the same entry
rather than a second copy that happens to agree. That exists because a
decorator which dispatches a name of its own — `McpToolSet`, `CustomToolSet` —
never reaches `execute` at all, so before #2793 a blocking handler returning
`Deny` stopped a built-in and did not stop an MCP tool with the same effect.
A decorator therefore has two obligations: call `admit_dispatch` before running
a name it owns, and **forward `dispatch_gate()` for the names it merely passes
through** — a decorator that lets the `None` default stand silently disarms the
gate for everything beneath it.

**The catalog is the single declaration point.**
[`catalog`](../stella-tool-facts/src/catalog.rs) declares every dispatchable name once,
with its `read_only` and `speculation_safe` flags and its policy group.
Everything else derives from it: the registry's expected-name pin, the
read-only partition, `custom::RESERVED_NAMES` (aliased straight to
`ALL_NAMES`, so a custom manifest cannot shadow a built-in), and the
generated per-tool reference under `docs/tools/`. It exists because those
used to be hand-maintained integers in six places: parallel PRs each bumped
the same number off the same base and squash-merged to a
plausible-but-wrong count with no conflict. The `read_only` flag is
behavior, not documentation — `stella-core`'s dispatch grouping and
`ReadOnlyTools` both key on it.

**Custom tools are gated, not just discovered.** A directory scan returns an
`UngatedDiscovery`, and the only way to get runnable `CustomTool`s out of it
is `foundry_gate::gate_report` — so a new discovery site cannot skip the
adoption ruling by accident (forgetting is a compile error). Hand-written
manifests pass through untouched; self-authored (foundry-provenance)
manifests register only if the workspace adopted them, a human enabled them,
and their bytes still match what their witness ran against — re-checked at
the moment of launch, not just at scan time.

**A plugin's tool is the plugin's, not the user's (#3380).** An installed
plugin may ship script tools in `<plugin_dir>/tools/*.toml`, and
`custom::discover_with_plugins` scans those directories **last**, so a
package can never take a name the user's own `.stella/tools` or
`~/.stella/tools` already defines — the collision is reported and the user's
copy is the one that runs. Everything found there is stamped
`CustomTool::contributed_by` **from the directory it was read out of**, never
from anything the manifest says, and `CustomTool::principal` turns that into
`Principal::Plugin(name)`: `GatedToolSet::with_tool_principals` carries the
map, so an authorization gate is asked about the *package* for a call into a
package's script and about the session's own caller for everything else. The
host (`stella-cli`'s `plugin_cmd::package`) decides which directories exist
at all — which is where the install consent and the untrusted-checkout trust
gate live.

**A manifest's claims are claims, never facts (#3287).** A
`.stella/tools/*.toml` may declare `read_only`, `risk`, `idempotent` and an
optional `[output_schema]`, and every one of them is a self-report: they ride
the tool's `ToolContract` (via `CustomToolSet::contracts()`) at
`Provenance::Declared`, where display and policy can see them — but the
*advertised* `ToolSchema` keeps `read_only: false`, so a claim never buys
concurrent dispatch or a place inside `ReadOnlyTools`' fence. A claimed risk
may only ever *raise* the declared `High` grade (to `Destructive`), never
lower it. The one route from claim to trust is the foundry adoption gate;
nothing else upgrades provenance. A declared `[output_schema]` is enforced:
the script's stdout must be JSON matching it, or the call fails as the
tool's own `Internal` defect.

## Gotchas

- **A tool's timings never go in its `ToolOutput`.** That value is what
  `stella-core`'s loop detector keys on — `exact_repeat_threshold` counts
  identical *(name + input + output)* calls and the stagnation rung counts
  byte-identical outputs from one tool — so an elapsed time in a result
  makes both rungs permanently blind for that tool.

  Since #2706 this is a check rather than a sentence.
  [`src/loop_comparability.rs`](src/loop_comparability.rs) carries one row per
  catalog name declaring `Deterministic`, `VolatileWithNormalizer` (the
  `read_file` footer, which names the `stella-core` seam that strips it) or
  `ExemptWorldState` with a rationale. Totality is enforced against
  `catalog::ALL_NAMES` from both directions, so a tool added without a row
  fails the suite; and every non-exempt row is **driven twice through the
  real registry** against a restored fixture, with the raw bytes compared on
  the deterministic arm and raw-differ-then-normalized-match on the volatile
  one. Adding a tool means adding its row and its probe in the same change.
- **`schemas()` is sorted by name deliberately.** The list is serialized
  verbatim at position 0 of the prompt prefix and `HashMap` iteration order
  is per-process randomized. Prompt caching is a byte-level prefix match, so
  an unsorted list means every process writes a divergent cache entry.
- **Three env hygiene rules before any spawn**, all in
  [`subprocess_env`](../stella-tool-facts/src/subprocess_env.rs). Scrub
  `GIT_REPO_ENV_VARS`: when Stella runs from inside a git hook (the pre-push
  gate), an inherited `GIT_DIR` aims every git call at the *outer* repo.
  Scrub `FORCED_COLOR_ENV_VARS`: everything here writes to a captured pipe,
  so an inherited `CLICOLOR_FORCE=1` wraps parseable output in ANSI escapes.
  And apply `scrub_sensitive_env` as the *final* env mutation on anything
  that can run model- or repository-controlled code — a second credential
  list elsewhere drifts.
- **No lock guard may cross an `.await`.** `execute` clones the
  `Arc<dyn Tool>` out of the map before awaiting — otherwise the future
  stops being `Send`.
- **Every `pre_exec(setsid)` spawn site uses `exec::GroupKillGuard`.** A
  `setsid` child is in its own session, so Ctrl-C's SIGINT never reaches
  it; the guard is the only thing that reaps the tree when the driving
  future is dropped.
- **`STELLA_SCRATCH` is injected *after* the scrub, never before.** `bash`
  exports the session scratch directory to its child
  ([`subprocess_env::inject_scratch_env`](../stella-tool-facts/src/subprocess_env.rs)) so a working
  file has somewhere to live that is neither the workspace — where it would
  land in the turn's diff — nor `/tmp`, where it would outlive the session.
  The scrub is a deny-list pass over the inherited environment, so a value set
  before it is a value it can remove. An absent scratch directory injects
  nothing rather than an empty string a child would read as a valid path.
- **`bash` and custom tools mark their child as started by a model.**
  `person_decisions::mark_agent_child` sets `STELLA_AGENT_CHILD` after the
  scrub, and the CLI reads it to refuse the commands only a person may run. A
  new way to run a command a model chose has to call it too.

## Testing

```bash
make test-tools          # or: cargo test -p stella-tools
```

Coverage is inline `#[cfg(test)]` modules next to the code. Registry tests
construct through `ToolRegistry::new` in a fresh tempdir, so tool counts
depend on nothing in the host environment. The suites under [`tests/`](tests/)
exercise the crate through its public surface only —
[`tests/approval_witness.rs`](tests/approval_witness.rs) is the #2676 approval
flow. Two suites need a credential:
[`tests/chunk_retrieval_witnesses.rs`](tests/chunk_retrieval_witnesses.rs) (the
three #3089 retrieval witnesses) and
[`tests/relevance_calibration.rs`](tests/relevance_calibration.rs) (the #3096
score-distribution measurement the three relevance constants are set from —
run it with `--nocapture`, since its output *is* the result). Both are
`#[ignore]`d until `VOYAGE_API_KEY` (or `STELLA_EMBED_URL` +
`STELLA_EMBED_MODEL`) resolves, so a plain `cargo test` reports them as
`ignored, <reason>` rather than as a pass they never earned, and both panic
rather than pass when asked for with `-- --ignored` and no backend answers.
The foundry
carries property tests (every detector proposal must author and round-trip
through the real manifest parser), as does the approval precedence ladder.

## Extending it

Adding a built-in tool:

1. Add a module under `src/` with a `//!` header saying what the tool is
   *for* and why it exists. Study a sibling of similar shape first.
2. Implement `Tool`: `schema()` (name, model-facing description, JSON
   Schema, honest `read_only`) and `execute(input, root)`. Return
   `ToolOutput::Error` with a message that names the failure — never panic
   on model input.
3. Register it in `ToolRegistry::new` ([`src/registry.rs`](src/registry.rs)).
4. Add exactly one line to the `catalog!` invocation in
   [`catalog`](../stella-tool-facts/src/catalog.rs). Nothing else needs a count bumped.
5. Regenerate the per-tool reference (`make tool-docs-update`).
6. Write the witness test.
7. Ensure the tool follows AGENTS.md invariant #9 (tool-first,
   single-purpose) — one thing, no mode flags.

Until steps 3 and 4 agree these fail, by name rather than by an off-by-one:
`registry_advertises_exactly_the_catalog_tool_set`,
`an_undeclared_tool_fails_the_catalog_pin_by_name`,
`read_only_flags_partition_the_registry_correctly`, and
`every_registry_tool_is_reserved_against_custom_shadowing` in
`registry/tests.rs`.

A tool that needs no Rust at all is a **custom script tool** — a TOML
manifest next to a script under `.stella/tools/` or `~/.stella/tools/`,
discovered at startup with no registry edit. See
[`src/custom.rs`](src/custom.rs) and
[`../../website/content/docs/agent-tools/custom-tools.mdx`](../../website/content/docs/agent-tools/custom-tools.mdx).

## See also

- [`../../AGENTS.md`](../../AGENTS.md) — "Architecture: ports, not
  direct dependencies" (ports and the no-I/O rule) and invariant #9 (tool-first,
  single-purpose).
- [`../stella-core/src/ports.rs`](../stella-core/src/ports.rs) — the
  `ToolExecutor` port this crate implements, and the `ReadOnlyTools` view
  built from `read_only`.
- [`../../website/content/docs/agent-tools/index.mdx`](../../website/content/docs/agent-tools/index.mdx),
  [`hooks.mdx`](../../website/content/docs/agent-tools/hooks.mdx),
  [`permissions.mdx`](../../website/content/docs/agent-tools/permissions.mdx)
  — the user-facing tool reference, the hook events the registry emits, and
  the permission model.
