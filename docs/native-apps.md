# Android and Windows apps

The apps support the same online workflows as the web UI: sign-in, timezone
confirmation (proposing the device zone), previewed task entry with due dates and
`every`/`every!` recurrence, Overdue/Today/Upcoming/History views, display-name
edits, provider-managed email, and admin approval/roles/disablement. No
notifications, offline sync, or background service is implemented.

## Install and connect

CI uploads `taskoutpost-android-debug.apk` and
`taskoutpost-winui-windows-x64.zip`. Version-tag releases include both alongside
the **separate web-server archives**. CI artifacts only exist after a workflow
runs successfully. Android requires Android 8/API 26+; Windows requires Windows
10 version 2004+ on x64.

Allow installation of the debug APK on a test device, or use `adb install -r`.
Extract the entire Windows ZIP, keeping its DLLs and PRI files alongside
`TaskOutpost.App.exe`, and run that executable. Do not move just the EXE.
The APK is debug-signed and the Windows app is unpackaged/unsigned: neither is
a production-signed Store release. Different CI debug signing keys can require
uninstalling an earlier APK before upgrading. Android debug builds use the
separate `org.taskoutpost.app.debug` application ID.

Enter the **Task Outpost server origin**, for example `https://tasks.example.org`,
not the Pocket ID issuer. Use a valid HTTPS certificate. Android opens a system
browser Custom Tab. On Windows, select **Open browser to approve** after starting
sign-in. Sign in through Pocket ID, compare the code, explicitly approve the app,
and return to it. Initial bootstrap and pending-user messages appear in that
browser; the same server configuration and Pocket ID callback are reused.

The server must include migration 0002 and the native endpoints; restart an older
local server with the updated executable before connecting these apps. Provider
secrets remain in server configuration. Native sessions expire according to
`session_hours` and are revoked by app sign-out or account disablement. There is
no refresh token; sign in again after expiry. Android encrypts its credential
with an Android Keystore AES-GCM key; Windows uses Credential Locker.

For local development, Windows accepts `http://127.0.0.1:3000`. Android's
**debug build only** permits HTTP loopback. Forward the server to an emulator or
USB-debuggable phone:

```powershell
adb reverse tcp:3000 tcp:3000
```

Then enter `http://127.0.0.1:3000` on that device. The public URL and Pocket ID
callback must still match the browser origin. For a Vite server, forward/use
5173 instead. A phone's `127.0.0.1` is not the PC without `adb reverse`. Use HTTPS
and a reachable host for normal LAN/remote usage; never disable TLS validation.

## Android development

Development commands below assume a repository checkout, not just an app archive.

Install JDK 17, Android SDK command-line tools, platform-tools, SDK platform 35,
and build-tools 35.0.0. Set `JAVA_HOME` and `ANDROID_HOME`; alternatively put
`sdk.dir` in ignored `android\local.properties`. Use the checked-in wrapper;
no system Gradle install or Android Studio is required.

From the repository root in PowerShell:

```powershell
.\android\gradlew.bat -p .\android spotlessCheck testDebugUnitTest lintDebug assembleDebug
adb install -r .\android\app\build\outputs\apk\debug\app-debug.apk
```

Use `spotlessApply` to format Kotlin. On Linux/macOS, run `./gradlew` inside
`android`. Unit tests use JUnit/MockWebServer; lint is Android lint. Output is
`android\app\build\outputs\apk\debug\app-debug.apk`.

For Compose journeys, start an API 35 emulator or device, install the server/web
test prerequisites (Rust, Node, `npm ci`), and run:

```powershell
adb reverse tcp:4320 tcp:4320
node .\tests\native\run.mjs android
```

The harness starts the real Rust server and signed-token OIDC fixture on
4320/4321, creates an isolated admin and pending member, injects only those test
browser credentials into instrumentation, and cleans up. Compose drives the
actual UI/controller/API/Keystore path with a separate test preference/key
namespace; a test browser-launch callback completes
explicit approval through the real web API. Playwright separately covers the
full signed OIDC/browser-approval journey. No production auth bypass or personal
provider/configuration is used.

Reports are in `android\app\build\reports\tests`,
`android\app\build\reports\androidTests`, and the Android lint HTML report.

## Windows development

Install a .NET 10 SDK on Windows x64. `windows\global.json` selects .NET 10;
NuGet restores WinUI/Windows SDK build tools and the locked dependencies.
VS Code's C# extension is sufficient for editing; Visual Studio/WinApp are
optional. This unpackaged app needs no Developer Mode or signing certificate.

```powershell
Push-Location .\windows
dotnet restore TaskOutpost.slnx --locked-mode -p:Platform=x64
dotnet format whitespace TaskOutpost.slnx --verify-no-changes --no-restore
dotnet test .\TaskOutpost.Tests\TaskOutpost.Tests.csproj --configuration Release
dotnet publish .\TaskOutpost.App\TaskOutpost.App.csproj --configuration Release --output ..\artifacts\taskoutpost-winui-windows-x64 -p:Platform=x64
Pop-Location
.\artifacts\taskoutpost-winui-windows-x64\TaskOutpost.App.exe
```

The publish target explicitly includes the app PRI to work around
[microsoft/WindowsAppSDK#6720](https://github.com/microsoft/WindowsAppSDK/issues/6720).
Native UI tests launch the published output, catching missing runtime resources
that a successful compile alone misses.

With Rust/Node/web prerequisites installed, run:

```powershell
node .\tests\native\run.mjs windows
```

The xUnit/FlaUI UIA3 journey launches the real published app on an interactive
Windows desktop, uses UI Automation control patterns rather than coordinates,
and exercises sign-in approval, task completion/history, profile editing, app
restart/credential restoration, user approval/disablement, last-admin protection,
and logout against the real temporary server. It uses `--profile <directory>`
to isolate settings and the credential namespace from normal app storage under
`%LOCALAPPDATA%\TaskOutpost` and Credential Locker.
The runner reports failures in the terminal. Do not run Android and Windows
journeys simultaneously: they deliberately own the same isolated fixture ports.

## CI and delivery boundaries

Every PR/main push builds/checks Android and Windows. CI provisions an Android
emulator with Compose instrumentation and a Windows runner with FlaUI. Image
publishing/release jobs depend on native checks as well as web/server/container
checks. The Linux Docker image remains a single Rust process plus SQLite and web
assets, with exactly the existing `/config` and `/data` mounts.

ADRs [8](adr/adr_8.md) and [9](adr/adr_9.md) record authentication, tooling,
testing, storage, and distribution decisions. Production signing/Store/MSIX
delivery requires separately provisioned credentials and is not claimed here.
