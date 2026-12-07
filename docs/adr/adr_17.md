# ADR 17: Hashtag tags and tabbed task views

Status: Accepted
Date: 2026-12-07
Extends [ADR 13](adr_13.md). Implements the flat labels planned by
[ADR 2](adr_2.md) and deferred by [ADR 7](adr_7.md) and [ADR 10](adr_10.md).

## Context

The owner asked for four things:

- Overdue and Today on the main screen.
- Upcoming and History as separate tabs.
- Tags entered as `#<tag>` in the task text, for example
  `Water plant every day #home`.
- Filtering each screen by tag, and a way to see all overdue, today, and
  upcoming tasks for one tag.

All three clients currently show every section on one Tasks screen. Labels were
deferred until now. The thinker worked in autopilot, so the decisions below
record its assumptions instead of answers from a question round.

## Decision

### Tag syntax

- A tag token is a whitespace-separated word made of `#`, a Unicode letter, and
  then more Unicode letters, digits, `_`, `-`, or combining marks, at most 50
  characters after lowercasing.
- Tags are case-insensitive and are stored and returned in lowercase, without
  the `#`.
- Tag tokens may appear anywhere outside a leading quoted title, before, after,
  or between schedule clauses. The parser removes them before it recognizes
  schedule clauses and builds the title. Where a tag is removed from inside the
  title, the surrounding whitespace collapses to one space.
- Repeating a tag is ignored. A task has at most 10 distinct tags; more is
  rejected with `too_many_tags`.
- A `#` followed by a letter with any other disallowed character, for example
  `#home,` or `#a.b`, is rejected with `invalid_tag`. The parser does not guess
  where the tag ends.
- `#` alone, `#42`, and words that do not start with `#` (for example `C#`)
  are title text. This keeps titles such as `Pay invoice #42` working.
- A `#` inside a quoted title is literal.
- Text that consists only of tags fails with the existing empty-title error.

### Data model

Migration `0004_tags.sql` is additive. It preserves every existing row
([ADR 15](adr_15.md)), and existing tasks have no tags.

- `tags`: `id`, `owner_id`, `name`, `created_at`, with `UNIQUE (owner_id, name)`
  and `UNIQUE (id, owner_id)`. Each user has their own tags; the same name for
  two users means two rows.
- `task_definition_tags`: `definition_id`, `owner_id`, `tag_id`. These are the
  tags that new occurrences receive.
- `task_occurrence_tags`: `occurrence_id`, `owner_id`, `tag_id`. This is the
  historical snapshot.
- Both join tables use composite `(id, owner_id)` foreign keys, so a row can
  never pair one user's task with another user's tag. Their primary key is the
  pair of task ID and tag ID.
- Every code path that inserts an occurrence copies the definition's tags in
  the same transaction:
  - creation;
  - each fixed-schedule transition;
  - each completion-relative successor.
- Tags are created on first use, inside the task-creation transaction.

### API

Breaking changes are allowed under `/api/v1`.

- `Preview`, `Definition`, and `Occurrence` gain `tags: string[]`, sorted.
- `NewDefinition` accepts optional `tags: string[]` (default `[]`). These are
  names without `#`, validated, lowercased, and deduplicated on the server. They
  are part of the idempotency request hash.
- `GET /api/v1/occurrences` accepts an optional `tag=<name>` for every view. The
  value is matched against the occurrence's tag snapshot, case-insensitively.
  - An unknown tag returns an empty list.
  - A syntactically invalid tag returns `400 invalid_tag`.
- `GET /api/v1/tags` returns the caller's tags as
  `{ "items": [{ "name": "home", "pending": 3 }] }`, sorted by name.
  - `pending` counts the caller's pending occurrences with that tag, whatever
    their date.
  - Only tags that are attached to at least one of the caller's occurrences are
    listed.

### Client navigation

Web, Android, and Windows all use the same tabs:

1. **Today**, the default tab. Overdue, Today, and the existing Undated section
   (shown only when it is not empty), with the task entry box and preview.
2. **Upcoming**. Pending tasks due after today.
3. **History**. Completed and Not done tasks.
4. **Tags**. Overdue, Today, and Upcoming sections for the selected tag.
   - Without a selected tag, the tab asks the user to choose one. With no tags,
     it explains how to add one.
   - Due tasks in this tab can be completed.
5. **Profile** (and **Users** for admins), unchanged.

Tag filtering:

- One tag filter is shared by the Today, Upcoming, History, and Tags tabs. It
  offers "All tags" (not on Tags) and each tag with its pending count.
- The selection persists while the user switches tabs and clears on sign-out.
- Each task row shows its tags as `#name`. On the web, each tag is a button
  that selects the tag and opens the Tags tab.
- The preview shows a Tags row: the parsed tags, or "None".
- The entry hint mentions `#tag`.

## Development choices

- **Separate tag table with snapshots:** the tag table with join tables follows
  the planned label model: per-owner identity, and history that keeps the tags
  each occurrence had. Alternatives considered:
  - A JSON array column was rejected: it cannot enforce ownership or
    uniqueness, and it is awkward to filter.
  - Definition-only tags were rejected: they would rewrite history once tag
    edits exist.
- **Lowercase names:** this avoids `#Home` and `#home` diverging. Keeping a
  display spelling was rejected as unnecessary for a family app.
- **Tag view on clients:** the Tags tab issues the three existing view
  requests with `tag`; no combined server view is added. The Today tab already
  issues several requests the same way.
- **Tag filter:** the filter is client state, not part of the URL.
- **Deferred:**
  - renaming, merging, deleting, or coloring tags;
  - adding or removing tags on existing tasks;
  - nested tags;
  - multi-tag filters;
  - tags in MCP ([ADR 11](adr_11.md)).

## Reasons

Hashtags fit the single natural-language entry box without a separate form.
Strict rules (a leading letter, explicit `invalid_tag`) keep parsing
deterministic, as the project principles require. Per-occurrence snapshots keep
the history invariant from the copilot instructions. Tabs keep the main screen
focused on what is due now. The Tags tab answers "show me everything for #home"
without new server endpoints.

## Consequences and verification

Clients and server release together, as for ADR 13. The migration only adds
tables, so any earlier database upgrades in place.

Verification:

- **Rust parser unit tests:**
  - tags at the end, start, middle, and between clauses;
  - case folding and duplicates;
  - the 10-tag limit;
  - `#42` and `C#` stay title text;
  - `invalid_tag` cases;
  - a `#` inside a quoted title;
  - tag-only text.
- **Rust API tests:**
  - preview and creation return tags;
  - fixed transitions and completion-relative successors inherit tags;
  - history keeps snapshots;
  - the `tag` filter works on every view, including unknown and invalid tags;
  - `GET /api/v1/tags` lists tags with pending counts;
  - another user's same-named tag is neither listed nor matched;
  - idempotent replay with tags;
  - an upgrade from the previous schema preserves data.
- **Playwright:** the tabbed navigation, creating a tagged task, filtering
  Today, Upcoming, and History, and opening the Tags tab from a tag button.
- **Compose and FlaUI journeys:** the tabs, creating a tagged task, the tag
  filter, and the Tags tab.
