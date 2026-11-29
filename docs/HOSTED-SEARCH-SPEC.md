# Explicit Hosted Web Search — Technical Spec

Status: Implemented
Owner: RAVENBOT
Last updated: 2026-11-29

## 1. Problem

RAVENBOT now preserves provider-native citations, but it does not deliberately
activate provider-hosted search. Users cannot opt into current web grounding per
agent or per run, and the provider landscape has changed: OpenRouter's web plugin
is deprecated, xAI's old `search_parameters` field has been removed, and OpenAI's
general hosted-search controls require the Responses API.

This creates two opposite risks: silently enabling a billed provider feature, or
advertising search support that the selected provider/model cannot actually use.

**Why now:** provider-native grounding shipped in `0035804`; activation is the
next bounded gap and must be explicit, cost-aware, and honest about capability.

## 2. Goal

A user can explicitly enable bounded hosted web search for a supported agent or
run, see that search may add provider charges, and receive prominent clickable
inline citations that resolve to the same validated source list as today's chips.

## 3. Non-goals

- No automatic search enablement and no hidden provider defaults.
- No paywall, billing/card flow, subscription bridge, or RAVENBOT-hosted search.
- No X/social search, image search, location personalization, academic/SEC
  source modes, or user-configurable domain filters in this slice.
- No general Responses API adapter or OpenAI Responses migration in this slice.
- No Anthropic hosted search until encrypted server-block replay, `pause_turn`,
  and mixed client/server tool continuation are implemented losslessly.
- No claim that a provider citation proves the source supports a claim.
- No retrieval of private workspace content by a provider-hosted search tool.
- No new mobile, VPS, remote theme, or external messaging surface.

## 4. Scope

### In scope

- A serializable `hosted_web_search: bool` policy with an explicit default of
  **off**, plus fixed provider-safe caps.
- A per-bot default and a per-run/task boolean override persisted before the
  first model call.
- Provider/model capability reporting before a run starts.
- Current OpenRouter request wiring with fixed hard limits on searches, results,
  and context size. Domain-filter UI is deliberately deferred.
- A shared inline-citation representation persisted with assistant messages.
- Inline citation rendering in 1:1 chat and office lanes, plus the existing
  footer source chips.
- Structured source/anchor transfer into real office group-thread messages;
  anchors are copied only when the node text is byte-for-byte identical.
- Focused Rust/frontend tests, twelve-locale parity, visual coverage, docs, and
  the normal full release gates.

### Provider matrix

| Provider | Support in this slice | Activation path | Limits/controls |
|---|---|---|---|
| OpenRouter | Supported except always-on search routes | `openrouter:web_search` Chat Completions server tool, pinned to Exa | Fixed 2 search steps/request, 5 results/search, 5 total results, low context |
| Anthropic | Unsupported | Requires lossless encrypted block replay and `pause_turn` handling | UI explains the missing adapter |
| OpenAI | Unsupported | General models need Responses; `gpt-5-search-api` has uncertain mixed-tool behavior | UI explains the missing adapter |
| Perplexity | Unsupported | Legacy Sonar Chat ended; current Agent API needs Responses | UI explains the missing adapter |
| xAI | Unsupported | Removed Chat `search_parameters`; current search needs Responses | UI explains the missing adapter |
| Gemini/custom/other | Unsupported | No inferred capability | UI explains the limitation |

The final matrix must match the implementation and tests; unsupported rows must
never render an enabled control.

## 5. User stories and acceptance criteria

### Story 1 — explicit agent default

As an owner, I can enable hosted search for an agent, so that its runs
use current web sources only after I opt in.

- [x] Given the default configuration, when no policy is set, then no hosted
  search request field/tool is added and the UI says search is off.
- [x] Given a supported provider/model, when I enable search, then I see a cost
  warning and bounded controls before saving.
- [x] Given an unsupported provider/model, when I open the control, then the UI
  explains why it is unavailable and does not pretend it can be enabled.
- [x] Given a viewer, when they open bot settings, then they cannot change the
  workspace-shared policy.
- [x] Given an operator saving an unrelated bot edit, when the owner's default
  changed meanwhile, then the stale save is rejected instead of overwriting it.

### Story 2 — per-run control

As a task creator, I can override the agent default for one run, so that a
research task can search without changing the agent's future behavior.

- [x] Given an agent default, when a run override is present, then the override
  wins and is snapshotted with the run/task.
- [x] Given no override, when a run starts, then the agent default at creation
  time is used.
- [x] Given a queued task whose agent config later changes, when it starts, then
  it still uses its creation-time search policy.

### Story 3 — bounded provider request

As a user, I can cap hosted search, so that one run cannot search indefinitely or
retrieve an unbounded amount of web content.

- [x] Each request is capped at two server-tool steps, five results per search,
  five total results, and low search context.
- [x] A run is capped at four hosted searches across all model rounds; missing
  usage accounting consumes the request cap conservatively. The reduced allowance
  is checkpointed before client tools run and restored on pause/crash resume; a
  checkpoint write failure stops the run before any client tool executes.
- [x] Unsupported controls/providers are omitted or rejected rather than sent as
  guessed fields.
- [x] OpenRouter `web_search_requests` and `server_tool_cost` are retained when
  returned; search cost is recorded once without inventing a dollar amount.

### Story 4 — inline citations

As a reader, I can click a citation at the claim it supports, so that I do not
have to infer which footer source belongs to which statement.

- [x] Given valid provider offsets, when an answer renders, then a prominent
  clickable marker appears over the cited span.
- [x] Given malformed, stale, or out-of-range metadata, when an answer renders,
  then the marker is omitted and the footer chips still render.
- [x] Given a source URL that fails validation, when a marker is clicked, then
  the opener is not invoked.
- [x] Given source deduplication or the ten-source cap, when anchors are decoded,
  then indexes are remapped to the final visible source list or the anchor is
  dropped.
- [x] The same persisted representation renders in 1:1 chat and office lanes,
  and real office persistence copies it rather than relying on mocked fixtures.

## 6. Technical requirements

- **Data model:** `BotConfig.hosted_web_search: bool` defaults to false and is
  omitted when false for signed-bundle compatibility. `Run` and `AgentTask` gain
  nullable boolean snapshots; migration `086` backfills legacy rows to false.
  `MessageContent::Text` gains an optional bounded `citation_anchors` list. Each
  anchor carries a zero-based `source_index` plus half-open `start`/`end` UTF-16
  code-unit offsets into the final persisted Markdown source. Anchors never
  carry URLs, titles, HTML, or raw provider payloads.
- **API/interface:** additive `ModelCallOptions` and default
  `complete_with_options` / `complete_stream_with_options` trait methods keep
  existing provider signatures intact. The runtime resolves the boolean once,
  skips unsupported providers only until a supported provider is attempted, and
  fails closed after a supported provider fails rather than using an unsupported
  fallback that would silently return an ungrounded answer.
- **Behaviour:** provider citations remain ahead of tool sources. Inline anchors
  resolve only against the final validated source snapshot. Search metadata is
  untrusted and never recursively harvested.
- **Configuration:** per-bot default in existing bot config JSON; per-run
  override in new durable run/task columns. Migration `086` is required for the
  run/task snapshots. Owners control the bot default and bundle imports;
  operators may opt a run or task in; viewers cannot start runs. Agent-created
  subtasks inherit the parent policy.
- **Dependencies:** current official provider docs for OpenRouter server tools,
  Anthropic web search, OpenAI Chat Completions search models, Perplexity Sonar,
  and xAI tool APIs.

## 7. Design approach

Use one shared boolean from UI → durable config/run snapshot → model-call
options. OpenRouter is the only supported adapter in this slice and receives a
fixed bounded server-tool configuration. The engine is pinned to **Exa** because
OpenRouter's `auto`/native paths ignore `max_uses`, `max_results`, and context
caps on several providers. Always-on OpenRouter routes are rejected outright:
omitting the server tool cannot turn off Perplexity, search-only, `:online`, or
automatic-router search. The local `web_search` and
`tavily_search` tools are suppressed while hosted search is active so the model
cannot accidentally invoke both. Utility calls remain search-off.

Inline markers are endpoint buttons placed after the cited span, not HTML
wrappers. The existing token-tree renderer already tracks Markdown-source
offsets, so markers can split safe text runs without rewriting source or using
`{@html}`. Endpoints inside code, raw HTML, math, links, or other unmappable
branches are omitted conservatively.

Anthropic requires exact replay of server-tool blocks, including encrypted
content. If that cannot be made lossless in this slice, Anthropic search stays
disabled rather than dropping required blocks.

## 8. Edge cases and failure modes

| Situation | Behaviour |
|---|---|
| Policy off | No hosted-search tool/field is added; providers with always-on search must be explicitly disabled or reported unsupported |
| Always-on OpenRouter route (`perplexity/*`, search-only models, `:online`, `openrouter/auto`) | Rejected before any request; UI disables the control because search-off cannot be guaranteed |
| Unsupported provider/model | Control disabled with a concrete reason; run does not claim search was used |
| Provider rejects search configuration | Surface a model/provider error; do not silently retry with broader domains or higher limits |
| Search hits max uses/results | Provider enforces the cap; answer may proceed without more search |
| Search returns no sources | Answer renders without inline markers or footer citations |
| Anthropic `pause_turn` | Unsupported in this slice; no Anthropic search tool is sent |
| Mixed Anthropic server/client tools | Unsupported in this slice; no Anthropic search tool is sent |
| OpenRouter mixed hosted/client tools | Contract-test assistant replay; if search context cannot be preserved, fail rather than silently dropping it |
| Citation offset invalid | Drop the anchor, keep the source chip |
| Source URL unsafe | Drop the source/anchor and never call the opener |
| Fallback provider lacks search | Fail closed with the original provider error; never silently return an ungrounded fallback |
| New model round emits `clear` | Clear live inline anchors but retain run-wide footer sources |
| Office text is transformed or concatenated | Drop anchors unless offsets are explicitly remapped |
| Queued task config changes | Creation-time policy snapshot wins |

## 9. Success metrics

- Hosted-search activation: **0 implicit activations**; every enabled request has
  an explicit persisted policy.
- Citation usability: valid provider citations render as clickable inline markers
  in both chat surfaces; malformed metadata never crashes rendering.
- Guardrails: no new raw-color literals, no payment SDK/billing path, full Rust
  and frontend suites remain green, and unsupported providers remain visibly
  unsupported.

## 10. Rollout and rollback

- Default off; additive config only. Enable per agent/run after the user sees
  the cost/capability notice.
- Rollback is a config change to off. Persisted messages and citations remain
  readable; no remote cleanup is required.
- No hosted search is enabled by deploying the code.

## 11. Open questions

| Question | Owner | Needed by | Blocking? |
|---|---|---|---|
| Live OpenRouter acceptance with real credentials and mixed client tools | Human/platform check | Before release promotion | No for code merge; required for live acceptance |
| Can the Markdown renderer place anchors without rewriting untrusted HTML? | Renderer audit | Before inline UI | Resolved: endpoint buttons in the existing token tree |

## 12. Alternatives considered

- **Enable search whenever citations appear:** rejected because it silently
  spends money and violates explicit intent.
- **Use deprecated OpenRouter `:online`/web plugin:** rejected because current
  docs mark it deprecated in favor of `openrouter:web_search`.
- **Send xAI `search_parameters`:** rejected because current xAI docs say live
  search was removed and requests using it fail.
- **Footer chips only:** rejected for OpenAI hosted search because current docs
  require prominent clickable inline citations.
- **Build a RAVENBOT search backend:** rejected as out of scope and against the
  local-first/no-remote-service constraint.
