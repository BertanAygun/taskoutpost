# ADR 1: Application architecture and separate native clients

Status: Accepted
Date: 2026-12-05

## Context

Task Outpost is a lightweight, self-hosted Todoist alternative. The project
should provide an opportunity to learn Rust, support a single-container web
deployment, and allow distinct Android and Windows UX flows.

## Decision

Use a Rust server with Axum/Tokio and SQLite through SQLx. Serve a compiled
React/TypeScript frontend and a versioned JSON API from one container. Build
separate Kotlin/Jetpack Compose and C#/WinUI 3 clients. Use VS Code as the common
editor, with platform SDKs and command-line tools installed separately.

## Development choices

- Axum/Tokio provides typed HTTP handlers and asynchronous I/O without a large
  framework. Actix Web is an alternative; using two web frameworks adds no value.
- SQLx provides explicit parameterized SQL and migrations. An ORM such as Diesel
  is an alternative, but is unnecessary for the initial small schema.
- React/TypeScript/Vite provides established browser and Playwright tooling.
  Rust-only frontend frameworks would increase the initial learning surface.
- Keep a modular monolith, embedded SQLite on a persistent volume, and an
  in-process recurrence worker. Use versioned SQL migrations and OpenAPI.
- Build web first, then Android, then Windows. Share server behavior and API
  contracts, not native UI code.
- Alternatives considered: Rust/WebAssembly frontend, a separate server database,
  Flutter, Tauri, React Native, and separate dedicated IDEs.

## Reasons

Rust fits the learning goal and server domain; SQLite avoids a managed database
service. React provides mature browser tooling. Separate native clients permit
platform-specific navigation, notifications, and integration without forcing one
UX on both systems. VS Code provides a common workspace, although Kotlin Android
and WinApp tooling currently have experimental/prerelease limitations.

## Consequences and verification

The first implementation scope is refined by [ADR 5](adr_5.md) (authentication),
[ADR 6](adr_6.md) (configuration/delivery), and [ADR 7](adr_7.md) (simple tasks).
Scheduling and the recurrence worker remain future work.

There are multiple UI implementations and languages to maintain. The initial
server supports one replica and one family; an external OIDC provider and HTTPS
termination are deployment prerequisites, not bundled services. SDKs remain
necessary even when editing only in VS Code.

Verify API behavior with integration tests, web journeys with Playwright, Android
journeys with Compose UI tests, and Windows journeys with native UI automation.
Test container replacement and data persistence. Detailed milestones and SDK
requirements live in the development plan and environment guide.
