import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { assertVersionParity, versionMismatches } from "./check-release-version.mjs";

function fixture(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "ravenbot-version-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  fs.mkdirSync(path.join(root, "src-tauri"), { recursive: true });
  fs.writeFileSync(path.join(root, "package.json"), JSON.stringify({ version: "1.2.3" }));
  fs.writeFileSync(path.join(root, "package-lock.json"), JSON.stringify({
    version: "1.2.3",
    packages: { "": { version: "1.2.3" } },
  }));
  fs.writeFileSync(path.join(root, "Cargo.toml"), '[workspace.package]\nversion = "1.2.3"\n');
  fs.writeFileSync(path.join(root, "src-tauri/Cargo.toml"), '[package]\nversion = "1.2.3"\n');
  fs.writeFileSync(path.join(root, "src-tauri/tauri.conf.json"), JSON.stringify({ version: "1.2.3" }));
  fs.writeFileSync(path.join(root, "Cargo.lock"), '[[package]]\nname = "ravenbot"\nversion = "1.2.3"\n');
  fs.writeFileSync(path.join(root, "CHANGELOG.md"), "# Changelog\n\n## 1.2.3 — release\n");
  return root;
}

test("accepts matching manifests, lockfiles and changelog", (t) => {
  const root = fixture(t);
  assert.deepEqual(versionMismatches(root), []);
  assert.equal(assertVersionParity(root), "1.2.3");
});

test("reports every mismatched release surface", (t) => {
  const root = fixture(t);
  fs.writeFileSync(path.join(root, "src-tauri/tauri.conf.json"), JSON.stringify({ version: "1.2.4" }));
  fs.writeFileSync(path.join(root, "CHANGELOG.md"), "# Changelog\n\n## Unreleased\n");
  const mismatches = versionMismatches(root);
  assert.equal(mismatches.length, 2);
  assert.match(mismatches[0], /tauri\.conf\.json/);
  assert.match(mismatches[1], /CHANGELOG\.md/);
  assert.throws(() => assertVersionParity(root), /Release version mismatch/);
});
