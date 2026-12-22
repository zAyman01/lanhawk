// Builds and signs a release: the installer, its signature and latest.json,
// ready to attach to a GitHub release. Uploads nothing. See docs/release.md.
//
//   pnpm release               build, sign, write latest.json
//   pnpm release --no-build    sign the installer that is already built
//
// The private key comes from TAURI_SIGNING_PRIVATE_KEY or
// TAURI_SIGNING_PRIVATE_KEY_PATH, its password from
// TAURI_SIGNING_PRIVATE_KEY_PASSWORD.

import { execSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const REPO = "https://github.com/zAyman01/lanhawk";
const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (path) => readFileSync(join(root, path), "utf8");
const run = (command) => execSync(command, { cwd: root, stdio: "inherit" });

function fail(message) {
  console.error(`release: ${message}`);
  process.exit(1);
}

// App, helper and installer must carry one version: the helper compares the
// signed file name with its own.
const versions = {
  "Cargo.toml": read("Cargo.toml").match(/^\[workspace\.package\][^[]*?^version = "(.+?)"/ms)?.[1],
  "crates/lanhawk-app/tauri.conf.json": JSON.parse(read("crates/lanhawk-app/tauri.conf.json")).version,
  "ui/package.json": JSON.parse(read("ui/package.json")).version,
};
const version = versions["Cargo.toml"];
if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) fail(`bad version in Cargo.toml: ${version}`);
for (const [file, v] of Object.entries(versions)) {
  if (v !== version) fail(`${file} says ${v}, Cargo.toml says ${version}`);
}
if (!read("crates/lanhawk-core/update-key.pub").trim()) {
  fail("crates/lanhawk-core/update-key.pub is empty, so this build could never update itself");
}
if (!process.env.TAURI_SIGNING_PRIVATE_KEY && !process.env.TAURI_SIGNING_PRIVATE_KEY_PATH) {
  fail("set TAURI_SIGNING_PRIVATE_KEY_PATH to the update key");
}

if (!process.argv.includes("--no-build")) run("pnpm build");

const folder = join(root, "target/release/bundle/nsis");
const name = `Lanhawk_${version}_x64-setup.exe`;
const installer = join(folder, name);
if (!existsSync(installer)) fail(`${installer} does not exist`);
run(`pnpm tauri signer sign "${installer}"`);

const manifest = {
  version,
  pub_date: new Date().toISOString(),
  platforms: {
    "windows-x86_64": {
      signature: readFileSync(`${installer}.sig`, "utf8").trim(),
      url: `${REPO}/releases/download/v${version}/${name}`,
    },
  },
};
writeFileSync(join(folder, "latest.json"), `${JSON.stringify(manifest, null, 2)}\n`);
console.log(`\nAttach to release v${version}:\n  ${installer}\n  ${join(folder, "latest.json")}`);
