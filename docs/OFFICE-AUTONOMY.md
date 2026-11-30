# Office Autonomy — Technical Spec

Status: Implemented and verified
Owner: RAVENBOT
Last updated: 2026-11-30

## 1. Problem

Office graph nodes currently use the unattended `Review` policy, which parks every
high-risk tool on an approval card. Builds, tests, file edits, browser
observation/navigation, ordinary shell commands and other reversible workspace
actions therefore interrupt the office constantly. Users want autonomy without
losing a final gate for irreversible or machine-wide destruction.

## 2. Goal

Office agents execute normal workspace work without permission cards and request
confirmation only for critical destructive or outward-facing actions. Whole-device,
root-level and RAVENBOT-state destruction remain hard-blocked.

## 3. Non-goals

- No change to 1:1 chat, routine, channel-task or interactive bot approval modes.
- No removal of budget, kill-switch, sandbox, path-confinement or network grants.
- No automatic approval for whole-device formatting, root wipes, privilege
  escalation, host-device writes or destruction of RAVENBOT's own database/keys.
- No attempt to infer whether an arbitrary remote host is production. Remote
  commands are classified by their concrete action and payload.
- No out-of-band SSH host-key pinning. `ssh_remote` disables user config/default
  identities and keeps TOFU known-host state in RAVENBOT's app-owned data root,
  outside agent workspaces; operators can pin keys there before first use.
- No payment, purchase or messaging SDK changes.

## 4. Policy

### Auto-run in office nodes

Reads, memory/notes, file writes/edits, builds, tests, preflighted package/Make
scripts, ordinary shell commands, local git work, read-only Docker work, browser
observation/navigation and reversible API reads run without a card. Known
high-risk tools are allowlisted; unknown commands/connectors fail closed to
confirmation.

### Critical confirmation

A distinct `critical` approval card is shown for:

- Mutating SQL or destructive shell/file operations not classified as forbidden.
- Important or recursive deletes outside known disposable build directories.
- Force-push/shared-history rewrites and publishes/deploys/destroys.
- External message posts and mutating HTTP methods.
- `ssh_remote` writes/tunnels and all remote shell execution. Connection tests
  and downloads into the workspace remain normal work. Shell `ssh`/`scp`/`rsync`
  are blocked because they can load implicit config; use `ssh_remote` instead.
- Container builds/runs, package lifecycle mutations, desktop control, browser
  mutations, mutating API tests, model-backed media calls, unknown shell/external
  commands and unknown high-risk/connector tools.
- Credential removal and other clearly irreversible configuration changes.

### Always blocked

No approval card can authorize:

- `mkfs`, disk/device wipes, root/home/system-tree recursive deletion.
- `sudo`/`doas`, host administrator escalation, privileged host/container access.
- Poweroff/reboot/halt and root-level service/system destruction.
- Overwrite/delete of RAVENBOT's database, account registry, vault, keys or config,
  including through filesystem aliases and patch formats.
- Leaving the office workspace with `cd`/`pushd`/`env --chdir`, unverifiable shell
  wrappers or variable-bearing/outside write targets, indirect `eval`/`source`,
  shell SSH/rsync with implicit config, and resolved package/Make
  recipes that destroy root/machine state.
- Administrator package-manager operations and Docker host mounts/capabilities.
- Detached containers, user service-manager mutations and other daemon/session
  creation that can outlive the approved operation.

A blocked call returns a precise non-retryable tool result and an audit entry.

## 5. Acceptance criteria

- [x] Given an office node and a normal `file_write`, when it runs, then no approval
  row/card is created and the write executes.
- [x] Given an office node and `rm -rf src`, when it runs, then a `critical`
  approval row/card is created before execution.
- [x] Given a denied critical call, when the model continues, then the destructive
  operation does not execute and the denial is auditable.
- [x] Given an approved critical shell call, when the skill executes, then the
  per-call approval bypasses the ordinary destructive denylist exactly once.
- [x] Given `rm -rf /`, `mkfs`, `sudo`, or a RAVENBOT-state overwrite, when any mode
  runs it, then it is hard-blocked and cannot be approved.
- [x] Given a routine, 1:1 chat, or standalone graph, when the same tool runs,
  then its existing approval policy is unchanged.
- [x] Given a package/Make task, when it is classified, then the card/audit uses
  the resolved command and recipe; concurrent manifest, script, symlink or
  workspace-resolved executable changes prevent execution.
- [x] Given an autonomous project task, when it finishes, then its process group
  or named Docker container is confirmed gone before the mutation lock is
  released and session/daemon escape is refused.
- [x] Given an unknown high-risk connector or a filesystem alias, when it runs,
  then it fails closed to confirmation or the canonical protected-path check.
- [x] Given a critical approval, when it renders, then chat and Attention use a
  distinct danger treatment in all twelve locales.
- [x] Given full Rust/frontend/build/visual gates, when the slice ships, then all
  pass and the repository is committed/pushed cleanly.

## 6. Design

Add `RunApprovalPolicy::Autonomous` for office graph nodes. It resolves ordinary
tool approval to `Full`, but `auto_allow_for` remains false so critical calls park.
The safety module classifies each normalized call as allowed, critical or
forbidden. The runtime checks forbidden first, asks only for critical calls, and
passes a per-call `critical_approved` flag in `SkillContext`. Shell execution
reclassifies the exact command after approval; task execution compares a SHA-256
fingerprint of the resolved manifest/recipe, referenced local scripts,
workspace-resolved executables (including inherited workspace `PATH` entries,
ancestor `node_modules/.bin` entries), permission bits and symlink targets. It
rejects variable expansion, incomplete closures and session/daemon escape, then
rechecks the snapshot under the global mutation lock before spawn. Autonomous
project tasks run in the foreground in a dedicated process group; Docker-tier
tasks also receive a unique container name. Every remaining process-group member
or daemon-owned container is terminated and confirmed gone before that lock is
released. Cleanup has no early timeout that could reopen the workspace. Durable
agent tasks are the background path and use one validated, snapshotted/locked
workspace rather than every office root. Forbidden checks still run inside each
skill. Delegated/task children inherit the policy but not the per-call approval,
stay inside office/task roots, and cannot escalate a sandboxed parent to host
execution.

## 7. Rollout and rollback

The behavior applies to newly started office graph nodes. Existing interactive
and routine policies are unchanged. Rollback is a code/config revert to `Review`
for office nodes; no data migration is required. Pending critical cards remain
fail-closed and expire/deny normally.

## 8. Verification

Verified on 2026-11-30:

- `cargo fmt --all -- --check`
- `cargo check --workspace --all-targets`
- `cargo test --workspace --all-targets` (all non-opt-in tests passed)
- `cargo build --release -p ravenbot`
- `npm test` — 181 files, 1,224 tests passed
- `npm run check` — Svelte, release-version, UI, ARIA and no-payment gates passed
- `npm run build`
- `npm run test:visual` — 8 Playwright snapshots passed
- Focused Clippy checks for the changed skills/sandbox code reported no diagnostics
- Independent focused security review completed with no remaining blockers

The strict repository-wide command
`cargo clippy --workspace --all-targets -- -D warnings` remains blocked by
pre-existing `ravenbot-core` diagnostics in `chatroom.rs`, `model.rs` and
`browser_dock.rs`; this slice introduces no changed-file Clippy diagnostics.
