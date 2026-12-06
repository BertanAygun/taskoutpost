# ADR 9: Separate native clients and unsigned CI distributions

Status: Accepted

## Context

The initial native apps need independently designed UX, repeatable agent-driven
verification, and downloadable CI builds without production signing credentials.

## Decision

Implement Android in Kotlin with Jetpack Compose and Windows in C# with WinUI 3.
Both consume the versioned server API and implement sign-in, private tasks,
completion history, profile editing, and admin account management. They share
the API contract, not UI source. No due-date or notification feature is implied
by the initial clients.

Use Gradle with a checked-in wrapper, JDK 17, and Android SDK 35. Android targets
API 35 and supports API 26+. Use .NET 10 for C# and an unpackaged x64 WinUI app
with a self-contained Windows App SDK/runtime distribution, avoiding a local
development certificate or Store identity requirement.

CI runs JUnit/xUnit unit tests, Android lint, Compose instrumentation tests on an
emulator, and FlaUI/UIA3 Windows UI Automation tests. Upload a debug-signed installable APK
and a ZIP containing the Windows application and its runtime files. Version-tag
releases include these clearly labeled development artifacts as well as server
archives. The Docker image remains Linux-only and contains neither native app
nor native SDK.

## Development choices and reasons

Separate apps allow platform-specific navigation and future notification UX.
Compose and WinUI provide native accessibility and automated UI testing.
Checked-in manifests pin build dependencies; CI uses clean restores and builds.
Core client state/network behavior is testable separately from the platform UI.

Do not invent production signing keys or commit keystores, certificates, SDKs,
tokens, build output, or local machine settings. Debug Android signatures are for
testing, not stable production upgrades. Production Android signing and Windows
Store/MSIX publishing need separately provisioned signing credentials and a
future delivery decision.

## Consequences and verification

Windows needs Windows 10 version 2004 or later and an x64 machine. Android and
Windows releases are online clients; the server remains the source of truth.
Native UI automation must run on its corresponding platform. Document exact
local commands and report unavailable emulator/runtime checks rather than
substituting web tests or claiming native checks passed.
