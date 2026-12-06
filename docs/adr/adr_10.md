# ADR 10: Due dates and two recurrence modes

Status: Accepted (first slice implemented per [ADR 13](adr_13.md))
Date: 2026-12-06
Replaces the future scheduling proposal in [ADR 2](adr_2.md) if accepted.
Extends, but does not change the shipped v0.1 scope in [ADR 7](adr_7.md).

## Context

Due dates activate tasks. Uncompleted active tasks appear in Overdue on later
days. The user distinguishes `every` (fixed schedule, closing superseded pending
work as Not done) from `every!` (generate only after completion, keeping overdue
work open indefinitely). The old roadmap's fixed-only recurrence and accumulated
pending backlog no longer describe the requested direction.

## Decision

Propose separate definitions, immutable schedule revisions, and historical
occurrences, as detailed in [the data/API design](../data-api-design.md).
Replace the existing `/api/v1` task/profile contract in place; do not introduce a
parallel API version or compatibility mode. Ship the server and matching web,
Android, and Windows apps together. New tasks require date-only due dates and a
confirmed user IANA timezone. Completion/closure instants remain UTC.

`fixed` recurrence is anchored to the confirmed start date. At each successor's
activation, close its pending predecessor as `not_done`, never as completed.
`after_completion` recurrence creates one successor transactionally from the
actual completion's calendar date in the schedule timezone. Support bounded
day/week/month/year intervals in both modes. Keep at most one pending occurrence
per definition, and retain every missed fixed date in history.

## Development choices

- Keep calendar rules and state transitions in Rust domain services shared by
  REST and MCP. Use an injected clock and a maintained timezone library.
- Use an in-process worker, persistent generation cursors, bounded catch-up,
  uniqueness constraints, and short serialized SQLite writes.
- Use typed statuses with distinct completion and closure metadata. Preserve
  anchor-based month clamping without drift for fixed schedules.
- Replace the existing task API contract directly and update all matching apps
  together. Preserve old tasks as undated one-offs with original IDs/timestamps.
- Defer reopening, arbitrary weekday rules, due times, labels, and notifications.
- Alternatives: accumulating every missed occurrence as pending; moving one
  task's date; skipping outage history; generating `every!` from its old due date.

## Reasons

The two modes express different user intentions. Explicit statuses distinguish
missed work from completed work. Stable occurrences preserve history without an
unbounded actionable backlog. Calendar dates avoid timezone conversion of due
dates, while storing schedule timezone makes completion-relative rules stable.
A coordinated breaking contract is simpler while app versions are expected to
match.

## Consequences and verification

ADR 13 implements the first slice of this design through migration `0003`, the
replacement contract, and all three clients; the remaining items stay planned.
Each later slice also updates the contract, migrations, and all three clients in
a coordinated release. There is no old-client compatibility promise. Month/year
behavior, legacy undated tasks, archive policy, edit boundaries, and catch-up
failures are explicitly defined in the linked design.

Verify using calendar unit tests, real SQLite migration/concurrency/restart/API
tests, and Playwright/Compose/FlaUI journeys. In particular prove fixed-boundary
completion races cannot revive closed work and completion retries cannot produce
duplicate successors. ADR 2 remains historical; ADR 7 still describes v0.1.
