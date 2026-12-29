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

The context plane keeps memories, facts and decisions. Each one has a scope, a
time or a name. Six of those did not mean what they said.

- Recall took the whole list of domains as its scope. Every tagged memory
  matched, so the scope left nothing out.
- An edge has a start and an end in world time. Nothing wrote the start. The
  end was the clock of the scan that saw a file was gone.
- `apply_fact` can correct a fact that has one value. Nothing in the shipped
  program called it.
- If the text of a forgotten memory was written again, it came back.
- An agent could run `stella context keep` or `stella memory promote` in its
  shell. The ledger then named the person whose account it ran under.
- `export_memories_v1` lists every live memory. A reader could not ask for just
  one domain.

## Decision

**Recall scope.** A scope holds two lists. One is every domain the workspace
has. The other is the domains this query picked, and that one does the work. A
memory tagged only with other known domains is left out, and the drop report
counts it. Some memories always stay. They have no tag, or their only tags are
gone from the workspace, or they are about a file the goal named. A goal that
picks no domain leaves nothing out.

**World time.** World time says when a thing was so. A memory's anchor starts
when its file was last changed. A turn's anchor starts when the turn did. The
anchor ends at the commit that deleted the file. If there is no such commit, it
ends when the file's folder last changed. If that is no help, it ends at the
clock of the scan. `valid_to_basis` says which of these it was. A commit's date
can replace a weaker one later. A memory's anchor never ends before the memory
was written, since the file was there then. When a file comes back, its anchor
starts again as a new edge, and the gap stays on record.

**Fact correction.** `stella init` writes the list of domains as facts. Each
path is owned by one domain. That fact has one value, so it goes through
`apply_fact`. When a path moves, the new fact replaces the old one. When a path
is dropped, its fact ends.

**Forgetting.** A write never brings a forgotten memory back. The receipt names
the ones it kept hidden. Only `stella memory restore` brings one back.

**Decisions.** One table in `stella-tool-facts` lists the commands that record
what a person decided. The `bash` tool reads the command and refuses them. It
also refuses a command that names the marker described next.
Every command a model starts also carries `STELLA_AGENT_CHILD`. The CLI refuses
when it sees that.

**Names.** A name in a ledger now says where it came from. It may be the system
account, the Git settings or the environment. Or somebody typed it. The account
comes from the system, because anyone can set `USER`. An author may not approve
their own record. Every name one account goes by counts as the same author.

**Export.** A new view, `export_memory_domains_v1`, lists the domains of each
live memory. `export_memories_v1` keeps its columns, because other programs read
it.

## Limits

- The fence is not a sandbox. An agent runs as the same user as the person. A
  script can unset the variable. An agent can still edit the files under
  `.stella/rules/`. MCP servers do not carry the variable.
- The `bash` tool reads a heredoc as a script, because it may be one. Text about
  a refused command has to go through `write_file`.
- A typed `--approver` is recorded as stated. Nothing checks it.
- A goal that names no file picks no domain. Its recall runs over the whole
  workspace.
- Two domains may list the same path. The first one owns it.
- The views filter for the reader. A program that can open the file can read
  every table.

## Rejected choices

- **Cut down the full list, with no second list.** A memory tagged with an old
  domain would then look out of scope. No recall would find it.
- **Leave the end empty when Git has no date.** Recall would keep going to a
  file that is gone.
- **Add a domain column to `export_memories_v1`.** A memory can have many
  domains, so it would take many rows. A reader that counts rows would be wrong.
- **Ask the person to confirm.** A model can start a terminal of its own. Scripts
  that people run would break.
- **Sign each decision.** That takes a key the agent cannot read. Stella has no
  place to keep one today.

## Cost

Nothing new runs in the cloud, so it costs $0 a month. A scan for lost files
runs one `git log`. It gets one second when a session starts and ten in
`stella memory validate`. `context.db` moves to schema version
15 the next time Stella opens it. That adds one view.
