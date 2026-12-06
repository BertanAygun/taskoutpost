# ADR 4: Indexed decisions and an automated development flow

Status: Accepted
Date: 2026-12-05

## Context

The project aims for fully agentic development. Agents need durable rationale,
repeatable verification, and clear evidence that a change works without relying
on a person to exercise every UI manually.

## Decision

Record significant decisions in sequential `docs\adr\adr_<number>.md` files and
maintain `docs\adr\index.md` with a short description and status for each record.
Require automated verification for behavior-changing work.

## Development choices

- Follow the understand, plan verification, prove the gap, implement, verify,
  and report loop in [development-flow.md](../development-flow.md).
- Record context, decision, development choices/alternatives, reasons, and
  consequences/verification in every ADR. Supersede accepted records rather
  than erasing their history.
- Use unit/integration tests for domain rules and APIs, Playwright for web
  journeys, Compose UI tests for Android, and native UI automation for Windows.
  Add each harness when its component is scaffolded.
- Alternatives: decisions kept only in chat, manual-only acceptance, or a full
  end-to-end suite for every small implementation detail.

## Reasons

Indexed ADRs let future agents discover both choices and rationale. Layered
tests provide fast feedback while real UI tests verify interactions that API
tests cannot. Controlled fixtures and non-interactive commands make the process
repeatable locally and in CI.

## Consequences and verification

Features must be designed with controllable time, isolated data, accessible UI,
and automation boundaries. Required checks that cannot run are blockers or
explicitly approved exceptions, not implicit passes.

Review changes for focused regression/acceptance coverage, passing affected
checks, useful sanitized failure artifacts, and consistent ADR/index links.
Documentation-only work uses appropriate content/link checks instead of
unrelated application tests.
