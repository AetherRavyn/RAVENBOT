# RAVENBOT full-system audit — December 2026

> **Status:** canonical competitive full-system audit. **Date:** 2026-12-05.
> **Supersedes as the single synthesis point:** `docs/MARKET-COMPARISON-2026-11.md`
> (market), `docs/COMPETITIVE-AUDIT-2026.md` (code), `docs/OPENCODE-PARITY.md`
> (harness/renderer), `docs/CLI-AGENTS.md` (adapters). Those remain the
> evidence trail; this document is the decision document.
>
> **Method:** prior audits treated as given for competitor facts; RAVENBOT
> claims spot-verified by grep/read on 2026-12-05 against the working tree
> (HEAD `c49034c` + the 2026-12-05 CLI-agent/hardening slice — see DEF-01). A claim
> counts as shipped only with a code path and a test (rule from
> `COMPETITIVE-AUDIT-2026.md` §1).
>
> **Disambiguation:** *MuseBot* below is `yincongcyincong/MuseBot` (small
> Go IM bot), not Meta's Muse, which is covered in
> `MARKET-COMPARISON-2026-11.md`. *Grok Bot* is xAI's closed cloud product;
> *Grok Build* is `xai-org/grok-build` (Apache-2.0 Rust TUI). There is no
> canonical open "GrokBot".

---

## 1. Executive verdict

RAVENBOT is not behind on agent capability; it is behind on **proof,
distribution trust, and a few load-bearing correctness paths**. The moat is
real — structured multi-agent offices over a DAG, a fail-closed sandbox
separate from approvals, a signed audit ledger with per-run actor
attribution, a headless daemon, and MCP in both directions — but three of
its trust claims currently rest on paths an auditor can falsify in minutes:

1. **Connector risk is name-inferred** (`SECURITY.md:288-289`): a malicious
   MCP server names a write tool `read_*` and is gated as a read.
2. **OpenAPI plugin execution skips the shared network guard**: it declares
   `Permission::Network { domains: ["*"] }`, ignores the skill context, and
   sends to `server_base + path` with no URL-guard call
   (`crates/plugins/src/openapi.rs:91-100,128-155`).
3. **Releases are unsigned and the updater is unconfigured**
   (`README.md:372,554-557`, `SECURITY.md:415-418`) — checksums prove
   integrity against the release page, not publisher identity.

Fix those, keep the repaired CLI-agent slice (DEF-01) verified, and publish a
task-success benchmark, and the positioning sentence from
`MARKET-COMPARISON-2026-11.md` §4 is defensible against every competitor
below:

> **RAVENBOT is the local-first agent operating system for work you can
> audit: structured offices, real approvals, signed evidence, and a team
> that shares the work without sharing a single credential.**

Until then the honest summary is the one in `COMPETITIVE-AUDIT-2026.md` §0:
strongest local execution substrate in its set, weakest product wrapper —
now narrowed to "strongest substrate, unproven outcomes, unsigned builds."

**Do not chase breadth.** No new channels, connectors, or consumer surface
outranks DEF-01…DEF-03, signing, and measurement in the next quarter.

---

## 2. Positioning vs each competitor

### 2.1 OpenCode V2 (anomalyco/opencode)

| | |
|---|---|
| **They lead** | Shared client/server service with OpenAPI + SDK; resource-pattern permissions with explicit deny policies; live models.dev catalog and subscription sign-in; MCP OAuth and CodeMode; TUI + ACP; session fork/export/step-undo; background compaction; prompt-cache warming; plugin transforms |
| **We lead** | Multi-agent offices/DAG with review gates; fail-closed sandbox (agent commands refuse without a backend); signed audit ledger + tenant isolation; daemon-owned 24/7 fleets; 5 native chat channels; 12 locales |
| **Adopt** | Resource-pattern permission rules (`deny > ask > allow`, persistent), fork≠fresh session semantics, step-undo, background compaction, prompt-cache warming, models.dev as the *general* catalog (today only the OpenCode Go slice is merged — `crates/models/src/discovery.rs:269-299,574-589`), MCP OAuth |
| **Avoid** | Electron shell and HTML-injection rendering (`OPENCODE-PARITY.md` §7); treating the shared service as a trust boundary replacement — our IPC role gate stays |
| **Verdict** | Best coding harness in the set; not an auditable team OS. Partner surface, not replacement |

### 2.2 Hermes Agent (NousResearch/hermes-agent)

| | |
|---|---|
| **They lead** | Approval tiers + hardline floor + approval mining; frozen-snapshot bounded `MEMORY`/`USER` + `session_search`; background review (cheap model, deferred on local GPU); skills curator + journey; profiles/import-agent; MoA (mixture-of-agents) council mode; terminal backend abstraction; ACP |
| **We lead** | Offices/DAG, sandbox⊥approvals separation, signed audit, tenant isolation, daemon, keychain secrets, snapshots/worktrees |
| **Adopt** | Approval tiers with a non-overridable hardline and mined approval history; frozen-snapshot bounded memory files split from `session_search`; cheap-model background review that defers under local-GPU load; skills curator; profiles + agent import; MoA council as an office node type; terminal-backend abstraction (our sandbox tiers are the seed) |
| **Avoid** | Nous Portal coupling and subscription defaults; serverless-first defaults that weaken local ownership; gateway sprawl (20+ channels ahead of proof) |
| **Verdict** | Strongest learning/approval loop in the set; personal-agent posture ("the OS is the only boundary") is explicitly weaker than our sandbox⊥approval split |

### 2.3 Grok Bot (closed) + Grok Build (`xai-org/grok-build`)

| | |
|---|---|
| **They lead** | Grok Bot: persistent cloud computer, "show it once" routines, Auto Review model, mobile approvals, enterprise controls. Grok Build: Rust TUI coding agent, Agent Dashboard attention surface, approval-card UX (once/always/deny with irreversible-action warnings), Vault (secrets never reach the model), demo→skill capture |
| **We lead** | Local ownership, tenant isolation, signed audit, BYO models, no cloud credential set |
| **Adopt** | Grok Build as an **external CLI engine** (`grok -p --output-format streaming-json`) behind the DEF-01 target state; dashboard-style attention surface; once/always/deny cards with irreversibility warnings; vault-never-to-model (already our posture — keep parity); demo→skill for desktop capture |
| **Avoid** | The shared-computer trust model: all of a user's bots share one computer and credential set, and xAI's own docs say bots are not a security boundary (`MARKET-COMPARISON-2026-11.md` §1) |
| **Verdict** | Grok Bot is the consumer/team bar, not the model. Grok Build is a component to integrate, not a product to clone |

### 2.4 MuseBot (`yincongcyincong/MuseBot`, Go IM bot)

| | |
|---|---|
| **They lead** | Channel/provider registries; primary→fallback model chain with a separate utility model; minimal plan-loop-summary agent loop |
| **We lead** | Everything structural: sandbox, approvals, audit, offices, daemon, breadth |
| **Adopt** | Registry patterns for channels and providers; primary→fallback + utility-model routing as a first-class config (we have governor/fallback mechanics — make the utility model explicit); minimal loop discipline (plan → act → summarize) as the default single-agent turn shape |
| **Avoid** | etcd-based fleet coordination; the `chmod 777` example configuration — never let convenience examples set the security posture |
| **Verdict** | A pattern source, not a competitor. Small surface, two ideas worth taking |

### 2.5 The converged 2026 field (Claude Code / Codex / Pi / Aider / Cline / OpenHands / Goose / Crush / Qwen)

Independent products have converged on the same architecture; RAVENBOT
should treat these as table stakes, not differentiators:

- **Event-sourced sessions** (append-only event log is the session; state is a projection)
- **Sandbox ⊥ approvals separation** — deterministic containment and human approval are different systems, neither substitutes for the other ✅ already our design
- **`deny > ask > allow` persistent rules**; hard **Plan mode** (read-only until approved)
- **Shadow-git checkpoints** separating *file* restore from *conversation* restore ✅ files shipped (`OPENCODE-PARITY.md` §5 snapshot/revert); conversation-step undo not yet
- **Worktree-per-agent** ✅ opt-in conversation worktrees shipped, fail-closed
- **Summary-returning subagents with model routing** (cheap model for fan-out, strong model for synthesis)
- **Fork ≠ fresh** (fork preserves lineage); **pluggable compaction**
- **Repo-map + LSP context** ✅ real stdio LSP shipped; repo-map (whole-tree symbol outline) partial
- **Layered rules** (user/project/agent precedence); **MCP + ACP + own RPC**; **headless parity** ✅ daemon/CLI share one binary; **hooks outside the model**; **trajectories/evals** as release gates ❌ not yet (DEF-10)

---

## 3. Feature matrix

Legend: **●** strong · **◐** partial · **○** absent/weak · **R** RAVENBOT column is this repo, verified 2026-12-05.

| Capability | RAVENBOT | OpenCode V2 | Hermes | Grok Bot / Build | MuseBot (Go) | Converged field |
|---|---|---|---|---|---|---|
| Always-on hosting | ◐ daemon on user's host; no hosted tier | ◐ local service | ◐ VPS/Hermes Cloud | ● cloud computer / local TUI | ○ host process | ● daemon + headless |
| Multi-agent structure | ● offices, DAG, review gates, claims | ◐ subagents | ◐ subagents, profiles, MoA | ◐ bot teams / single TUI agent | ○ single loop | ● summary subagents |
| Sandbox | ● fail-closed bwrap/Seatbelt/Docker | ◐ permission-gated | ○ OS is the boundary | ◐ microVM (shared) / ○ | ○ | ● sandbox⊥approvals |
| Approvals | ● ladder + audit ledger; tiers ○ | ● resource patterns + deny | ● tiers + hardline + mining | ● Auto Review + cards | ○ | ● deny>ask>allow |
| Audit / attribution | ● signed Ed25519 export; channel decisions ◐ (DEF-04) | ◐ session log | ◐ | ◐ action recording (enterprise) | ○ | ● event-sourced |
| Channels | ◐ 5 native (Slack/Discord/Telegram/WhatsApp/Teams) | ○ | ● 20+ | ◐ Slack/Teams/X/email | ● registry pattern | ◐ |
| MCP client / server | ● both; risk inference ○ (DEF-02) | ● + OAuth/CodeMode | ● | ◐ connectors | ○ | ● MCP+ACP+RPC |
| CLI-agent engines | ◐ opencode/claude/codex/pi/custom; repair in flight (DEF-01) | ● native | ◐ terminal backends | ● Build is the engine | ○ | ● headless parity |
| Models / subscriptions | ◐ BYO keys, 20 providers; subscription sign-in ○ | ● models.dev + sign-in | ● hundreds + local | ○ managed (Bot) | ◐ provider registry | ● routing + utility model |
| Memory | ● FTS5+vectors, provenance, benchmarked retrieval | ◐ session-scoped | ● frozen MEMORY/USER + session_search | ◐ cross-chat | ○ | ◐ |
| Learning / skills | ◐ reviewed run-trace + browser demo→skill; curator ○ | ◐ | ● autonomous skills + curator | ● show-it-once | ○ | ◐ |
| Sessions | ◐ share links, checkpoints; fork/step-undo ○ | ● fork/export/step-undo | ◐ search | ○ | ○ | ● fork≠fresh |
| File restore / worktrees | ● content-addressed snapshots + worktrees | ● VCS snapshots | ◐ | ○ | ○ | ● shadow-git |
| Compaction | ◐ synchronous handoff summary | ● background | ◐ | — | ○ | ● pluggable/background |
| Release trust | ○ unsigned, updater unconfigured (DEF-09) | ◐ | ◐ | ● managed | ○ | ● signed + auto-update |
| Task-success evidence | ○ no public benchmark (DEF-10) | ◐ | ◐ trajectories | ○ vendor examples | ○ | ◐ evals as gates |
| Localization / a11y | ● 12 locales, axe gates | ○ English-first | ○ English-first | ○ English-first | ○ | ○ |

Reading: RAVENBOT's row is strongest exactly where competitors are weakest
(sandbox, audit, structure, locales) and weakest where the table stakes
have moved (release trust, measured outcomes, subscriptions, session
operations). That is a fixable profile — none of the gaps require
surrendering the moat.

---

## 4. RAVENBOT moat (defend these; they are the strategy)

1. **Offices as infrastructure, not chat groups.** Roles, DAG with parallel
   nodes, review gates, durable work items, leases, human claims
   (`README.md` "Offices with real coordination"; `COMPETITIVE-AUDIT-2026.md` §2.1).
2. **Fail-closed sandbox ⊥ approvals.** No backend ⇒ no agent commands
   (`crates/sandbox/src/runner.rs:205,224`); approvals/audit enforced by the
   runtime, not a system prompt.
3. **Signed, attributable evidence.** Ed25519 audit export, per-run actor
   attribution (`run_actors`), tenant isolation suite
   (`docs/TENANT-ISOLATION.md`). Competitors have approvals; few have a
   verifiable local decision ledger.
4. **Daemon-owned 24/7 fleet with exclusive fleet lock** — window closed,
   logout survived (Linux linger), one scheduler per database
   (`SECURITY.md` "Background daemon").
5. **Local-first breadth without a subscription:** 135 MCP connectors,
   2,530-app OpenAPI directory, 1,497 skills, OS-keychain secrets with
   sealed fallback (`README.md` "Tools that reach the real world" — breadth
   is a moat only once DEF-02/DEF-03 make it safe).
6. **Snapshots + worktrees + goal loops** for long-running work that can be
   reverted per file and reviewed before apply (`OPENCODE-PARITY.md` §5).
7. **12 locales with placeholder parity and axe gates** — none of the
   compared products ship this breadth.

A moat is only a moat if it survives audit. DEF-02, DEF-03, and DEF-09 are
therefore moat-defense work, not hygiene.

---

## 5. Defect register

Severity: **P0** = falsifies a trust claim or blocks a public release ·
**P1** = correctness/trust gap users will hit · **P2** = hardening/hygiene.
Evidence spot-verified 2026-12-05 unless marked *given*.

| ID | Sev | Area | Evidence | Finding | Fix |
|---|---|---|---|---|---|
| DEF-01 | P0 | CLI-agent engines | `crates/runtime/src/lib.rs` `execute_cli_agent_run` (~7065+); `crates/core/src/bot.rs:73-165`; `docs/CLI-AGENTS.md`; `crates/runtime/tests/cli_agent.rs` | **Repaired 2026-12-05:** Grok Build kind added (`grok -p --output-format streaming-json`); spawns go through `SandboxRunner` (fail-closed unless `trusted_host`/Host tier), cwd confined to run roots, kill-switch+pause polled, heartbeat lease held, buffers bounded, `SSH_AUTH_SOCK` removed from default env, audit log (no env values) + estimated usage recorded, CLI bots excluded from the simple-conversation shortcut, corrupt `cli_config` fails loudly, env values blanked for non-owner reads/bundle export. Remaining: prompt still passed as argv for built-in adapters (visible in `/proc/<pid>/cmdline` to same-host users — use custom stdin/file adapters where secrecy matters); Claude/Codex argv defaults unchanged (text/plain exec); live-CLI smoke still pending in LIVE-CHECKS | Land target state: adapters for opencode/claude/codex/pi/**grok** with streaming-json where available; prompt via stdin/file not argv when the CLI allows; drop `SSH_AUTH_SOCK` from default env; per-adapter probe + live smoke in `docs/LIVE-CHECKS.md`. Re-audit on land |
| DEF-02 | P0 | MCP connector gating | `SECURITY.md:288-289` | **Repaired 2026-12-05:** risk now derives solely from server annotations (`readOnlyHint`/`destructiveHint`, captured at discovery for stdio+HTTP); unannotated/synthesized tools default High regardless of name; name prefixes survive only as display hints; `mcp-serve` advertises derived annotations downstream. Residual: annotations remain server claims — distrusting explicit `readOnlyHint` is a separate design decision. | Declared per-tool risk/scope manifest at connect time; unknown ⇒ High; write-capable classification from server metadata + stored, reviewable proposal — never the name alone |
| DEF-03 | P0 | OpenAPI plugins | `crates/plugins/src/openapi.rs:91-100,128-155` | **Repaired 2026-12-05:** execution now checks `ctx.ensure_network_allowed`, uses the pinned/validated HTTP client (DNS pin, redirect revalidation), percent-encodes path params + refuses dot-segments, and declares only the spec host instead of `*`. | Wire the `ravenbot-core` URL guard + per-agent network grants into execution; pin allowed hosts from spec `servers[]`; revalidate redirects; per-operation scopes |
| DEF-04 | P1 | Channel approvals | `src-tauri/src/chat_commands.rs:35-72` | **Repaired 2026-12-05:** platform sender id/name threaded through card callbacks + text approve/deny in all 5 adapters (Telegram/Slack/Discord/WhatsApp/Teams), persisted as `decided_by` (migration 088) and recorded in the audit decision entry; WhatsApp buttons flow via the text path. | Thread platform sender id/name through `decide_approval`; persist as `decided_by`; include in `ApprovalDecision` audit row |
| DEF-05 | P2 | Channel pairing | `src-tauri/src/telegram.rs:179-185` (pattern in all 5 adapters); `src-tauri/src/chat_throttle.rs:65` | **Repaired 2026-12-05:** shared pairing throttle (5/min per conversation, 30/min global, mirroring remote) wired into all adapters' pair paths before DB consume; DB `failed_attempts` counter burns a code after 5 misses (migration 088). In-memory limiter resets on restart (documented). | Per-code attempt counter → invalidate after N failures; mirror remote limits in all adapters |
| DEF-06 | P1 | Scheduler | `crates/scheduler/src/scheduler.rs:16-26,87-104`; `crates/scheduler/src/routine.rs:235-260` | **Repaired 2026-12-05:** semaphore-enforced `max_concurrent` + wired `routine_timeout_secs`; 24h catch-up window coalescing missed minutes into one run; `mark_executed` only after completion with in-memory same-minute refire suppression. Failure state is not persisted (no column) — a failed slot retries once after restart. | Enforce semaphore; catch-up window with explicit policy (run once, skip, or coalesce); surface missed runs in UI/audit |
| DEF-07 | P1 | Workflow wiring duplication | `src-tauri/src/lib.rs:26775-26974` vs `src-tauri/src/daemon.rs:131-160` | **Repaired 2026-12-05:** shared `build_scheduler` / `routine_executor` / `install_routine_executor` / `make_workflow_trigger` helpers in `src-tauri/src/lib.rs` used by both hosts; only sink transports + `HostEvents` differ (documented). Fleet-lock/startup order unchanged. | Extract one `wire_fleet(...)` used by both entry points; keep the fleet lock as the single-instance guarantee |
| DEF-08 | P2 | Dead code | `Cargo.toml:3-20`; `crates/ipc/src/lib.rs` | **Crate removed 2026-12-05** (zero dependents verified; stale `src-tauri/Cargo.lock` also removed). **Orphan-command deletion landed 2026-12-05:** 30 commands + `set_api_key`/`list_workspace_grants` wrappers removed with access-list scrub after per-command re-verification (dynamic-invoke audit saved `pause_thread_goal`/`cancel_thread_goal`, called via template literal in ThreadView). | Reachability pass: every crate/command has a caller or a deletion; gate in CI (`cargo udeps`-style check or manifest test) |
| DEF-09 | P0 | Releases | `README.md:372,554-557`; `SECURITY.md:415-418`; `docs/RELEASE.md:17,90` | Artifacts unsigned (no notarization/Authenticode); Tauri updater unconfigured. Checksums+SBOM ship but prove integrity, not identity | Configure signing secrets + updater (N-1→N, rollback test); publish verification keys; Gatekeeper/SmartScreen-clean acceptance |
| DEF-10 | P1 | Evidence | `docs/MARKET-COMPARISON-2026-11.md:46,125,183-186`; `docs/COMPETITIVE-AUDIT-2026.md:514,573` | No published task-success benchmark. 1,325 Rust + 1,183 frontend tests prove plumbing; agent evals are 5 deterministic plumbing tasks (`crates/runtime/tests/agent_evals.rs`) | 20 real office tasks × 3 seeds (success/cost/latency/interventions), CI regression gate, signed run logs — target ≥80% |
| DEF-11 | P2 | Quality gates | `.github/workflows/` (no match for llvm-cov/tarpaulin/codecov, grep 2026-12-05) | **Repaired 2026-12-05 (informational):** CI `coverage` job (`cargo llvm-cov --workspace --summary-only`, lcov artifact, continue-on-error) + `make coverage` + `docs/COVERAGE.md` with ratchet plan. First CI execution pending — treat as unproven until artifact appears. | Publish coverage per crate (llvm-cov in CI, informational first, gate on new code) |
| DEF-12 | P1 | Windows parity | `crates/sandbox/src/runner.rs:205,224,1272`; `README.md:548-553` | Windows has **no sandbox backend** — agent shell fails closed (safe, but `shell_exec` is absent on a shipped platform); macOS Seatbelt awaits real-machine validation | Windows AppContainer/job-object backend (or documented Docker-only path); macOS live-validation job sign-off |
| DEF-13 | P2 | Doc drift | `SECURITY.md:27-32` vs `README.md:324-326`; `README.md:19` vs `:70-74` | SECURITY.md still describes plaintext-DB secret fallback while README describes XChaCha20-sealed fallback (`COMPETITIVE-AUDIT-2026.md:312-317` says sealed+marker; reconcile which is true); README badge says 6 locales, text says 12 | Single-source the secrets story in SECURITY.md; fix badge; add docs-consistency grep to CI |

---

## 6. Prioritized roadmap

Effort: **S** days · **M** 2–5 weeks · **L** 6–12 weeks (one engineer unless noted).
Market table-stakes from `MARKET-COMPARISON-2026-11.md` §5 (one-command VPS
deploy, mobile approval push, shared-host relay) carry over unchanged —
listed in P0/P1 where they belong, detailed there.

### P0 — release gate: make the trust claims true (next release)

| Item | Closes | Effort |
|---|---|---|
| CLI-agent target state landed + re-audited (incl. Grok Build streaming-json adapter, no prompt-in-argv, no `SSH_AUTH_SOCK`) | DEF-01 | M |
| MCP declared-risk gating; unknown tools default High | DEF-02 | L |
| OpenAPI execution behind shared URL guard + pinned hosts + per-op scopes | DEF-03 | S–M |
| Signed installers (notarization + Authenticode) and configured updater with rollback test | DEF-09 | M + cert lead time |
| Task-success benchmark v1 published (20 tasks, reproducible, CI-gated) | DEF-10 | M |
| One-command always-on deploy + mobile approval push (carried from MARKET §5 P0) | reach | L |

### P1 — differentiation on proven safety (following quarter)

| Item | Source | Effort |
|---|---|---|
| Resource-pattern permissions with persistent deny rules; hard Plan mode | OpenCode / converged | M–L — **rules MVP landed 2026-12-05** (`PermissionRule` in bot config, deny-first evaluation in the native tool gate; hard checks unoverridable, Allow cannot silence autonomous-critical). Remaining: CLI Ask parking follow-up (Plan mode + settings UI editor + CLI-engine Deny gating landed 2026-12-05) |
| Approval tiers + hardline floor + approval mining | Hermes | M |
| Frozen-snapshot bounded MEMORY/USER + `session_search` over event log | Hermes | M |
| Background review (cheap model; defer on local GPU) + skills curator | Hermes | M |
| Session fork (lineage-preserving), export, step-undo (conversation vs files) | OpenCode / converged | M — **fork + sanitized export/import landed 2026-12-05** (migration 089 lineage, `fork_thread`/`export_thread`/`import_thread`, UI in both thread menus); step-undo landed 2026-12-05 (`rewind_thread`: files newest-first with conflict abort before truncation, then message/run/pending-item removal in one transaction; owner-only) |
| Scheduler concurrency + catch-up/misfire policy; single fleet wiring for desktop+daemon | DEF-06/07 | S–M |
| Channel approval actor attribution; channel pairing attempt limits | DEF-04/05 | S |
| Windows sandbox backend; macOS Seatbelt real-machine sign-off | DEF-12 | L |
| Models.dev general catalog + subscription sign-in (official adapters only) | OpenCode | M |
| Profiles + import-agent | Hermes | M |
| Shared-host relay (carried from MARKET §5 P0) | team reach | L |

### P2 — breadth with proof (after P1 gates pass)

| Item | Source | Effort |
|---|---|---|
| MoA council mode as an office node type | Hermes | M |
| Terminal backend abstraction over sandbox tiers | Hermes | M |
| ACP surface alongside MCP; MCP OAuth + CodeMode-style tool composition | OpenCode/Hermes | L |
| Background compaction + prompt-cache warming | OpenCode | M |
| Agent Dashboard attention surface; once/always/deny approval cards with irreversibility warnings | Grok Build | M |
| Desktop demo→skill capture (browser half shipped) | Grok Build/Grok Bot | L |
| Channel/provider registries + explicit utility-model routing, minimal plan-loop-summary default turn | MuseBot | S–M |
| Coverage published in CI; dead crate/command removal with reachability gate | DEF-08/11 | S |
| Doc-drift fixes (SECURITY secrets story, locale badge) | DEF-13 | S |
| Independent action reviewer model over deterministic policy (never model-only) | MARKET §5 P1.7 | M |

Sequencing rule (unchanged): **trust and correctness before reach; reach
before team; team before marketplace scale** (`COMPETITIVE-AUDIT-2026.md` §7).

---

## 7. Explicitly not copying

1. **Shared-computer trust model** (Grok Bot/Muse): one computer and
   credential set for all bots/agents. Our per-agent sandbox and tenant
   isolation are the better design; do not regress them to match.
2. **Nous Portal coupling, serverless-first defaults, gateway sprawl**
   (Hermes): adopt Hermes' approval/memory/curator *mechanisms*, not its
   account or hosting gravity.
3. **etcd fleet coordination and `chmod 777` examples** (MuseBot):
   convenience configuration must never become the security posture.
4. **Electron shell and HTML-injection rendering** (OpenCode): keep Tauri +
   token renderer; copy its typography/block semantics only
   (`OPENCODE-PARITY.md` §7).
5. **Cloud-only architecture, closed model lock-in, marketplace-by-count**
   (Grok Bot/Muse/OpenBot): compete on trust, local artifacts, and
   infrastructure (`COMPETITIVE-AUDIT-2026.md` §5).
6. **One-trust-domain gateway defaults** (OpenClaw: sandbox/approvals off by
   default): configurability is not a safety story.
7. **Model-only approval** (any "Auto Review" without a deterministic
   floor beneath it): a second model may advise; policy still decides.
8. **Consumer commerce breadth before spend controls are proven** —
   owner-approved requests with human checkout only (`docs/COMMERCE.md`).
9. **More connector/channel/avatar counts before DEF-01…DEF-03 and the
   benchmark land** (`MARKET-COMPARISON-2026-11.md` §5 "Do not build now").

---

## 8. Verification checklist

Re-run on every P0 item before claiming it closed. **TBD** = not yet
verified at audit time.

**Correctness / security (grep + tests)**

- [ ] `grep -rn "inferred from tool names" SECURITY.md crates/` → no hits; MCP connect stores declared risk; unknown tool executes only as High (`cargo test --workspace -p ravenbot-mcp`)
- [ ] OpenAPI `execute` calls the shared URL guard; metadata/link-local/credentialed URLs refused by test; allowed hosts pinned from spec
- [ ] Channel approval: `decide_approval` persists sender as `decided_by`; audit row shows platform + sender (`src-tauri/src/chat_commands.rs`)
- [ ] Channel pairing: N failed attempts invalidate the code, per adapter (extend `crates/remote` limits pattern)
- [ ] Scheduler: missed-minute catch-up test passes; `max_concurrent` enforced under load test
- [ ] Windows contract test `windows_fails_closed_without_a_sandbox_backend` still pins behavior until a backend lands (`crates/sandbox/src/runner.rs:1272`)

**CLI agents (DEF-01 re-audit — repaired 2026-12-05, see DEF-01 row)**

- [ ] `cargo test -p ravenbot-runtime --test cli_agent` green; adapters: opencode, claude (streaming-json), codex (`--json`), pi, grok (`-p --output-format streaming-json`)
- [ ] No prompt in child argv (`/proc/<pid>/cmdline` clean); `SSH_AUTH_SOCK` absent from non-trusted env
- [ ] Live probe per adapter documented in `docs/LIVE-CHECKS.md`

**Release / evidence**

- [ ] `sha256sum -c SHA256SUMS.txt` + signature verification against published keys; Gatekeeper/SmartScreen clean; updater N-1→N and rollback exercised
- [ ] Benchmark: 20 tasks × 3 seeds published with success/cost/latency/interventions; CI fails on regression
- [ ] Coverage artifact published per crate (DEF-11)

**Regression gates (repo-standard)**

- [ ] `cargo fmt --all && cargo clippy --workspace --all-targets && cargo test --workspace`
- [ ] `npm run check && npm test && npm run test:visual`
- [ ] `cargo audit` / `cargo-deny` clean per `deny.toml`

---

## 9. Sources

- `docs/MARKET-COMPARISON-2026-11.md` — market snapshot, table stakes, "do not build now"
- `docs/COMPETITIVE-AUDIT-2026.md` — code audit, wedges, epics E0–E17, metrics
- `docs/OPENCODE-PARITY.md` — harness/renderer parity, what not to copy
- `docs/CLI-AGENTS.md` — adapter surface as documented (see DEF-01)
- `README.md`, `SECURITY.md` — shipped-state claims (see DEF-13 for drift)
- Competitor positions per the audit conclusions supplied for this synthesis
  (OpenCode V2, Hermes, Grok Bot/Build, MuseBot-Go, converged 2026 field);
  vendor docs change fast — re-check any claim carrying a purchasing or
  security decision, per `MARKET-COMPARISON-2026-11.md` §7.
