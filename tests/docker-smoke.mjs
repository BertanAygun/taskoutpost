import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { mkdtemp, mkdir, writeFile, chmod, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  startProvider,
  bootstrapSecret,
  clientId,
  clientSecret,
} from "./e2e/provider.mjs";

if (process.platform !== "linux")
  throw new Error("Docker smoke test requires Linux host networking");
const image = process.argv[2] ?? "taskoutpost:test";
const name = `taskoutpost-smoke-${process.pid}`;
const temporary = await mkdtemp(path.join(tmpdir(), "taskoutpost-docker-"));
let provider;
let created = false;
const docker = (...args) =>
  execFileSync("docker", args, { encoding: "utf8" }).trim();
const base = "http://127.0.0.1:3000";

async function ready() {
  const deadline = Date.now() + 60_000;
  while (Date.now() < deadline) {
    try {
      if ((await fetch(`${base}/health`)).ok) return;
    } catch {
      /* Wait for the container to bind its listener. */
    }
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  throw new Error("Container did not become ready");
}

try {
  provider = await startProvider({ appUrl: base });
  const configuration = path.join(temporary, "config");
  const data = path.join(temporary, "data");
  await mkdir(configuration);
  await mkdir(data);
  // These are synthetic test fixtures; production secrets should be restricted to UID 10001.
  await chmod(temporary, 0o755);
  await chmod(configuration, 0o755);
  await chmod(data, 0o777);
  await writeFile(
    path.join(configuration, "config.json"),
    JSON.stringify({
      bind: "127.0.0.1:3000",
      public_url: base,
      database_directory: "/data",
      bootstrap_secret: bootstrapSecret,
      allow_insecure_loopback: true,
      // The issuer and client secret come from environment variables below.
      oidc: { client_id: clientId },
    }),
    { mode: 0o644 },
  );
  await writeFile(
    path.join(configuration, "client-secret"),
    `${clientSecret}\n`,
    {
      mode: 0o644,
    },
  );
  docker(
    "run",
    "-d",
    "--name",
    name,
    "--network",
    "host",
    "--env",
    `TASKOUTPOST_OIDC_ISSUER=${provider.issuer}`,
    "--env",
    "TASKOUTPOST_OIDC_CLIENT_SECRET_FILE=/config/client-secret",
    "--mount",
    `type=bind,source=${configuration},target=/config,readonly`,
    "--mount",
    `type=bind,source=${data},target=/data`,
    image,
  );
  created = true;
  const mounts = JSON.parse(
    docker("inspect", "--format", "{{json .Mounts}}", name),
  );
  assert.equal(mounts.length, 2);
  assert.equal(
    mounts.find((mount) => mount.Destination === "/config").RW,
    false,
  );
  assert.equal(mounts.find((mount) => mount.Destination === "/data").RW, true);
  assert.equal(
    docker("inspect", "--format", "{{.Config.User}}", name),
    "10001:10001",
  );
  await ready();
  const login = await fetch(`${base}/auth/login`, {
    method: "POST",
    headers: { Origin: base, "Content-Type": "application/json" },
    body: JSON.stringify({ bootstrap_secret: bootstrapSecret }),
  });
  assert.equal(login.status, 200);
  const flowCookie = login.headers.getSetCookie()[0].split(";")[0];
  const { url } = await login.json();
  const authorization = await fetch(url);
  const form = await authorization.text();
  const transaction = /name="transaction" value="([^"]+)"/.exec(form)?.[1];
  assert.ok(transaction);
  const authorize = await fetch(new URL("/authorize", provider.issuer), {
    method: "POST",
    body: new URLSearchParams({ transaction, username: "docker-admin" }),
    redirect: "manual",
  });
  assert.equal(authorize.status, 303);
  const callback = await fetch(authorize.headers.get("location"), {
    headers: { Cookie: flowCookie },
    redirect: "manual",
  });
  assert.equal(callback.status, 303);
  const sessionCookie = callback.headers
    .getSetCookie()
    .find((cookie) => cookie.startsWith("taskoutpost_session="))
    ?.split(";")[0];
  assert.ok(sessionCookie);
  const meResponse = await fetch(`${base}/api/v1/me`, {
    headers: { Cookie: sessionCookie },
  });
  assert.equal(meResponse.status, 200);
  const me = await meResponse.json();
  const headers = {
    Cookie: sessionCookie,
    Origin: base,
    "X-CSRF-Token": me.csrf_token,
    "Content-Type": "application/json",
  };
  const profile = await fetch(`${base}/api/v1/me`, {
    method: "PATCH",
    headers,
    body: JSON.stringify({ timezone: "UTC" }),
  });
  assert.equal(profile.status, 200);
  const previewResponse = await fetch(`${base}/api/v1/task-previews`, {
    method: "POST",
    headers,
    body: JSON.stringify({
      text: "Persist across container restart every day",
    }),
  });
  assert.equal(previewResponse.status, 200);
  const preview = await previewResponse.json();
  const create = await fetch(`${base}/api/v1/task-definitions`, {
    method: "POST",
    headers: { ...headers, "Idempotency-Key": randomUUID() },
    body: JSON.stringify({
      title: preview.title,
      due_date: preview.due_date,
      timezone: preview.timezone,
      recurrence: preview.recurrence,
    }),
  });
  assert.equal(create.status, 201);
  const { occurrence: task } = await create.json();
  docker("restart", name);
  await ready();
  const list = await fetch(`${base}/api/v1/occurrences?view=today`, {
    headers: { Cookie: sessionCookie },
  });
  assert.equal(list.status, 200);
  assert.deepEqual((await list.json()).items, [task]);
  const complete = await fetch(
    `${base}/api/v1/occurrences/${task.id}/complete`,
    {
      method: "POST",
      headers,
    },
  );
  assert.equal(complete.status, 200);
  const completed = await complete.json();
  assert.equal(completed.occurrence.created_at, task.created_at);
  assert.ok(completed.occurrence.completed_at);
  assert.ok(completed.next_due_date);
  assert.equal((await fetch(`${base}/config/config.json`)).status, 404);
  console.log(
    "Docker smoke passed: real OIDC, two mounts, non-root user, task/session persistence.",
  );
} catch (error) {
  if (created) console.error(docker("logs", name));
  throw error;
} finally {
  if (created) docker("rm", "-f", name);
  await provider?.close();
  await rm(temporary, { recursive: true, force: true });
}
