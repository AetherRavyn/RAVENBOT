import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const SEMVER = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;

function read(root, relative) {
  return fs.readFileSync(path.join(root, relative), "utf8");
}

function tomlSectionVersion(text, section) {
  const body = text.split(`[${section}]`)[1]?.split(/\n\[/)[0];
  return body?.match(/^version\s*=\s*"([^"]+)"/m)?.[1] ?? null;
}

function cargoLockVersion(text, name) {
  const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return text.match(new RegExp(`\\[\\[package\\]\\]\\nname = "${escaped}"\\nversion = "([^"]+)"`))?.[1] ?? null;
}

/** Return every manifest/release-note version that disagrees with package.json. */
export function versionMismatches(root = ROOT) {
  const packageJson = JSON.parse(read(root, "package.json"));
  const packageLock = JSON.parse(read(root, "package-lock.json"));
  const tauri = JSON.parse(read(root, "src-tauri/tauri.conf.json"));
  const changelog = read(root, "CHANGELOG.md");
  const expected = packageJson.version;
  const firstSection = changelog.match(/^## (.+)$/m)?.[1] ?? "";
  const changelogVersion = firstSection.match(/^(\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?)\b/)?.[1] ?? null;
  const versions = [
    ["package-lock.json", packageLock.version],
    ["package-lock.json packages['']", packageLock.packages?.[""]?.version],
    ["Cargo.toml [workspace.package]", tomlSectionVersion(read(root, "Cargo.toml"), "workspace.package")],
    ["src-tauri/Cargo.toml [package]", tomlSectionVersion(read(root, "src-tauri/Cargo.toml"), "package")],
    ["src-tauri/tauri.conf.json", tauri.version],
    ["Cargo.lock ravenbot", cargoLockVersion(read(root, "Cargo.lock"), "ravenbot")],
    ["CHANGELOG.md first release", changelogVersion],
  ];

  if (!SEMVER.test(expected)) {
    return [`package.json has an invalid semantic version: ${expected}`];
  }
  return versions
    .filter(([, version]) => version !== expected)
    .map(([source, version]) => `${source}: expected ${expected}, found ${version ?? "missing"}`);
}

export function assertVersionParity(root = ROOT) {
  const mismatches = versionMismatches(root);
  if (mismatches.length > 0) {
    throw new Error(`Release version mismatch:\n${mismatches.join("\n")}`);
  }
  return JSON.parse(read(root, "package.json")).version;
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  try {
    const version = assertVersionParity();
    console.log(`Release version parity OK (${version})`);
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 1;
  }
}
