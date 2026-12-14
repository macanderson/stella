---
id: adr/0049-the-serve-caps-sit-far-above-one-hosts-load
title: "ADR 0049: The serve caps sit far above one host's load"
status: implemented
---

# ADR 0049: The serve caps sit far above one host's load

- Status: accepted
- Date: 2026-12-14
- Not part of the Phase 0 series.

## Context

`stella-serve` has two compile-time ceilings. `MAX_LIVE_TURNS` in
`crates/stella-serve/src/state.rs` bounds the turns registered at once.
Each live turn owns an OS thread. `MAX_SESSIONS` in
`crates/stella-serve/src/sessions.rs` bounds the sessions retained at once.
Each session holds a transcript in memory.

The caps were 32 and 64. The comment on the first said 32 was far past any
real host. That claim did not hold. Oxagen's business hub drives one
`stella-serve` process and needs 50 sessions running at once, each with a
turn in flight. The hub queues on the `429`, so all 50 finish, but only 32
run at a time.

## Decision

Keep both caps as consts. A host that could raise a cap could remove it, and
the caps exist to bound threads and memory against a caller with the token.
Raise them so the backstop sits far above any one host's load:

- `MAX_LIVE_TURNS` is 128. Each session thread takes the standard library's
  default stack, 2 MiB of address space that Linux commits only as the stack
  grows. 128 turns reserve about 256 MiB and touch far less.
- `MAX_SESSIONS` is 256, twice the turn cap, as before. A session is idle
  most of its life. The cap bounds how many transcripts are retained, not
  their bytes. The system prompt is never compacted, and the 8 MiB request
  body cap is its only limit, so in the worst case 256 sessions pin about
  2 GiB of system prompts alone. A session with a live turn also holds a
  clone of its history until the turn settles. In a typical case, compaction
  holds a transcript near the default budget of 150,000 estimated tokens.
  At about four bytes a token that is about 600 KB, or on the order of
  150 MB for 256 sessions. That figure is an estimate, not a ceiling,
  because compaction counts estimated tokens rather than bytes.

Tests pin both numbers as literals, so a later change to either has to change
a test too.

## What was checked

Nothing else in the crate is sized to the old caps:

- The reverse-request table (`Pending`) belongs to one turn. It is not a
  shared table with a slot per turn.
- The frame channel is unbounded. Each turn bounds its replay ring with
  `history::DEFAULT_RETAINED_FRAMES`. It caps its queue of droppable frames
  with `backlog::DEFAULT_MAX_QUEUED_FRAMES`. Frames the host must see, such
  as reverse requests and the terminal frame, bypass that cap, and the
  protocol limits them instead: a reverse request parks the turn until it
  is answered. All of this is per turn, so the memory it pins grows with the
  cap and no faster.
- The throttle has one token bucket, for `401` answers. It does not count
  turns.
- Reclamation runs off the cap itself, so it needs no number of its own.
- Connections are unbounded by design. 128 streams and their result posts
  fit inside the usual open-file limit of 1024.
- `calibration::MAX_TRACKED_PROVIDERS` is also 64, but it counts provider
  ids, not sessions.

## Consequences

A full server holds four times the threads it could before. An operator who
runs `stella-serve` in a container with a tight pid limit or memory limit
should leave room for 128 session threads and 256 transcripts. Size memory
from the worst case above when the host's system prompts are large. Bounding
retained bytes directly would need a separate budget on admission, which
this decision does not add.

## Alternatives

- **A config field.** Rejected for the reason in the Decision: the caps are
  the server's own backstops, not host policy.
- **No cap.** Rejected. A caller with the token could then create threads
  until the process failed.
- **A pool of worker threads in place of one thread per turn.** A turn parks
  on reverse requests for minutes at a time, so a pool would have to be as
  large as the cap to avoid stalling turns behind each other. It would change
  the session's threading model and buys nothing at 128.
