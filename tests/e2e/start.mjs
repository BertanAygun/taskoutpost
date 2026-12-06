import { spawn } from "node:child_process";
import { mkdtemp, writeFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";
import {
  startProvider,
  bootstrapSecret,
  clientId,
  clientSecret,
} from "./provider.mjs";

const root = fileURLToPath(new URL("../../", import.meta.url));
process.chdir(root);
const profile = process.env.TASKOUTPOST_E2E_PROFILE ?? "debug";
const port = Number(process.env.TASKOUTPOST_E2E_PORT ?? 4310);
const providerPort = Number(process.env.TASKOUTPOST_E2E_PROVIDER_PORT ?? 4311);
if (!["debug", "release"].includes(profile)) {
  throw new Error("TASKOUTPOST_E2E_PROFILE must be debug or release");
}
const temporary = await mkdtemp(path.join(tmpdir(), "taskoutpost-e2e-"));
let provider;
let backend;
let stopping = false;

async function stop(code) {
  if (stopping) return;
  stopping = true;
  if (backend && backend.exitCode === null) {
    const exited = new Promise((resolve) => backend.once("exit", resolve));
    backend.kill();
    await exited;
  }
  await provider?.close();
  await rm(temporary, {
    recursive: true,
    force: true,
    maxRetries: 5,
    retryDelay: 100,
  });
  process.exit(code);
}
process.on("SIGTERM", () => void stop(0));
process.on("SIGINT", () => void stop(0));
process.on("message", (message) => {
  if (message === "stop") void stop(0);
});

try {
  // Compile assets and server as prerequisites of the end-to-end test itself.
  await build();
  await new Promise((resolve, reject) => {
    const cargo = spawn(
      "cargo",
      [
        "build",
        "--locked",
        "--manifest-path",
        path.join(root, "server", "Cargo.toml"),
        "--features",
        "bundled-ui,test-clock",
        ...(profile === "release" ? ["--release"] : []),
      ],
      { stdio: "inherit" },
    );
    cargo.once("error", reject);
    cargo.once("exit", (code) =>
      code === 0
        ? resolve()
        : reject(new Error(`Test server compilation failed (${code})`)),
    );
  });
  provider = await startProvider({
    port: providerPort,
    appUrl: `http://127.0.0.1:${port}`,
  });
  const config = {
    bind: `127.0.0.1:${port}`,
    public_url: `http://127.0.0.1:${port}`,
    database_directory: path.join(temporary, "data"),
    bootstrap_secret: bootstrapSecret,
    allow_insecure_loopback: true,
    session_hours: 1,
    oidc: {
      issuer: provider.issuer,
      client_id: clientId,
      client_secret: clientSecret,
      display_name: "Test OIDC",
    },
  };
  const configPath = path.join(temporary, "config.json");
  await writeFile(configPath, JSON.stringify(config), { mode: 0o600 });
  const executable = path.join(
    root,
    "server",
    "target",
    profile,
    process.platform === "win32" ? "taskoutpost.exe" : "taskoutpost",
  );
  backend = spawn(executable, ["--config", configPath], { stdio: "inherit" });
  backend.once("error", (error) => {
    console.error(error.message);
    void stop(1);
  });
  backend.once("exit", (code) => {
    if (!stopping) void stop(code ?? 1);
  });
} catch (error) {
  console.error(error.message);
  await stop(1);
}
