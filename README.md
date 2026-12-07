# Task Outpost

A lightweight, self-hosted task manager for individuals and families who do not
need all of Todoist.

**Status: v0.1 plus the first scheduling slice.** A Rust server, responsive web
UI, Kotlin/Compose Android app, and C#/WinUI Windows app provide OpenID Connect
sign-in, user management, and private tasks with due dates and recurrence.

## Available in the first version

- Pocket ID-compatible OIDC sign-in with PKCE and server-side sessions.
- A controlled first-admin bootstrap and admin approval for later users.
- Display-name profiles, provider-managed email, roles, and account disablement.
- Add a task, mark it complete, and retain UTC creation/completion timestamps.
- Due dates, a confirmed per-user IANA timezone, and Overdue, Today, Upcoming,
  and History views ([ADR 13](docs/adr/adr_13.md)). Overdue and Today share the
  main tab; Upcoming, History, and Tags are separate tabs.
- Hashtag tags such as `Water plant every day #home`, a shared tag filter on
  every task tab, and a Tags tab with one tag's overdue, today, and upcoming
  tasks ([ADR 17](docs/adr/adr_17.md)).
- Preview-then-confirm entry such as `Clean downstairs every 3 days`,
  `Water plants every! 2 weeks`, or `Pay rent every month starting 2027-04-01`.
- Fixed `every` schedules that close a missed occurrence as **Not done**, and
  completion-relative `every!` schedules that wait for completion.
- Private per-user task history; each due date is its own occurrence.
- JSON configuration and separate config/database Docker mounts.
- Startup and rejection diagnostics, plus operator log access at `/log` using
  the bootstrap secret ([ADR 16](docs/adr/adr_16.md)).
- Native browser approval with protected, separately revocable app credentials.
- Rust, Playwright, Compose, and Windows UI Automation tests and CI builds.
- Linux Docker/server archives, a debug Android APK, and a self-contained WinUI ZIP.

Tag rename/delete, editing tags on existing tasks, schedule edits/archival, API
keys, and MCP are **not implemented yet**.
Server executable archives and the WinUI app ZIP are distinct artifacts.

## Longer-term goals

- A responsive web app, a native Android app, and a native Windows app. Each
  native app has its own UX flows while sharing one server API.
- Multiple users signing in through OpenID Connect (OIDC), without local
  passwords. The first successfully registered user becomes the family admin.
- Quick task entry such as `Clean downstairs every 3 days`, with a preview of
  the interpreted title, labels, and schedule before saving.
- Labels for grouping and filtering tasks, without complex project hierarchies.
- A separate occurrence for every scheduled due date, preserving completion
  timestamps and historical task details.
- Notifications, labels, and schedule editing in the native and web apps.
- One Docker container for the web frontend, API, and embedded SQLite database.
  Persistent data lives in a mounted volume, not in the disposable container.

The deployment serves one family. Users have private tasks;
being the family admin manages membership, not permission to read everyone's
tasks. Shared tasks, assignments, and multiple families per installation are
future features.

## Technology choices

| Area | Choice | Reason |
| --- | --- | --- |
| Server | Rust, Axum, Tokio | Learn Rust while building a small, strongly typed HTTP service. |
| Database | SQLite through SQLx and versioned SQL migrations | Embedded storage, transactions, and no separate database service. |
| Web | React, TypeScript, Vite | Familiar web tooling, accessible responsive UI, and reusable API types. |
| API | Versioned JSON REST API with an OpenAPI contract | Keep web, Android, and Windows clients independent. |
| Sign-in | OIDC Authorization Code flow | Use an existing identity provider rather than storing passwords. |
| Android | Kotlin and Jetpack Compose | Native Android UI and straightforward platform integration. |
| Windows | C# and WinUI 3 | Native Windows UI and integration against the same API. |

**Yes, Rust is an option for web apps.** Axum handles routing, HTTP requests,
middleware, and async server code. Rust can also run in the browser through
WebAssembly, but a Rust-only frontend is not required to learn Rust or to ship
this app. For this project, keep the business rules and storage in Rust and use
TypeScript for the browser. Do not introduce WebAssembly or mobile Rust bindings
until there is a concrete benefit.

The default production shape is:

```text
Browser / Android (Kotlin) / Windows (WinUI 3)
                    |
                  HTTPS
                    |
         Task Outpost container
         - Rust API and static web assets
         - embedded SQLite
              |              |
       read-only config   database volume
```

The web assets are compiled during a multi-stage image build and served by the
Rust process; Node.js is not needed in the runtime image. SQLite is a library,
not a second database process. An external OIDC provider and HTTPS termination
are deployment prerequisites, not additional services bundled into this image.
A reverse proxy or hosting platform can provide HTTPS.

This design targets a single app replica and modest family workloads, not a
distributed service. Use local persistent storage suitable for SQLite; do not
share a live database file across replicas or network filesystems. Backups must
use a SQLite-consistent backup method, including correct handling of WAL data.

## Native clients

The Android and Windows apps are separate native codebases, so each platform can
have its own UX flows and full platform integration, such as notifications,
background work, widgets, and system sign-in. They share the server API contract,
not UI code. Scheduling and natural-language parsing stay on the server so both
apps behave consistently.

Cross-platform UI frameworks such as Flutter, Tauri, and React Native were
considered and set aside because platform-specific UX is a goal.

The initial online-first clients support sign-in, tasks, completion history,
profile edits, and admin user management. Enter the Task Outpost server address,
sign in and explicitly approve in your system browser, then return to the app.
Pocket ID credentials remain on the server; no additional provider registration
is needed. See [native setup and build commands](docs/native-apps.md).

CI uploads `taskoutpost-android-debug.apk` and `taskoutpost-winui-windows-x64.zip`.
The APK is debug-signed; the WinUI ZIP is unpackaged and unsigned. Extract the
whole Windows archive and run `TaskOutpost.App.exe`. Production signing,
notifications, widgets, and offline synchronization remain follow-up work.

## Scheduling and MCP design

A **task definition** describes the work and its schedule. A **task occurrence**
represents one specific due date and stores its own status and completion time.
Completing an occurrence does not move its due date or overwrite earlier work.

For example, `Clean downstairs every 3 days`, confirmed with a start date of
December 5, produces occurrences due December 5, 8, 11, and so on. Completing the
December 5 occurrence on December 6 still leaves the next one due December 8.
If December 5 is still pending when December 8 activates, it closes as **Not
done**, preserving missed-work history without accumulating pending instances.

The [data/API design](docs/data-api-design.md) specifies (the first slice, ADR 13,
is implemented; schedule edits, archival, API keys, and MCP remain planned):

- Due dates are activation dates, stored as calendar dates. Future tasks appear
  in Upcoming; pending tasks move from Today to Overdue the following day.
  Actual completion instants remain UTC.
- Each user has an IANA timezone. "Today" is their current local calendar date.
  Date-only due dates are not converted between timezones.
- `every N days/weeks/months/years` follows a fixed start-date anchor and closes
  superseded unfinished occurrences as Not done.
- `every! N days/weeks/months/years` keeps one pending occurrence until completion,
  then creates its successor relative to the actual completion date.
- Separate definitions, schedule revisions, and occurrences, with a breaking
  replacement API contract and a data-preserving migration from existing
  undated tasks. Server and matching clients update together.
- Deterministic English preview and explicit confirmation, including `#tag`
  tags ([ADR 17](docs/adr/adr_17.md)).
- An HTTP `/mcp` endpoint in the Rust server, using per-user bearer API keys
  provisioned/displayed once and rotatable/revocable from the web Profile page.
  Initially this supports clients with configurable bearer headers, not
  OAuth-only MCP clients.

[ADR 10](docs/adr/adr_10.md) and [ADR 11](docs/adr/adr_11.md) record these designs.
[ADR 13](docs/adr/adr_13.md) defines the implemented slice. No API-key or MCP
runtime feature exists yet.

See [the development plan](docs/development-plan.md) for milestones, data
invariants, authentication details, and acceptance criteria.

## Development and contributions

Use Rust pinned by `rust-toolchain.toml`, Node.js 24 LTS, and VS Code. Docker is
needed for container work. See the [development environment guide](docs/development-environment.md)
for exact development/test commands and the [deployment guide](docs/deployment.md)
for Pocket ID setup, JSON settings, two-volume Docker deployment, and executables.

From the repository root, copy `config\config.local.example.json` to
`config\config.json` and fill in the OIDC settings and bootstrap secret. Register
`http://127.0.0.1:5173/auth/callback` in Pocket ID. Then run the server and Vite in
separate terminals:

```powershell
npm ci
cargo run --manifest-path .\server\Cargo.toml -- --config .\config\config.json
```

```powershell
npm run dev
```

Open `http://127.0.0.1:5173`. The server must be able to reach the configured
OIDC provider. For Docker instead, use the production config example and
`docker compose up --build -d`, or run the published image with
[`deploy/compose.example.yaml`](deploy/compose.example.yaml). Every config
setting can also come from a `TASKOUTPOST_*` environment variable; see
[deployment](docs/deployment.md#configuration-fields).

Keep changes small, document externally visible behavior, and add focused tests
for scheduling, history, and user isolation. Follow the
[development flow](docs/development-flow.md) for agent-driven implementation and
automated verification, and record significant choices in the
[ADR index](docs/adr/index.md). Repository-wide assistant guidance lives in
[Copilot instructions](.github/copilot-instructions.md).

Changes go through three custom agents in `.github\agents\`:

- `thinker` clarifies the request and writes any needed ADR.
- `developer` implements and tests the change.
- `reviewer` checks it against the ADRs and the [code patterns](docs/code-patterns.md).

Start with `thinker`, for example `/agent thinker` in the Copilot CLI or the
agent picker in VS Code, and give it a request or a GitHub issue.

Licensed under the [MIT license](LICENSE).

## Technology references

- [Axum documentation](https://docs.rs/axum/latest/axum/)
- [Appropriate uses for SQLite](https://www.sqlite.org/whentouse.html)
- [Jetpack Compose](https://developer.android.com/compose)
- [WinUI 3](https://learn.microsoft.com/en-us/windows/apps/winui/winui3/)
