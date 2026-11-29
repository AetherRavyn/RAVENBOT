# OpenBot UI and user-friendliness gap analysis

Reviewed from the `nightly-labs/openbot` source at commit
`d9510240d13e012a02c38c80f9d99cd6aa08ce60` (2026-11-04, OpenBot 0.61.0).
OpenBot is PolyForm Noncommercial, so this is a product comparison; no code was
copied.

This file focuses on **what a user feels**: navigation, search, first run, task
visibility, usage, and command discovery. Architecture differences and
provider-native sessions stay in [openbot-gap-analysis.md](openbot-gap-analysis.md).

## Where RAVENBOT is already strong

| Surface | RAVENBOT today |
|---|---|
| Chat | Streaming, reasoning panel, tool rows, turn trace, context meter, compaction, queued office turns, reactions, replies, in-thread search |
| Offices | AI-designed teams, DAG execution, shared board, shared memory, autonomous runs, office queue |
| Tools | 2,530-app OpenAPI directory, real credentials, MCP catalog, local skill library and marketplace |
| Workspace | Projects, team channels, browser dock with take-over, runs, routines |
| Navigation | Rail + sidebar, pinned/hidden agents, waiting-on-you filter, unread counts, drag reorder |
| Safety | Kill switch, budgets, approval cards, sandbox tiers, audit log |
| Accessibility | Focus handling, reduced motion, twelve locales, type-scale and component-style gates |

## Implemented in this pass

These were the highest-impact day-to-day gaps.

### Global search (⌘K)

A real search overlay across **agents, offices, messages, settings, and
actions**, not just a bot switcher.

- Tabs for All / Agents / Offices / Messages / Settings.
- Message content search with a 220 ms debounce, loading/error/retry states, and
  match highlighting.
- Selecting a message selects its agent, loads the thread, and reveals the exact
  message. A pending hand-off covers the race where the conversation is still
  mounting.
- Selecting a setting opens that Settings page directly.
- Quick actions for new chat, new agent, offices, projects, connectors,
  routines, plugins, skills, browser, and settings.
- Full keyboard navigation, `Enter` to run, `Esc` to dismiss, and a visible
  sidebar search button so the feature is not shortcut-only.

### Searchable settings navigation

The settings sidebar now has its own search field. Typing “theme”, “budget”,
“providers”, “usage”, “runs”, etc. filters the nav immediately, with a clear
empty state.

### Usage and spend

A new **Usage** page in Settings reads the run ledger, not a client estimate:

- 7-day, 30-day, and all-time windows.
- Total cost, tokens, runs, and success rate.
- Per-agent breakdown with a relative cost bar, failure count, and agent
  identity.
- Loading, empty, error, and retry states.

### Message search context

`search_messages` now returns the owning `bot_id` alongside the thread and
message, so a global result can open the right conversation rather than only the
right thread title.

## Remaining gaps, in priority order

### P0 — Unified tasks inbox — shipped

OpenBot has a first-class Tasks page with a cross-agent list, task ownership,
approvals, undoable starts, and task conversations. RAVENBOT now has a **Tasks**
rail destination backed by the durable `agent_tasks` ledger: target, owner and
human-actor identity, filtered states (active/failed/finished), the result or
error, Open to the task thread, cooperative Cancel, a failed-task badge, and
live refresh from `agent-task-changed`. Approvals, questions, office queues and
budget alerts stay in the separate **Inbox** surface because they need a
decision; tasks are work an agent already owns.

**User pain solved:** queued and delegated work no longer exists only as an
event the owner agent can wait for; a person can see it across every agent.

**Task starts and templates — shipped.** Owners and operators can start durable
work from **New task**, choosing an agent and either a blank brief or one of four
localized templates (Code review, Research brief, Release check, Support
triage). Templates only prefill editable fields. Creation is atomic and
idempotent, uses Review by default, snapshots the workspace, and gives the
confirmation toast an eight-second queued-start **Undo**. Undo is account/workspace
bound and preserves the cancelled row/thread as history; if the scheduler already
claimed the task, the UI says so rather than pretending no work happened.

### P0 — First-run flow that finishes the job — shipped

RAVENBOT’s onboarding is now a full-screen, resumable sequence rather than a
small modal: **Language → Provider → Default agent → First office**. It
remembers the language, detects Ollama and configured providers, lets the person
choose a real provider/model, creates The Raven, and opens the real office
creator. Existing setup is skipped step by step; closing the flow leaves the Home
checklist in place. Opening Settings from the provider step hides the flow and
resumes it when Settings closes.

Provider readiness is exact: a local model does not rescue an agent configured
for a missing cloud key, and a cloud key does not rescue an agent pointed at a
stopped Ollama. No sign-in or remote account is faked; local accounts remain the
existing optional workspace-sharing path.

### P1 — Agent templates — shipped

OpenBot ships agent templates and a marketplace for complete teammates.
RAVENBOT’s marketplace is skills-first; creating a new agent started from a blank
name and description.

**User pain solved:** the create-agent dialog now starts from four real roles:
**Billing & Ledger**, **Research Scout**, **Support Triage**, and **Release
Engineer**. A template prefills the editable name, description, specialty,
system prompt, a bounded list of built-in tools, and a first composer prompt.
Creating it inserts a normal `bots` row with the real config and skills; the
prompt stays in the draft store until the person sends it. Connectors are still
assigned separately, and nothing is downloaded or installed by a template.

### P1 — Sidebar organization — shipped

OpenBot groups **Pinned**, **Waiting**, custom sections, and hidden chats, with
drag support across groups. RAVENBOT sorted pinned agents first, offered a
waiting filter, and had a hidden toggle, but the groups were not visually
separated.

**User pain solved:** with more than a handful of agents, the list is no longer
a flat scroll. Pinned, Waiting on you, custom sections, Hidden and Agents are
separate headings with counts; each group collapses and remembers its state; a
search temporarily expands collapsed groups so a match is never hidden. Owners
and operators can create, rename and delete named sections, then drag agents
across rows/headings with atomic membership and order persistence. Custom member
order is independent of office roster order. A keyboard **Move to section** dialog
matches pointer drag, viewers cannot organize, and Waiting remains derived rather
than becoming a fake manual assignment.

### P1 — Keyboard shortcut help — shipped

OpenBot exposes shortcut hints in context. RAVENBOT registered useful shortcuts
(⌘K, ⌘N, ⌘B, ⌘,, ⌘⇧B, Alt+↑/↓) but had no cheat sheet.

**User pain solved:** the palette now offers **Keyboard shortcuts**, and
`Shift+?` opens the same sheet outside a text field. It is grouped by
Navigation / Chat / Workspace and lists only implemented bindings, with the
platform modifier glyph.

### P2 — Attention inbox — shipped

The rail shows working and attention counts, and the **Inbox** is the list of
pending approvals, questions, office queue rows and budget alerts behind those
badges, with a jump to the owning office or thread.

### P2 — Files and projects in global search — shipped

OpenBot searches files as well as messages and routines. The RAVENBOT palette
covered messages, settings, agents, and offices, but not project files.

**User pain solved:** the palette now has a **Files** tab and file results in
All. A name/path-only backend search reads only configured office/agent roots,
skips hidden/generated directories and symlinks, never reads file contents, and
reports when a depth/entry/root budget truncates the scan. Results carry the
project and exact root-relative path; opening one mounts Projects when necessary
and opens that file in the real viewer/editor. A pending open survives the view
mount, and unsaved edits still use the existing discard/save guard.

### P2 — What’s new and recovery surfaces — shipped

OpenBot shows release notes and provider recovery guidance. RAVENBOT had
diagnostics and error toasts, but no “what changed in this build” surface.

**User pain solved:** Settings → About and the command palette now open a local
**What's New** overlay parsed from the repository changelog. Provider auth
errors in the transcript render a recovery card that names the provider and
opens its exact API-key row; local providers open Local AI. Other model errors
keep the general model-settings path. No remote release feed is involved.

### P3 — UI quality gates — shipped

RAVENBOT already enforced the 11 px type floor, component-style boundaries, and
i18n key parity. It now also has browser visual regression and a raw-colour
growth gate.

**Shipped**

- Playwright snapshots for the theme palette, provider settings, agent chat,
  office workspace, New task composer and custom sidebar sections, rendered
  against the real app with deterministic Tauri fixtures. Animations and carets
  are disabled and the viewport is fixed.
- `scripts/check-ui-foundation.mjs` baselines existing raw hex, Tailwind palette
  and CSS colour literals per file. New literals or increased counts fail the
  gate; semantic tokens are the only forward path.
- CI installs Chromium and runs `bun run test:visual`; local updates use
  `bun run test:visual:update`.

### P1 — Provider-native grounding — shipped

Research answers no longer depend on a search tool happening to return a URL.
Native provider citations now flow through the same source chips used by
tool-harvested evidence in 1:1 chat and office lanes.

- A shared bounded `Source` model validates HTTP(S) URLs, rejects credentials
  and metadata/link-local targets, caps text and source counts, canonicalizes
  duplicates, and preserves optional provider provenance.
- OpenAI/OpenRouter annotations, Perplexity and xAI search metadata, and
  Anthropic web-search citations are parsed from streaming and non-streaming
  responses. Gemini grounding chunks are also accepted when a compatible
  gateway includes them in an otherwise supported completion envelope.
  Malformed entries are skipped without losing an otherwise valid answer.
- Provider citations stay ahead of tool sources in the final ten-source
  snapshot. Duplicate tool results enrich a provider citation rather than
  creating a second chip.
- Live `sources` events now carry `bot_id` and the complete current snapshot,
  fixing office-lane attribution and keeping live numbering identical to the
  persisted message.
- Citations survive tool rounds, pause/resume checkpoints, and interrupted
  streams. The frontend normalizes persisted IPC data and revalidates URLs
  immediately before opening them.
- Chat and office visual fixtures now include native citations, tool evidence,
  and a fragment duplicate so the merged result is covered by snapshots.

This slice parses grounding metadata; it does **not** automatically enable a
provider's hosted search, invent a search capability, or treat a provider URL
as proof that the page supports a claim.

### P1 — Explicit hosted search and inline citations — shipped

RAVENBOT now has an explicit-off hosted-search policy per agent and per
run/task. OpenRouter uses the current `openrouter:web_search` server tool,
pinned to Exa so the fixed per-request and run-wide caps are enforceable.
Always-on search routes are rejected because they cannot honor search-off.
Local search skills are suppressed while hosted search is active. Other
providers remain visibly unsupported until their current protocol/replay
adapters exist. Owners control the shared agent default and bundle imports;
operators may opt a run/task in; viewers cannot start runs at the IPC boundary.

Provider citations now carry bounded inline anchors rendered as accessible
endpoint buttons in 1:1 chat and office lanes. Anchors resolve only against the
final validated source list, survive persistence, and are copied into office
group messages only when the node text is identical. The implementation and
provider matrix are documented in [HOSTED-SEARCH-SPEC.md](HOSTED-SEARCH-SPEC.md).

## Next candidate

Release preparation is complete for `0.3.0`: manifests and changelog are
parity-checked, HTTP user agents and the SBOM derive their version from package
metadata, the Linux raw binary and AppImage were built, checksums verified, and
both passed a 20-second Wayland smoke run. The release workflow now pins the
AppImage runtime by SHA-256.

Remaining work needs approval or platform access: publish the signed tag and
full CI matrix, then exercise live microphone/voice, real IdP SSO/SCIM,
external messaging, and Wayland/macOS island behavior. Live OpenRouter
hosted-search acceptance with real credentials is also still required.

## Verification

- Rust workspace: 1,371 passed, 0 failed, 17 ignored across the current suite.
- Frontend: 1,221 passed across 181 files.
- Locale parity: 3,223 keys in each of the twelve dictionaries.
- Visual regression: 6 Playwright snapshots passed on Chromium.
- `svelte-check`: 0 errors, 0 warnings.
- Clippy: completed with only the existing Rust 1.100 report-only warnings.
- Production build: clean.
- Release prep: `0.3.0` Linux raw binary and AppImage built; SHA-256 and SBOM
  verified; both passed a 20-second Wayland smoke run. The AppImage runtime is
  pinned to checksum-verified `20251108`.
