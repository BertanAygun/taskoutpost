# ADR 12: Thinker, developer, and reviewer agent workflow

Status: Accepted
Date: 2026-12-06

## Context

Task Outpost is developed mainly by AI agents (ADR 4). One agent that designs,
implements, and approves its own work tends to guess at unresolved decisions,
skip documenting them, and overlook its own mistakes. The owner wants each change
to pass through three stages, run by separate repository custom agents:

1. Clarify the decision and record it.
2. Implement and test it.
3. Review the result against the recorded decision and project patterns.

Requests arrive as chat questions or as GitHub issues.

## Decision

Add three repository custom agents in `.github\agents\`:

- **`thinker`** is the entry point. It reads the issue, the relevant ADRs, and
  the code. It asks clarifying questions in interactive sessions, or records
  explicit assumptions in autopilot. It decides whether an ADR is needed and
  writes or updates it with the index. It makes sure the ADRs and guidelines
  contain everything the developer needs, then invokes `developer`.
- **`developer`** implements only what the ADRs and guidelines specify. It
  writes and runs the required automated tests and commits the work. It then
  invokes `reviewer` and fixes or rebuts each finding, repeating until the
  reviewer approves.
- **`reviewer`** is read-only. It reviews the commit range, branch, or PR
  against the ADRs, the Copilot instructions, and `docs\code-patterns.md`. It
  returns `APPROVED` or `CHANGES_REQUESTED` with cited, actionable findings.

`docs\code-patterns.md` is the shared rulebook for the developer and reviewer.
Its rules have stable IDs that findings cite.

## Development choices

- **Agent files:** standard `.agent.md` files with a frontmatter `name` and
  `description`. The reviewer's `tools` are limited to read, search, and shell,
  so it cannot edit files. The thinker and developer keep the default tools,
  because they edit documents and code and invoke other agents.
- **Handoffs:** handoffs are self-contained prompts. If an environment does not
  allow one agent to invoke another, the agent returns its handoff or review
  request, and the calling session starts the next agent. The workflow does not
  depend on nesting.
- **Loop termination:** the review loop ends when the reviewer approves. It
  escalates to `thinker` or the user if one disagreement lasts two rounds, if a
  finding needs a design change, or after five rounds.
- **Commits:** the developer commits locally on the requested branch, or on an
  `agent/<topic>` branch instead of `main` unless asked. It adds commits rather
  than amending, so reviewers can see each round. It pushes or opens a PR only
  on request.
- **Alternatives considered:**
  - A single general-purpose agent: rejected because it does not separate
    design from verification.
  - Relying on the built-in code-review agent: rejected because it does not know
    the project ADRs or the pattern IDs.
  - VS Code `handoffs` frontmatter: rejected because the Copilot CLI ignores
    unknown frontmatter fields, and the workflow must work in both tools.

## Reasons

- Recording decisions before coding keeps the developer from inventing
  behavior and makes later changes traceable.
- A separate read-only reviewer with a shared checklist catches ADR drift,
  ownership and security gaps, and missing tests before merge.
- Asking questions in interactive mode and recording assumptions in autopilot
  keeps the workflow usable both with and without the owner present.

Trade-offs: three stages add latency and model cost for small changes. The
thinker may decide that no ADR is needed and hand off directly, so trivial
changes stay cheap.

## Consequences and verification

The development flow, Copilot instructions, and README describe the workflow.
New reusable conventions go into `docs\code-patterns.md` with new IDs. This is a
process decision with no runtime behavior. Verify it by checking that:

- The agents are listed by `/agent` in the Copilot CLI and appear in the VS Code
  agent picker.
- The documentation links resolve.
- Reviewer outputs on real changes use the verdict and finding format.
