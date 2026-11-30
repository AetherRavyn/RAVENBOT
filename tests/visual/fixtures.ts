import type { Page } from "@playwright/test";

const bots = [
  {
    id: "bot-1",
    name: "Raven",
    description: "Office architect and release lead",
    rank: "Lead",
    specialty: "Architecture",
    avatar_url: null,
    avatar_style: "raven-native",
    status: "idle",
    is_orchestrator: true,
    config: { model_provider: "openai", model_id: "gpt-4o-mini" },
  },
  {
    id: "bot-2",
    name: "Nova",
    description: "Security researcher",
    rank: "Specialist",
    specialty: "Security",
    avatar_url: null,
    avatar_style: "raven-native",
    status: "idle",
    is_orchestrator: false,
    config: { model_provider: "openai", model_id: "gpt-4o-mini" },
  },
];

const rooms = [
  {
    id: "room-1",
    name: "Ops",
    description: "Reliability and release operations",
    office_template: "custom",
    avatar_url: null,
    avatar_style: "raven-native",
    goal: "Ship a reliable release with auditable checks.",
    policy: "Evidence before claims. No destructive commands without review.",
    terms: "",
    budget: 25,
    project_folders: ["/projects/acme"],
  },
];

const thread = {
  id: "thread-1",
  bot_id: "bot-1",
  title: "Authentication audit",
  ephemeral: false,
  created_at: "2026-11-28T09:00:00Z",
  updated_at: "2026-11-28T09:05:00Z",
};

const messages = [
  {
    id: "message-1",
    thread_id: "thread-1",
    role: "user",
    content: "Audit the authentication flow and list the top three risks.",
    attachments: [],
    reactions: [],
    created_at: "2026-11-28T09:00:00Z",
  },
  {
    id: "message-2",
    thread_id: "thread-1",
    role: "assistant",
    content: {
      type: "Text",
      text:
        "## Findings\n\n1. **Session cookies** need `Secure` and `HttpOnly`.\n2. **Token refresh** should rotate the refresh token.\n3. **Failed logins** need a bounded rate limit.\n\nI would fix the cookie flags first, then add rotation and a focused test.",
      sources: [
        {
          url: "https://docs.example.com/auth#cookies",
          title: "Session cookie guidance",
          snippet: "Set Secure and HttpOnly on authentication cookies.",
          provider: "openai",
        },
        {
          url: "https://research.example.org/token-rotation",
          title: "Refresh token rotation",
          provider: "openrouter",
        },
        {
          url: "https://docs.example.com/auth#refresh",
          title: "Duplicate provider annotation",
        },
        {
          url: "https://owasp.org/www-community/attacks/Brute-force_attack",
          title: "OWASP brute-force guidance",
        },
      ],
      citation_anchors: [
        { source_index: 0, start: 18, end: 33 },
        { source_index: 1, start: 71, end: 84 },
      ],
    },
    attachments: [],
    reactions: [],
    created_at: "2026-11-28T09:01:00Z",
  },
];

const officeMessages = [
  {
    id: "office-message-1",
    thread_id: "room-thread-1",
    role: "user",
    content: "Prepare the release readiness report.",
    attachments: [],
    reactions: [],
    created_at: "2026-11-28T09:00:00Z",
  },
  {
    id: "office-message-2",
    thread_id: "room-thread-1",
    role: "assistant",
    content: {
      type: "Text",
      text:
        "## Release readiness\n\n- Unit tests: **passed**\n- Migration 083: **reviewed**\n- Rollback: **documented**\n- Remaining check: a human approval for the production tag.",
      sources: [
        {
          url: "https://docs.example.com/releases/rollback",
          title: "Rollback runbook",
          snippet: "Verify the previous artifact before approving the production tag.",
          provider: "anthropic",
        },
        {
          url: "https://tests.example.org/migration-083",
          title: "Migration 083 checks",
        },
        {
          url: "https://docs.example.com/releases/rollback#verification",
          title: "Duplicate citation",
        },
      ],
      citation_anchors: [
        { source_index: 1, start: 49, end: 62 },
        { source_index: 0, start: 79, end: 87 },
      ],
    },
    attachments: [],
    reactions: [],
    created_at: "2026-11-28T09:02:00Z",
  },
];

const fixtures: Record<string, unknown> = {
  list_bots: bots,
  list_chatrooms: rooms,
  list_threads: [thread],
  list_messages: messages,
  list_messages_page: messages,
  get_chatroom_thread: "room-thread-1",
  list_chatroom_members: bots,
  get_status: { kill_switch_active: false },
  get_kill_switch_status: { state: "Inactive", reason: "" },
  get_configured_providers: ["openai"],
  get_default_agent: bots[0],
  get_default_model: { provider: "openai", model: "gpt-4o-mini" },
  probe_ollama: { models: [], count: 0 },
  fetch_provider_models: [{ id: "gpt-4o-mini", name: "GPT-4o mini" }],
  get_model_catalog: [
    {
      id: "openai",
      name: "OpenAI",
      icon: "openai",
      description: "GPT models",
      key_placeholder: "sk-...",
      key_url: "https://platform.openai.com/api-keys",
      key_env: "OPENAI_API_KEY",
      supports_discovery: true,
      keyless: false,
      default_model: "gpt-4o-mini",
      fallback_models: [],
    },
  ],
  list_custom_providers: [],
  list_attention_items: [],
  list_pending_approvals: [],
  list_pending_questions: [],
  list_agent_tasks: [],
  list_sidebar_sections: [{ id: "section-research", name: "Research", position: 0, collapsed: false }],
  list_bot_contacts: [
    { bot_id: "bot-1", pinned: true, hidden: false, section_id: null, section_sort_order: 0 },
    { bot_id: "bot-2", pinned: false, hidden: false, section_id: "section-research", section_sort_order: 0 },
  ],
  get_unread_counts: {},
  list_projects: [{ id: "room-1", name: "Ops", kind: "office", paths: ["/projects/acme"] }],
  file_change_totals: [],
  list_recent_file_changes: [],
  list_channels: [],
  list_routines: [],
  list_bot_todos: [],
  list_all_skills: [],
  list_browser_tabs: [],
  list_local_skills: [],
  list_plugin_catalog: [],
  list_plugins: [],
  get_plugin_catalog: [],
  list_mcp_servers: [],
  list_bot_mcp_servers: [],
  list_office_memories: [],
  list_work_items: [],
  list_waits: [],
  list_runs: [],
  list_theme_files: [],
  search_messages: [],
  search_workspace_files: { items: [], truncated: false, searchedRoots: 0, visitedEntries: 0 },
  get_office_board: {
    goal: "Ship a reliable release with auditable checks.",
    nodes: [
      { id: "n1", label: "Audit", state: "done", bot_id: "bot-2", depends_on: [] },
      { id: "n2", label: "Fix", state: "running", bot_id: "bot-1", depends_on: ["n1"] },
      { id: "n3", label: "Verify", state: "pending", bot_id: "bot-1", depends_on: ["n2"] },
    ],
    liveNodeThreads: {},
  },
  get_office_queue: [],
  get_office_queue_paused: false,
  get_office_autonomy: false,
  get_office_active: false,
  get_office_phase: null,
  get_thread_goal: null,
  get_thread_worktree: null,
  computer_takeover: false,
  get_effective_browser_cookie_policy: false,
  list_browser_profiles: [],
  list_browser_downloads: [],
  browser_downloads_dir: "/tmp",
  get_service_status: {
    supported: false,
    installed: false,
    enabled: false,
    running: false,
    linger: false,
    path: "",
    detail: "not installed",
  },
  get_remote_status: {
    enabled: false,
    running: false,
    url: "",
    port: 0,
    allow_lan: false,
    devices: [],
    audit: [],
  },
  get_autostart_enabled: false,
  get_allow_private_tool_network: false,
  get_tool_prices: {},
  get_current_account: {
    username: "owner",
    workspace: "owner",
    role: "owner",
    workspace_owner: true,
  },
  get_ollama_url: "http://localhost:11434",
  get_lsp_config: null,
};

export async function installVisualMocks(
  page: Page,
  overrides: Record<string, unknown> = {},
): Promise<void> {
  const mergedFixtures = { ...fixtures, ...overrides };
  await page.addInitScript((data) => {
    const state = { eventId: 0 };
    const invoke = async (command: string, args: Record<string, unknown> = {}) => {
      if (command === "plugin:event|listen") return ++state.eventId;
      if (command === "plugin:event|unlisten") return null;
      if (command === "list_messages" || command === "list_messages_page") {
        const target = String(args.threadId || "") === "room-thread-1"
          ? data.officeMessages
          : data.messages;
        return command === "list_messages_page"
          ? { messages: target, has_more: false }
          : target;
      }
      if (command === "get_messages_by_ids") return [];
      if (command in data.fixtures) return data.fixtures[command];
      return null;
    };
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      configurable: true,
      value: {
        invoke,
        transformCallback: () => `__CHANNEL__:${++state.eventId}`,
        convertFileSrc: (path: string) => path,
        unregisterCallback: () => {},
      },
    });
    Object.defineProperty(window, "__TAURI_EVENT_PLUGIN_INTERNALS__", {
      configurable: true,
      value: { unregisterListener: () => {} },
    });
    window.localStorage.setItem("raven.onboarding.language", "1");
  }, { fixtures: mergedFixtures, messages, officeMessages });
}
