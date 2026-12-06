# Development environment

Task Outpost uses VS Code across its components. Android Studio and Visual Studio
are optional alternatives with more integrated tools for their respective platforms.

| Part | Folder | Language | VS Code tooling |
| --- | --- | --- | --- |
| Server | `server\` | Rust | rust-analyzer and C/C++ |
| Web UI | `web\` | TypeScript, React | Built-in TypeScript, ESLint, Prettier |
| API contract | `api\` | OpenAPI YAML | YAML extension |
| Container | `Dockerfile`, `compose.yaml` | Docker | Container Tools |
| Android app | `android\` | Kotlin, Jetpack Compose | Kotlin by JetBrains and Android SDK tools |
| Windows app | `windows\` | C#, WinUI 3 | C#, WinApp, .NET SDK, and WinApp CLI |

The server, web UI, API contract, container, Android, and Windows clients exist.
JavaScript tooling
uses the root `package.json`; there is no separate `web\package.json`.

## Shared prerequisites

- Git
- [Rust via rustup](https://rustup.rs), pinned by `rust-toolchain.toml`.
  On Windows, rustup requires the Visual Studio C++ build tools; installing the
  **Desktop development with C++** workload satisfies this.
- [Node.js 24 LTS](https://nodejs.org) with npm
- [Docker Desktop](https://www.docker.com/products/docker-desktop/)
- For Android: JDK 17, Android SDK 35, build-tools 35.0.0, platform tools, and an
  emulator or device. Use the checked-in Gradle 8.11.1 wrapper.
- For WinUI: Windows 10 version 2004+ x64 and .NET 10 SDK. Windows SDK build
  tools/WinUI are restored through NuGet. WinApp CLI/Visual Studio are optional;
  the unpackaged app needs neither Developer Mode nor a development certificate.

## VS Code

The repository recommends these extensions in `.vscode\extensions.json`. Find
them under **Extensions: Show Recommended Extensions** in VS Code; recommendations
do not install extensions automatically.

| Extension | ID | Purpose |
| --- | --- | --- |
| rust-analyzer | `rust-lang.rust-analyzer` | Rust code completion, navigation, inline errors, and refactoring. |
| C/C++ | `ms-vscode.cpptools` | Rust debugging on Windows with the MSVC toolchain. |
| Even Better TOML | `tamasfe.even-better-toml` | `Cargo.toml` and other TOML files. |
| Kotlin by JetBrains | `JetBrains.kotlin-server` | Kotlin editing; currently alpha with experimental Android Gradle support. |
| C# | `ms-dotnettools.csharp` | C# editing and debugging for the Windows app. |
| WinApp | `microsoft-winappcli.winapp` | WinUI tooling; prerelease and requires WinApp CLI. |
| ESLint | `dbaeumer.vscode-eslint` | Web UI linting. |
| Prettier | `esbenp.prettier-vscode` | Web UI formatting. |
| Container Tools | `ms-azuretools.vscode-containers` | Dockerfile and Compose editing, and container management. |
| YAML | `redhat.vscode-yaml` | OpenAPI and Compose YAML validation. |

Do not install the deprecated `rust-lang.rust` extension; it conflicts with
rust-analyzer.

To show Clippy lints while editing, set `rust-analyzer.check.command` to
`clippy` in your VS Code settings. Extensions do not replace the SDKs and other
prerequisites listed above.

## Optional IDEs

Android Studio provides integrated Compose previews, Android debugging, and SDK
management if the VS Code workflow is limiting. Visual Studio's WinUI workload
offers a more integrated Windows development experience. Neither is required
for the chosen VS Code workflow.

## Development and automated checks

Run commands from the repository root. Add `%USERPROFILE%\.cargo\bin` to your
Windows PATH if the terminal cannot find Cargo. Use a developer terminal with
the C++ build tools configured if MSVC/linker detection fails.

Install dependencies with `npm ci`. Copy `config\config.local.example.json` to
`config\config.json`, set Pocket ID credentials and a random bootstrap secret,
and register `http://127.0.0.1:5173/auth/callback`.

Run `cargo run --manifest-path .\server\Cargo.toml -- --config .\config\config.json`
and `npm run dev` in separate terminals. Vite proxies `/api` and `/auth` to
port 3000; the browser origin and configured callback use port 5173.

| Check | Command |
| --- | --- |
| Rust formatting | `cargo fmt --manifest-path .\server\Cargo.toml --check` |
| Rust unit/API tests | `cargo test --locked --manifest-path .\server\Cargo.toml` |
| Frontend formatting | `npm run format:check` |
| Frontend types | `npm run typecheck` |
| Frontend lint | `npm run lint` |
| Regenerate API types | `npm run generate:api` |
| Browser installation | `npx playwright install chromium` |
| Real browser journeys | `npm run test:e2e` |
| Rust lint, after E2E generates web assets | `cargo clippy --locked --manifest-path .\server\Cargo.toml --all-targets --features bundled-ui,test-clock -- -D warnings` |

Tests use temporary databases and a local OIDC protocol fixture that signs real
tokens and validates PKCE/client credentials. No actual Pocket ID account or
production configuration is used. E2E occupies loopback ports 4310 and 4311,
compiles the frontend and bundled test executable as test prerequisites, and
stops its servers afterward. Do not run it alongside another process using those
ports. `web\dist`, Playwright reports, and compiler output are ignored.
To exercise the optimized executable with the same journeys, set
`$env:TASKOUTPOST_E2E_PROFILE = 'release'` before running the E2E command. This
compilation is part of the test; remove the variable afterward for normal debug
tests.

The first E2E run requires Rust compilation and a browser download. Linux CI uses
`npx playwright install --with-deps chromium` to provision system dependencies.
On failure, inspect `playwright-report` and `test-results` for screenshots/traces.
Rust tests report failures in the terminal.

## CI and distribution

`.github\workflows\ci.yml` runs formatting, type/lint checks, Rust tests, generated
API drift checks, and Playwright on Windows and Linux. It packages bundled server
executables for both platforms. A separate Linux job builds the Docker image and
tests real OIDC sign-in, read-only config, non-root execution, and persistence
across container restart with `node tests/docker-smoke.mjs taskoutpost:test`.

Main and version-tag pushes publish images to GHCR only after web/server checks,
native checks/builds/UI journeys, binary packaging, and Docker verification pass.
Tags such as `v0.1.0` must match application versions and create a GitHub release
containing server archives, the debug Android APK, and the unsigned WinUI ZIP.
PRs build/test but never publish. CI artifacts are available without making a
release. See [native commands and prerequisites](native-apps.md) for Gradle,
Compose, .NET, and FlaUI. Store/MSIX publishing and production signing are deferred.

## References

- [Rust in VS Code](https://code.visualstudio.com/docs/languages/rust)
- [Build your first WinUI app](https://learn.microsoft.com/en-us/windows/apps/get-started/start-here)
- [WinApp VS Code extension](https://learn.microsoft.com/en-us/windows/apps/develop/ai-assisted/vs-code-tools)
- [Android SDK command-line tools](https://developer.android.com/tools)
- [Jetpack Compose](https://developer.android.com/compose)
