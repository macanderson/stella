---
id: adr/0050-recorded-context-says-what-it-knows
title: "ADR 0050: Recorded context says what it knows"
status: implemented
---

# ADR 0050: Recorded context says what it knows

- Status: accepted
- Date: 2026-12-29
- Not part of the Phase 0 series.

## Context

The context plane keeps memories, facts and decisions. Each one carries a
scope, a time or a name. Six of those did not mean what they said.

- Recall passed the whole domain taxonomy as its scope. Every tagged memory
  matched it, so the scope left nothing out.
- An edge has two world-time columns. No production caller wrote the start.
  The end was the clock of the scan that noticed a file was gone.
- `apply_fact` can correct a fact that has one value. Nothing in production
  called it.
- Writing the text of a forgotten memory again made it live again.
- An agent could run `stella context keep` or `stella memory promote` in its
  shell. The ledger then named the person whose account it ran under.
- `export_memories_v1` lists every live memory. A reader that should see one
  domain had no way to ask for it.

## Decision

**Recall scope.** A scope holds two lists: the workspace's vocabulary, and the
domains this query selected. The second one partitions. A memory tagged only
with other known domains is left out, and the drop report counts it. Untagged
memories, memories whose only tags the workspace has dropped, and memories
attached to a file the goal named all stay. A goal that selects no domain
narrows nothing.

**World time.** World time records when something was so. An anchor starts at
the file's modification time, or at the start of the turn for an episode. It
ends at the commit that deleted the file. Without such a commit it ends by the
time the file's folder last changed. Only when neither can answer does it end
at the clock of the scan. `valid_to_basis` says which of the three it was.

**Fact correction.** `stella init` writes the taxonomy as facts: each path is
owned by one domain. That is a fact with one value, so it goes through
`apply_fact`. A path that moves to another domain has its old fact superseded.
A path that leaves the taxonomy has its fact ended.

**Forgetting.** A write never lifts a tombstone. The receipt names the memories
it kept hidden, and `stella memory restore` is the only way back.

**Decisions.** The commands that record a person's decision are listed once, in
`stella-tool-facts`. The `bash` tool refuses them by reading the command. Every
command a model starts also carries `STELLA_AGENT_CHILD`, and the CLI refuses
when it finds it. A recorded name now carries its basis: the operating system
account, the Git configuration, an environment variable, or a name somebody
typed. The account comes from the operating system, because anyone can set `USER`.
The rule that an author cannot approve their own record treats every name one
account answers to as one person.

**Export.** A new view, `export_memory_domains_v1`, lists each live memory's
domains. `export_memories_v1` keeps its columns, because programs outside this
repository read it.

## Limits

- The decision fence is not a sandbox. An agent runs as the same operating
  system user as the person. A script can unset the variable, and an agent can
  still edit the files under `.stella/rules/`. A tool server started by the
  Model Context Protocol client is not marked.
- A typed `--approver` is recorded as stated. Nothing checks it.
- A goal that names no file selects no domain, so its recall still runs over the
  whole workspace.
- When two domains list the same path, the first one owns it.
- The export views filter for the reader. A program that can open the file can
  read every table.

## Alternatives rejected

- **Narrow the vocabulary instead of adding a query list.** A memory tagged with
  a retired domain would then look out of scope, and it would drop out of every
  recall.
- **Leave the end of an anchor empty when Git cannot date it.** Live recall
  would keep following an edge to a file that is gone.
- **Add a domain column to `export_memories_v1`.** A memory can have several
  domains, so one row per memory would become several, and readers that count
  rows would be wrong.
- **Ask for confirmation at a terminal.** A model can start a terminal of its
  own, and scripts a person runs would break.
- **Sign each decision.** It needs a key an agent on the same account cannot
  read. Stella has no place to keep one today.

## Cost

Nothing new runs in the cloud, so the monthly cost is zero. A scan for missing
files runs one `git log`, limited to ten seconds. `context.db` moves to schema
version 15 the next time Stella opens it, by adding one view.
