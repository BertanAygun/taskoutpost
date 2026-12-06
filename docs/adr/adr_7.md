# ADR 7: Minimal first-version task scope

Status: Accepted
Date: 2026-12-05
Supersedes: [ADR 2](adr_2.md) for the initial release scope

## Context

The first release should prove sign-in and basic task management without
introducing schedules, due dates, or recurrence.

## Decision

Implement private tasks with a title, server-generated UTC creation timestamp,
and nullable UTC completion timestamp. Support adding and completing a task,
and keep completed tasks visible. Do not introduce any due-date concept in v0.1.

## Development choices

- Persist owner-scoped task records in SQLite.
- Completion is idempotent and preserves the first completion timestamp.
- Validate nonempty, length-bounded titles and show accessible pending/completed
  lists in the web UI.
- Defer labels, recurrence, natural-language scheduling, reopening, deletion,
  Today/Overdue, and separate recurring task definitions/occurrences.
- Keep ADR 2 as future-design history. A later scheduling milestone must decide
  its migration from these simple records without erasing timestamps.

## Reasons

A narrow vertical slice provides a usable sign-in and persistence foundation
before adding calendar complexity. Creation/completion timestamps preserve the
history required for this first version.

## Consequences and verification

Unit/integration tests cover title validation, owner isolation, timestamps,
completion retries, and persistence. Playwright verifies sign-in, task creation,
completion, retained history, and user management through the real application.
