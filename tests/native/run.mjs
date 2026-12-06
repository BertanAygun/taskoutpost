import { fork, spawn } from "node:child_process";
import { mkdtemp, writeFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { bootstrapSecret } from "../e2e/provider.mjs";

const root = fileURLToPath(new URL("../../", import.meta.url));
const mode = process.argv[2];
if (!["android", "windows"].includes(mode))
  throw new Error("Usage: node tests/native/run.mjs android|windows");
const origin = "http://127.0.0.1:4320";
const directory = await mkdtemp(path.join(tmpdir(), "taskoutpost-native-"));
const fixture = fork(path.join(root, "tests", "e2e", "start.mjs"), [], {
  cwd: root,
  env: {
    ...process.env,
    TASKOUTPOST_E2E_PORT: "4320",
    TASKOUTPOST_E2E_PROVIDER_PORT: "4321",
  },
  stdio: ["ignore", "inherit", "inherit", "ipc"],
});
let runner;
let stopping = false;
async function stop() {
  if (stopping) return;
  stopping = true;
  if (runner?.exitCode === null) runner.kill();
  if (fixture.exitCode === null && fixture.connected) {
    const exited = new Promise((resolve) => fixture.once("exit", resolve));
    fixture.send("stop");
    await exited;
  }
  await rm(directory, {
    recursive: true,
    force: true,
    maxRetries: 5,
    retryDelay: 100,
  });
}
process.on("SIGINT", () => void stop().then(() => process.exit(130)));
process.on("SIGTERM", () => void stop().then(() => process.exit(143)));

async function signIn(identity, bootstrap = false) {
  const cookies = new Map();
  async function send(url, options = {}) {
    const headers = { ...options.headers };
    if (new URL(url).origin === origin)
      headers.Cookie = [...cookies]
        .map(([key, value]) => `${key}=${value}`)
        .join("; ");
    const response = await fetch(url, {
      ...options,
      headers,
      redirect: "manual",
    });
    if (new URL(url).origin === origin) {
      for (const cookie of response.headers.getSetCookie()) {
        const [key, ...value] = cookie.split(";")[0].split("=");
        cookies.set(key, value.join("="));
      }
    }
    return response;
  }
  const login = await send(`${origin}/auth/login`, {
    method: "POST",
    headers: { Origin: origin, "Content-Type": "application/json" },
    body: JSON.stringify(
      bootstrap ? { bootstrap_secret: bootstrapSecret } : {},
    ),
  });
  if (login.status !== 200) throw new Error("Fixture login could not start");
  const { url } = await login.json();
  const provider = await send(url);
  const transaction = (await provider.text()).match(
    /name="transaction" value="([^"]+)"/,
  )?.[1];
  if (!transaction) throw new Error("Fixture provider transaction missing");
  const authorize = await send(new URL("/authorize", url), {
    method: "POST",
    body: new URLSearchParams({ transaction, username: identity }),
  });
  const callback = authorize.headers.get("location");
  if (!callback) throw new Error("Fixture provider callback missing");
  const result = await send(callback);
  if (result.status !== 303) throw new Error("Fixture OIDC callback rejected");
  const cookie = [...cookies]
    .map(([key, value]) => `${key}=${value}`)
    .join("; ");
  if (!bootstrap) return null;
  const me = await fetch(`${origin}/api/v1/me`, {
    headers: { Cookie: cookie },
  });
  if (!me.ok)
    throw new Error("Fixture bootstrap did not produce an active admin");
  return { cookie, csrf: (await me.json()).csrf_token };
}

try {
  const deadline = Date.now() + 600_000;
  while (true) {
    if (fixture.exitCode !== null)
      throw new Error("Native test server exited before readiness");
    if (Date.now() > deadline)
      throw new Error("Native test server readiness timed out");
    try {
      if ((await fetch(`${origin}/health`)).ok) break;
    } catch {
      /* Startup is asynchronous. */
    }
    await new Promise((resolve) => setTimeout(resolve, 500));
  }
  // Fix server time at noon UTC so "today" is 2027-03-10 in nearly every device zone.
  const clock = await fetch(`${origin}/test/clock`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ now: "2027-03-10T12:00:00Z" }),
  });
  if (clock.status !== 204) throw new Error("Fixture clock could not be set");
  const admin = await signIn("admin", true);
  await signIn("member");
  await writeFile(
    path.join(directory, "settings.json"),
    JSON.stringify({ server: origin }),
  );
  const env = {
    ...process.env,
    TASKOUTPOST_TEST_SERVER: origin,
    TASKOUTPOST_TEST_WEB_COOKIE: admin.cookie,
    TASKOUTPOST_TEST_WEB_CSRF: admin.csrf,
    TASKOUTPOST_TEST_PROFILE: directory,
    TASKOUTPOST_TEST_TODAY: "2027-03-10",
    TASKOUTPOST_TEST_APP: path.join(
      root,
      "artifacts",
      "taskoutpost-winui-windows-x64",
      "TaskOutpost.App.exe",
    ),
  };
  const command =
    mode === "windows"
      ? "dotnet"
      : process.platform === "win32"
        ? (process.env.ComSpec ?? "cmd.exe")
        : "./gradlew";
  const args =
    mode === "windows"
      ? [
          "test",
          "TaskOutpost.UiTests\\TaskOutpost.UiTests.csproj",
          "--configuration",
          "Release",
          "--logger",
          "console;verbosity=normal",
        ]
      : [
          ...(process.platform === "win32"
            ? ["/d", "/c", ".\\gradlew.bat"]
            : []),
          "connectedDebugAndroidTest",
          "--console=plain",
          "--stacktrace",
        ];
  runner = spawn(command, args, {
    cwd: path.join(root, mode === "windows" ? "windows" : "android"),
    env,
    stdio: "inherit",
  });
  const code = await new Promise((resolve, reject) => {
    runner.once("error", reject);
    runner.once("exit", resolve);
  });
  if (code !== 0) throw new Error(`Native UI tests failed (${code})`);
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
} finally {
  await stop();
}
