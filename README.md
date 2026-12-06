# Task Outpost

A lightweight, self-hosted task manager for individuals and families who do not
need all of Todoist.

**Status: v0.1 implementation.** A Rust server, responsive web UI, Kotlin/Compose
Android app, and C#/WinUI Windows app provide OpenID Connect sign-in, user
management, and simple private tasks.

## Available in the first version

- Pocket ID-compatible OIDC sign-in with PKCE and server-side sessions.
- A controlled first-admin bootstrap and admin approval for later users.
- Display-name profiles, provider-managed email, roles, and account disablement.
- Add a task, mark it complete, and retain UTC creation/completion timestamps.
- Private per-user task lists, with completed tasks kept visible.
- JSON configuration and separate config/database Docker mounts.
- Native browser approval with protected, separately revocable app credentials.
- Rust, Playwright, Compose, and Windows UI Automation tests and CI builds.
- Linux Docker/server archives, a debug Android APK, and a self-contained WinUI ZIP.

There are **no due dates, labels, schedules, or recurrence yet**. They are future
work. Server executable archives and the WinUI app ZIP are distinct artifacts.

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
- Today and Overdue views once due dates are introduced.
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

## Future scheduled-task behavior (not implemented)

A **task definition** describes the work and its schedule. A **task occurrence**
represents one specific due date and stores its own status and completion time.
Completing an occurrence does not move its due date or overwrite earlier work.

For example, `Clean downstairs every 3 days`, confirmed with a start date of
December 5, produces occurrences due December 5, 8, 11, and so on. Completing the
December 5 occurrence on December 6 still leaves the next one due December 8.
Missed dates remain separate overdue occurrences; they are not silently skipped.

The deferred scheduling design includes:

- Due dates are date-only; due times and completion-relative recurrence are
  deferred. Store actual completion instants in UTC.
- Each user has an IANA timezone. "Today" is their current local calendar date.
  Date-only due dates are not converted between timezones.
- Today shows incomplete occurrences due today. Overdue shows incomplete
  occurrences due before today. Undated tasks belong in a simple All Tasks list.
- Initial recurrence supports `every day`, `every N days`, and
  `every week` / `every N weeks`, anchored to a confirmed start date.
- Natural-language entry also supports `today`, `tomorrow`, ISO dates, and
  `#label` tokens. English only initially; ambiguous or unsupported schedules
  require correction rather than a guessed rule.
- Editing a recurring definition affects future dates only, with an explicit
  effective date. It does not rewrite completed or already-due occurrences.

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
`docker compose up --build -d`.

Keep changes small, document externally visible behavior, and add focused tests
for scheduling, history, and user isolation. Follow the
[development flow](docs/development-flow.md) for agent-driven implementation and
automated verification, and record significant choices in the
[ADR index](docs/adr/index.md). Repository-wide assistant guidance lives in
[Copilot instructions](.github/copilot-instructions.md).

Licensed under the [MIT license](LICENSE).

## Technology references

- [Axum documentation](https://docs.rs/axum/latest/axum/)
- [Appropriate uses for SQLite](https://www.sqlite.org/whentouse.html)
- [Jetpack Compose](https://developer.android.com/compose)
- [WinUI 3](https://learn.microsoft.com/en-us/windows/apps/winui/winui3/)
