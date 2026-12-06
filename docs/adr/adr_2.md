# ADR 2: Task occurrences, recurrence, and natural-language entry

Status: Superseded
Date: 2026-12-05
Superseded for the initial release by: [ADR 7](adr_7.md).
The scheduling design below remains future-design history, not v0.1 scope.
[ADR 10](adr_10.md) now proposes replacing its fixed-only recurrence and
accumulated pending backlog; the original rationale below is retained.

## Context

Every due date must be independently completable and remain visible in history.
Users should be able to enter tasks such as `Clean downstairs every 3 days`
without losing the original schedule when work is completed late.

## Decision

Separate task definitions from occurrences. Preserve each occurrence's original
due date, historical title/labels, and actual UTC completion time. Start with
date-only due dates, fixed-anchor recurrence, and deterministic English parsing
with a structured confirmation preview.

## Development choices

- Support daily and weekly intervals, relative dates, ISO dates, and flat labels.
  Use the user's IANA timezone to determine today; do not timezone-convert
  date-only due dates.
- Generate all missed dates transactionally and idempotently in bounded batches
  with persistent progress and database uniqueness constraints.
- Apply schedule edits through future-effective revisions; preserve completed
  and already-due occurrences. Keep Today, Overdue, All Tasks, and history
  distinct as specified in the development plan.
- Alternatives: moving the same task's due date, completion-relative recurrence,
  due times, a broad natural-language grammar, or an external LLM dependency.

## Reasons

Separate occurrences preserve history and make missed work explicit. Fixed
anchors avoid completion timing silently moving the schedule. A limited,
confirmed grammar is predictable, locally testable, and does not need a cloud
service. Flat labels provide grouping without project hierarchy complexity.

## Consequences and verification

Large catch-up ranges require bounded processing and explicit progress. Calendar
arithmetic, schedule revisions, snapshot preservation, and ambiguous input require
focused tests. Advanced recurrence and due times are deferred.

Use unit tests with controlled dates/timezones, SQLite concurrency and restart
integration tests, and client UI tests for preview, completion, and history.
