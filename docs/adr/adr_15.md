# ADR 15: Data backward compatibility for deployments

Status: Accepted
Date: 2026-12-06

Builds on [ADR 6](adr_6.md) (versioned migrations, persistent data mount) and
[ADR 14](adr_14.md) (configuration sources). Does not change
[ADR 10](adr_10.md): API contracts may still change in place while clients ship
with matching server versions.

## Context

Task Outpost now runs in real deployments, including the published container
image. Operators update by pulling a newer image or executable over an existing
data volume and configuration. Losing tasks, history, accounts, or sessions, or
requiring manual database surgery, is unacceptable from now on.

## Decision

Every new release must open and automatically migrate any database created by
any earlier release, directly and without manual steps, preserving all user
data. Existing configuration files and environment variables keep working.
Downgrades are not supported; operators restore a backup to roll back.

## Development choices

- **Append-only migrations.** Schema and data changes go in a new file under
  `server\migrations`. A migration that has reached `main` is never edited,
  renamed, reordered, or removed. `released_migrations_are_never_edited` pins
  the SHA-384 checksum of each migration; adding a migration adds its pin.
- **Direct upgrades.** Upgrades from every released schema to the current one
  run in a single startup. `upgrade_from_every_released_schema_preserves_data`
  migrates databases left at each earlier version, seeded with data that version
  could store, and checks that the data survives and remains usable. Each new
  migration extends that test with data its predecessors can hold.
- **No data loss.** Migrations transform rather than drop data. When old data
  lacks information a new feature needs, migrate it to an explicit, documented
  state (for example, undated occurrences or an unconfirmed timezone) and let
  the user complete it; never invent values. Retiring stored data requires a
  dedicated ADR.
- **Transactional migrations.** Keep each migration in its default transaction
  so a failed upgrade leaves the previous schema intact. Avoid `-- no-transaction`
  unless an ADR justifies it.
- **Platform-independent checksums.** Migrations are embedded with LF line
  endings, so Windows and Linux builds record identical checksums. At startup,
  checksums recorded by earlier builds from CRLF checkouts are rewritten to the
  LF checksum when the migration content is otherwise unchanged.
- **Configuration.** Do not remove or rename configuration fields or
  `TASKOUTPOST_*` variables. If a field must change, keep accepting the old name
  and document the replacement. New fields need defaults or a clear startup
  error that tells operators what to add.
- **Release notes.** Document migrations that change stored meaning, new
  required settings, and backup guidance in `docs\deployment.md`.
- Alternatives: requiring step-by-step upgrades through intermediate versions
  (error-prone for self-hosters), editable migrations before a formal 1.0 (breaks
  existing installs), or providing downgrade migrations (complex, rarely tested).

## Reasons

Self-hosted users update infrequently and may skip many versions. Automatic,
direct, data-preserving upgrades keep updates safe without operator knowledge of
the schema. Pinned checksums and multi-version upgrade tests turn the policy into
automated checks for agent-driven changes.

## Consequences and verification

Migrations accumulate and schema changes need more care, including data
transformations for every earlier shape. Unreleased migrations on a branch may
still be revised, but their pins and tests must be updated in the same change.

Rust tests pin released migration checksums, upgrade databases left at each
earlier schema version with seeded data, and accept checksums recorded from CRLF
checkouts. Reviewers reject edits to released migrations, data-dropping
migrations without an ADR, and configuration removals or renames.
