import { readFile } from "node:fs/promises";

const read = (file) => readFile(new URL(`../${file}`, import.meta.url), "utf8");
const { version } = JSON.parse(await read("package.json"));
const versions = [
  [
    "server",
    (await read("server/Cargo.toml")).match(/^version\s*=\s*"([^"]+)"/m)?.[1],
  ],
  [
    "Android",
    (await read("android/app/build.gradle.kts")).match(
      /versionName\s*=\s*"([^"]+)"/,
    )?.[1],
  ],
  [
    "WinUI",
    (await read("windows/TaskOutpost.App/TaskOutpost.App.csproj")).match(
      /<Version>([^<]+)<\/Version>/,
    )?.[1],
  ],
];
for (const [component, actual] of versions) {
  if (actual !== version)
    throw new Error(
      `${component} version must match package.json (${version})`,
    );
}
const tag =
  process.env.GITHUB_REF_TYPE === "tag" ? process.env.GITHUB_REF_NAME : null;
if (tag && tag !== `v${version}`)
  throw new Error(`Release tag must be v${version}`);
console.log(`Server, web, Android, and WinUI versions agree: ${version}`);
