# Code coverage (Rust)

Coverage reporting is **informational only** (DEF-11). It publishes a
number for visibility; it does not gate merges and no threshold is
enforced yet. This document describes how to run it, what it measures,
its current honest limits, and how it will be tightened.

## Run it locally

Prerequisites:

```sh
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov   # or: cargo binstall cargo-llvm-cov
```

On Linux you also need the same system dependencies as
`cargo test --workspace` (GTK/WebKit/dbus headers etc. — see the `test`
job in `.github/workflows/ci.yml`), because coverage builds and links
the same workspace members, including `src-tauri`.

Then, via the Makefile (same command as CI):

```sh
make coverage
# equivalent to:
cargo llvm-cov --workspace --summary-only --lcov --output-path lcov.info
```

This prints a per-file/workspace summary to the terminal and writes an
LCOV report to `lcov.info` in the repo root, which tools such as
`genhtml` or a code-hosting coverage viewer can render per line.

## Run it in CI

The `coverage` job in `.github/workflows/ci.yml` runs on `ubuntu-latest`
on pushes/PRs to `master`:

1. Checks out the repo and installs stable Rust with the
   `llvm-tools-preview` component.
2. Installs `cargo-llvm-cov` via `taiki-e/install-action` (SHA-pinned,
   verified against upstream).
3. Installs the Linux build dependencies the `test` job uses.
4. Runs `cargo llvm-cov --workspace --summary-only --lcov --output-path lcov.info`.
5. Uploads `lcov.info` as the `coverage-lcov` artifact on the workflow
   run (also when earlier steps fail, so a partial report is visible).

The job sets `continue-on-error: true` — DEF-11 informational first;
gate per-crate thresholds later (see the ratchet plan below). A failed
coverage job therefore does **not** fail the workflow or block a merge;
read its log and artifact directly if you care about the number.

## What it measures

`cargo-llvm-cov` uses LLVM source-based coverage instrumentation: the
workspace test suite is compiled with coverage instrumentation, run,
and the executed lines/regions/functions are tallied per source file
and rolled up into the summary and the `lcov.info` report.

Scope and limits, honestly:

- **Rust workspace only.** Frontend TypeScript/Svelte code is not
  measured by this job (it has its own `bun run check` / `bun run test`
  steps in the `test` job, and Vitest coverage providers are present in
  the lockfile, but no frontend coverage is published here).
- **Only tests that run is counted.** Code exercised solely by
  `#[ignore]`d tests stays uncovered in this report — notably the live
  Docker sandbox test that the `test` job runs as a separate step is not
  re-run under `cargo llvm-cov`, so its lines read as uncovered even
  when that step passes.
- **Linux only.** The `platform-contracts` macOS/Windows behaviour is
  not represented; platform-specific code for those OSes will look
  less covered than it is in practice.
- Being executed is not the same as being asserted. A high percentage
  says lines ran under tests, not that the tests checked them well.

## Current status

- No baseline percentage has been recorded yet, and no per-crate or
  workspace threshold exists.
- The job is informational (`continue-on-error: true`) precisely
  because there is nothing to gate on until a baseline exists —
  gating at an invented number would either fail forever or pass
  vacuously, both of which teach people to ignore CI (the same reason
  clippy is report-only in the `test` job).

## Ratchet plan

1. **Record a baseline.** From the first stable CI runs, note the
   workspace summary and reasonable per-crate percentages.
2. **Set floors at or slightly below baseline.** Fail the job when a
   crate drops below its floor, so coverage can only be maintained
   or improved — this is the "gate on new code" intent from DEF-11.
3. **Raise the floors** as tests are added, per crate, in the same
   change that adds the tests.
4. **Remove `continue-on-error`** once the floors are in place and the
   job has proven stable enough to be a required check; until then it
   stays explicitly informational in `ci.yml` and here.
