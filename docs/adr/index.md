# Architecture decision records

Accepted records describe agreed designs, not implementation status. See the
[development flow](../development-flow.md) for numbering and record requirements.

| ADR | Status | Short description |
| --- | --- | --- |
| [ADR 1](adr_1.md) | Accepted | Use a Rust/SQLite single-container server and separate web, Kotlin Android, and WinUI Windows clients, developed in VS Code. |
| [ADR 2](adr_2.md) | Superseded by [ADR 7](adr_7.md) for v0.1 | Future scheduling design: separate task definitions from occurrences and preserve history. |
| [ADR 3](adr_3.md) | Superseded by [ADR 5](adr_5.md) | Original family identity and bootstrap design. |
| [ADR 4](adr_4.md) | Accepted | Record decisions as indexed ADRs and require repeatable automated verification for agent-driven changes. |
| [ADR 5](adr_5.md) | Accepted | Pocket ID-compatible OIDC, secure sessions, first-admin bootstrap, and pending-user approval. |
| [ADR 6](adr_6.md) | Accepted | JSON config and separate config/data mounts; bundle web assets and ship Docker/server artifacts through CI. |
| [ADR 7](adr_7.md) | Accepted | Initial tasks have only title, owner, creation time, and completion time; no due dates. |
| [ADR 8](adr_8.md) | Accepted | System-browser approval, PKCE-bound native handoff, protected credentials, and revocable bearer sessions. |
| [ADR 9](adr_9.md) | Accepted | Separate Compose/WinUI clients, automated native tests, APK and self-contained Windows CI artifacts. |
