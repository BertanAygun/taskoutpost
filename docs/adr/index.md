# Architecture decision records

Accepted records describe agreed designs, not implementation status. See the
[development flow](../development-flow.md) for numbering and record requirements.

| ADR | Status | Short description |
| --- | --- | --- |
| [ADR 1](adr_1.md) | Accepted | Use a Rust/SQLite single-container server and separate web, Kotlin Android, and WinUI Windows clients, developed in VS Code. |
| [ADR 2](adr_2.md) | Superseded by [ADR 7](adr_7.md) for v0.1 | Original future scheduling design; [ADR 10](adr_10.md) proposes replacing its fixed-only/backlog semantics. |
| [ADR 3](adr_3.md) | Superseded by [ADR 5](adr_5.md) | Original family identity and bootstrap design. |
| [ADR 4](adr_4.md) | Accepted | Record decisions as indexed ADRs and require repeatable automated verification for agent-driven changes. |
| [ADR 5](adr_5.md) | Accepted | Pocket ID-compatible OIDC, secure sessions, first-admin bootstrap, and pending-user approval. |
| [ADR 6](adr_6.md) | Accepted | JSON config and separate config/data mounts; bundle web assets and ship Docker/server artifacts through CI. |
| [ADR 7](adr_7.md) | Accepted | Initial tasks have only title, owner, creation time, and completion time; no due dates. |
| [ADR 8](adr_8.md) | Accepted | System-browser approval, PKCE-bound native handoff, protected credentials, and revocable bearer sessions. |
| [ADR 9](adr_9.md) | Accepted | Separate Compose/WinUI clients, automated native tests, APK and self-contained Windows CI artifacts. |
| [ADR 10](adr_10.md) | Accepted; first slice in [ADR 13](adr_13.md) | Date-based activation, fixed `every` with Not done history, completion-relative `every!`, and a breaking in-place definition/occurrence API replacement. |
| [ADR 11](adr_11.md) | Proposed | Same-process HTTP MCP endpoint with separate per-user, one-time-displayed, scoped integration keys managed in Profile. |
| [ADR 12](adr_12.md) | Accepted | Thinker → developer → reviewer custom agents with ADR-first handoffs, a shared code-patterns rulebook, and a bounded review loop. |
| [ADR 13](adr_13.md) | Accepted | First recurrence slice: timezone, migration, parser/preview, both modes, Today/Overdue/Upcoming/History/Undated, fixed catch-up, all clients; edits/archive/cursors/worker/MCP deferred. |
| [ADR 14](adr_14.md) | Accepted | Listed `TASKOUTPOST_*` environment variables (with `_FILE` secrets) override `config.json`; the default config file is optional. |
| [ADR 15](adr_15.md) | Accepted | Every release migrates any earlier database directly without data loss; append-only pinned migrations, multi-version upgrade tests, stable config names. |
| [ADR 16](adr_16.md) | Accepted | Startup/rejection/request diagnostics and a bounded in-memory log buffer read through `GET /log` with the bootstrap secret as a Bearer token. |
| [ADR 17](adr_17.md) | Accepted | `#tag` entry with per-owner lowercase tags snapshotted on occurrences, a `tag` filter and tag list API, and Today/Upcoming/History/Tags tabs in every client. |
