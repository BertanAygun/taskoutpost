# Development flow

Task Outpost aims for a fully agentic development flow: an agent should be able
to understand a task, implement it, run repeatable checks, and demonstrate the
result without a person manually exercising the application. Human review can
still guide product decisions; it must not be the only way to verify correctness.

This document defines the workflow. Rust/API tests, Playwright browser tests,
Compose tests, xUnit/FlaUI Windows tests, and CI accompany the initial clients.
Exact commands are in the [environment guide](development-environment.md).

## Architecture decision records

Record significant product, architecture, and development choices in
`docs\adr\adr_<number>.md`. Use consecutive positive integers starting at 1.
Before allocating a number, inspect the existing files and index; do not reuse
or renumber an existing record.

The [ADR index](adr/index.md) must link to every ADR and give its status and a
short description. Update the record and index in the same change. Read relevant
ADRs before implementing a feature. Record decisions before or alongside the
code that depends on them, including important technology and testing choices.
Routine implementation details that do not change a documented contract or
approach do not need a separate ADR.

Every ADR must include:

- The decision and its status: Proposed, Accepted, Superseded, or Rejected.
- The context and requirements that drove it.
- Development choices: the chosen implementation approach and alternatives.
- Reasons for the choice, including trade-offs and limitations.
- Consequences, affected components, and a way to verify the decision.

Use this structure:

```markdown
# ADR <number>: <short title>

Status: Proposed
Date: YYYY-MM-DD

## Context
<Problem, requirements, and constraints.>

## Decision
<What is being decided, clearly and explicitly.>

## Development choices
<Chosen approach and realistic alternatives considered.>

## Reasons
<Why this approach, and its trade-offs.>

## Consequences and verification
<Affected components, risks, and how the behavior will be tested.>
```

Accepted means the design is agreed, not that it has been implemented. Keep
accepted records as history. If a decision changes materially, add a new ADR,
mark the old one Superseded, and link both records and index entries to the
replacement. Do not silently rewrite the old rationale.

## Agent roles

Each implementation request goes through three repository custom agents in
`.github\agents\` ([ADR 12](adr/adr_12.md)):

```text
User question or GitHub issue
  -> thinker:   clarify, read ADRs, write/update ADR if needed, complete guidelines
  -> developer: implement, write and run tests, commit
  -> reviewer:  review against ADRs and code patterns
       CHANGES_REQUESTED -> developer fixes or rebuts, commits, re-requests review
       APPROVED          -> developer reports to thinker -> summary to the user
```

| Agent | Responsibilities | Does not |
| --- | --- | --- |
| `thinker` | Reads the issue, README, plan, ADRs, and relevant code. Asks clarifying questions in interactive sessions; in autopilot, records explicit assumptions instead. Decides whether an ADR is needed and writes it with the index. Makes sure acceptance criteria, contracts, and required tests are documented. Invokes `developer` with a self-contained handoff. | Write production code or tests. |
| `developer` | Implements exactly what the ADRs and guidelines specify. Writes and runs the required tests. Commits on the requested branch, or on an `agent/<topic>` branch instead of `main`. Invokes `reviewer`, then fixes or rebuts each finding with evidence. | Invent behavior, contract, data, or security decisions; it returns those questions to `thinker`. Claim unrun checks. |
| `reviewer` | Reviews the commit range, branch, or PR against ADRs, the Copilot instructions, and [code patterns](code-patterns.md). Returns `Verdict: APPROVED` or `Verdict: CHANGES_REQUESTED` with findings that cite pattern IDs or ADR sections. | Edit files or change Git state. |

The review loop repeats until the reviewer approves and the developer agrees.
It escalates to `thinker` or the user, instead of looping, when one
disagreement lasts two rounds, when a finding needs a design change, or after
five rounds. If an environment does not let one agent invoke another, the agent
returns its handoff, and the calling session starts the next agent. Routine
fixes that follow existing ADRs still go through the developer and reviewer;
the thinker simply skips writing an ADR.

[Code patterns](code-patterns.md) is the shared rulebook for the developer and
reviewer. When the thinker or reviewer finds a reusable convention that is not
yet written down, add it there with a new ID.

## Change loop

1. **Understand:** read the request, relevant code, ADRs, and existing tests.
   Define observable acceptance criteria and check for constraints such as
   ownership, recurrence history, and supported platforms.
2. **Plan verification:** choose the smallest test layer that demonstrates each
   changed behavior. Identify fixtures, fake time, and any device or service
   requirements before implementing. Record significant new choices in an ADR.
3. **Prove the gap:** for a bug, add a focused regression test that fails for the
   reported reason before the fix. For a feature, add tests for the acceptance
   criteria alongside the implementation; use a failing test first where practical.
4. **Implement:** make a small, coherent change. Keep domain rules on the server
   and platform-specific UX in the relevant client. Keep dependent contracts,
   generated clients, and documentation consistent.
5. **Verify:** run the targeted tests and applicable existing formatting, lint,
   and type checks. Run affected UI flows when user interactions change. Fix
   failures introduced by the change; broaden checks only when dependencies or
   unresolved failures warrant it.
6. **Report:** summarize the behavior delivered, exact checks run and outcomes,
   and any unavailable checks or blockers. Do not label unrun checks as passing
   or claim completion while required verification remains blocked.

Use the same documented commands locally and in CI. When scaffolding each
component, document its exact test commands, working directory, prerequisites,
and artifact locations. Do not invent commands for unimplemented tooling.
Do not run a separate build unless requested; compilation inherently required
by an explicitly run test is part of that test, not an extra build step.

## Required automated coverage

Every behavior-changing change must be demonstrably testable. Add or update
focused automated tests for the changed behavior; a documented existing test
may suffice for a refactor that deliberately leaves behavior unchanged. Do not
add meaningless tests simply to touch a test file.

| Area | Expected verification |
| --- | --- |
| Rust domain rules | Unit tests for parsing, recurrence, date boundaries, and state transitions with an injected clock. |
| Database and API | Integration tests against isolated SQLite databases with real migrations; verify transactions, authorization, retries, and history preservation. |
| Web UI | Component tests for local UI behavior; Playwright for affected user journeys against the application and test backend. |
| Android | Local JVM unit tests for non-UI logic; instrumented Jetpack Compose UI tests on an emulator or device for user journeys. Use Espresso for View-based screens and UI Automator for system UI when needed. |
| Windows | xUnit tests for non-UI behavior and FlaUI/UIA3 tests against the published WinUI app through Windows UI Automation (ADR 9). Playwright does not test native WinUI controls. |
| Deployment and migrations | Automated smoke/integration checks for startup, persistent data, upgrades, and backup/restore when those paths change. Every migration extends the upgrade test from all released schemas and pins its checksum (ADR 15). |

Use the lowest suitable layer, not every layer for every change. UI-only behavior
needs UI coverage; API tests alone cannot prove that a button or navigation flow
works. Cross-client acceptance criteria must be checked on each affected client,
not inferred from a passing web test.

Documentation-only changes need link/content checks as appropriate, not
application tests. Changes to CI or development tools should validate the
specific configuration or command they introduce.

### Agent-friendly test design

- Tests must run non-interactively, return a failure exit code on failure, and
  have bounded timeouts. Avoid elevation, interactive logins, and hidden local
  configuration.
- Use isolated temporary databases and unique test users. Reset state between
  tests; parallel runs must not share mutable fixtures or production data.
- Control clocks, timezones, seeds, and network responses. Use observable state
  and framework synchronization instead of arbitrary sleeps.
- Provide a local test OIDC provider or protocol fixtures. Do not require real
  accounts, cloud credentials, or weakened production authentication. Test-only
  authentication helpers must never be enabled in production.
- Make UI controls accessible and discoverable through semantic roles and names.
  Add stable test IDs/tags where needed, rather than relying on coordinates or
  brittle visual selectors.
- For notifications and system-browser sign-in, combine unit/integration tests
  of the app boundary with instrumented platform tests. A mocked notification
  service alone does not demonstrate that the OS displays a notification.
- Preserve useful failure artifacts: Playwright traces/screenshots, Android
  instrumentation reports/logcat, Windows UI logs, and sanitized server logs.
  Artifacts must not contain credentials or real user task data.
- Provision the required browser, emulator, or Windows runner in CI when a
  platform is introduced. If a required runtime is unavailable locally, report
  the missing verification and use the provisioned runner; do not quietly skip it.

## Definition of done

A behavior change is complete when its acceptance criteria are met, focused
automated coverage exists, required checks pass, and relevant ADRs, API
contracts, documentation, and the ADR index are consistent. A manual-only test
plan is not sufficient. If a platform prevents automation, record the gap and
obtain an explicit exception rather than presenting it as verified.

Do not scaffold every future test framework now. Add the test harness with the
component it exercises, before relying on that component for agentic changes.
