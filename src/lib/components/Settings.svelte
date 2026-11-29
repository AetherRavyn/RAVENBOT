<script lang="ts">
  import RavenAvatar from "$lib/components/RavenAvatar.svelte";
  import { onMount, tick } from "svelte";
  import SimpleSelect from "$lib/components/SimpleSelect.svelte";
  import { invoke } from "@tauri-apps/api/core";
  import RunsPanel from "$lib/components/RunsPanel.svelte";
  import AuditLogPanel from "$lib/components/AuditLogPanel.svelte";
  import TeamPanel from "$lib/components/TeamPanel.svelte";
  import NotificationSettings from "$lib/components/NotificationSettings.svelte";
  import BrowserProfilesPanel from "$lib/components/BrowserProfilesPanel.svelte";
  import MemoryEmbeddingSettings from "$lib/components/MemoryEmbeddingSettings.svelte";
  import RemoteSsoCard from "$lib/components/RemoteSsoCard.svelte";
  import RemoteScimCard from "$lib/components/RemoteScimCard.svelte";
  import MailPanel from "$lib/components/MailPanel.svelte";
  import CommercePanel from "$lib/components/CommercePanel.svelte";
  import * as Dialog from "$lib/components/ui/dialog";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { Label } from "$lib/components/ui/label";
  import AvatarPicker from "$lib/components/AvatarPicker.svelte";
  import { matchesQuery } from "$lib/search/highlight";
  import { getDiceBearUrl, cn } from "$lib/utils";
  import { rememberFocus } from "$lib/a11y";
  import { getThemes, getStoredTheme, applyTheme, subscribeTheme, subscribeThemeCatalogue, type ThemeDefinition } from "$lib/theme";
  import { setLocale, getAvailableLocales, localeState, type Locale } from "$lib/i18n";
  import { t } from "$lib/i18n";
  import packageJson from "../../../package.json";
  import { openExternal } from "$lib/external";
  import ThemeLogo from "$lib/components/ThemeLogo.svelte";
  import WhatsNew from "$lib/components/WhatsNew.svelte";
  import ConnectorCenter from "$lib/components/ConnectorCenter.svelte";
  import LocalSkillsPanel from "$lib/components/LocalSkillsPanel.svelte";
  import UsagePanel from "$lib/components/UsagePanel.svelte";
  import ModelPicker from "$lib/components/ModelPicker.svelte";
  import * as Select from "$lib/components/ui/select";
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import {
    getCatalog, getCachedCatalog, noteDiscovery, modelMetaFor, modelSummary,
    type CatalogProvider,
  } from "$lib/model-catalog";
  import {
    Key, Palette, Server, Info, Check, Eye, EyeOff, Save, User,
    Loader2, Wifi, WifiOff, RefreshCw, AlertCircle, Zap, Layers,
    DollarSign, Shield, BookOpen, Settings, ChevronRight, Sparkles,
    Cpu, Globe, Lock, Unlock, Trash2, ExternalLink, X, Plug, Plus,
    Activity, BarChart3, Bell, Bot, Brain, Search, Power, MessageSquare, LogOut,
    Users, Mail, ShoppingBag,
  } from "@lucide/svelte";

  interface Props {
    open: boolean;
    onClose: () => void;
    bots?: any[];
    initialSection?: string;
    initialProvider?: string | null;
  }

  let { open, onClose, bots = [], initialSection = "providers", initialProvider = null }: Props = $props();

  // Provider catalog (single source of truth)
  let catalog = $state<CatalogProvider[]>(getCachedCatalog() || []);
  interface ProviderUi {
    key: string; show: boolean; saved: boolean;
    testing: boolean; models: number | null; saveError: string | null;
  }

  function defaultUi(): ProviderUi {
    return { key: "", show: false, saved: false, testing: false, models: null, saveError: null };
  }

  function initUi(providers: CatalogProvider[]): Record<string, ProviderUi> {
    const record: Record<string, ProviderUi> = {};
    for (const p of providers) {
      record[p.id] = defaultUi();
    }
    return record;
  }

  let ui = $state<Record<string, ProviderUi>>(initUi(getCachedCatalog() || []));

  function ensureUi(id: string): ProviderUi {
    if (!ui[id]) {
      ui[id] = defaultUi();
    }
    return ui[id];
  }

  // ── Navigation sections ─────────────────────────────────────────────────────
  interface NavSection {
    id: string;
    label: string;
    icon: any;
    badge?: string;
    color?: string;
    keywords?: string;
  }

  // Legacy section ids from older callers ("keys", "mcp") map to real ones.
  function mapSection(id: string): string {
    if (id === "keys") return "providers";
    if (id === "mcp") return "connectors";
    return id;
  }

  // Real numbers only — the badge reflects the actual curated provider count.
  let providersBadge = $derived(`${catalog.length}`);
  let curatedModelCount = $derived(catalog.reduce((s, p) => s + p.fallback_models.length, 0));

  const navSections = $derived<NavSection[]>(([
    { id: "providers", label: t("settings.navProviders"), icon: Key, color: "text-[var(--brand-text)]", keywords: "api key keys provider token connect model" },
    { id: "connectors", label: t("ui.connectors"), icon: Layers, badge: "135+", color: "text-[var(--brand-text)]", keywords: "mcp connectors integrations tools servers" },
    { id: "models", label: t("settings.navModels"), icon: Cpu, badge: t("settings.live"), color: "text-warning", keywords: "model manager ai context provider" },
    { id: "agent", label: t("settings.navDefaultAgent"), icon: Bot, color: "text-[var(--brand-text)]", keywords: "default agent raven office architect designer primary" },
    { id: "skills", label: t("settings.navSkills"), icon: Sparkles, color: "text-[var(--brand-text)]", keywords: "skills local capability marketplace" },
    { id: "memory", label: t("memoryEmbedding.nav"), icon: Brain, color: "text-[var(--brand-text)]", keywords: "memory embeddings ollama openai semantic rag reindex" },
    { id: "budgets", label: t("settings.navBudgets"), icon: DollarSign, color: "text-success", keywords: "budget cost spend usage limit" },
    { id: "usage", label: t("settings.navUsage"), icon: BarChart3, color: "text-success", keywords: "usage cost tokens spend runs" },
    { id: "mail", label: t("mail.nav"), icon: Mail, color: "text-[var(--brand-text)]", keywords: "mail email drafts smtp inbox" },
    { id: "commerce", label: t("commerce.nav"), icon: ShoppingBag, color: "text-success", keywords: "commerce spend purchase buy approval budget merchant checkout request" },
    { id: "remote", label: t("settings.navRemote"), icon: Globe, color: "text-info", keywords: "remote mobile phone pair token rbac role lan service" },
    { id: "chatapps", label: t("settings.navChatApps"), icon: MessageSquare, color: "text-info", keywords: "telegram chat bot native messaging pair" },
    { id: "diagnostics", label: "Diagnostics", icon: Activity, color: "text-[var(--text-tertiary)]", keywords: "runs errors logs audit" },
    { id: "notifications", label: t("notifications.nav"), icon: Bell, color: "text-[var(--brand-text)]", keywords: "notifications desktop alerts system" },
    { id: "browser", label: t("browserProfiles.nav"), icon: Globe, color: "text-[var(--brand-text)]", keywords: "browser profiles cookies sessions web" },
    { id: "team", label: t("settings.navTeam"), icon: Users, color: "text-info", keywords: "team members roles accounts workspace shared access" },
    { id: "profile", label: t("settings.navProfile"), icon: User, color: "text-[var(--brand-text)]", keywords: "profile avatar name identity" },
    { id: "themes", label: t("settings.navThemes"), icon: Palette, color: "text-info", keywords: "theme appearance dark light color" },
    { id: "local", label: t("settings.navLocal"), icon: Server, color: "text-success", keywords: "local ollama endpoint offline background service systemd launchd daemon hidden login" },
    { id: "about", label: t("settings.about"), icon: Info, color: "text-[var(--text-tertiary)]", keywords: "about version update release" },
  ]).filter((section) =>
    !currentAccount || currentAccount.role === "owner" || section.id === "profile" || section.id === "about"
  ));

  const SETTINGS_SECTION_KEY = "raven.settingsSection";
  let activeSection = $state(
    (() => {
      try {
        return localStorage.getItem(SETTINGS_SECTION_KEY) || "providers";
      } catch {
        return "providers";
      }
    })(),
  );
  let lastInitialSection = "";
  let focusProvider = $state<string | null>(null);
  let showWhatsNew = $state(false);

  $effect(() => {
    if (!open) showWhatsNew = false;
  });

  $effect(() => {
    const provider = initialProvider?.trim() || "";
    if (!open || !provider) {
      focusProvider = null;
      return;
    }
    focusProvider = provider;
    searchQuery = "";
    const ready = catalog.some((item) => item.id === provider);
    if (!ready) return;
    void tick().then(() => {
      const card = document.getElementById(`provider-${provider}`);
      if (!card) return;
      card.scrollIntoView?.({ block: "center" });
      card.querySelector<HTMLInputElement>("input")?.focus();
    });
  });

  function selectSection(id: string) {
    activeSection = id;
    try {
      localStorage.setItem(SETTINGS_SECTION_KEY, id);
    } catch {
      /* storage unavailable */
    }
  }
  let searchQuery = $state("");
  let sectionQuery = $state("");
  let filteredSections = $derived(
    navSections.filter((section) =>
      matchesQuery([section.label, section.id, section.keywords], sectionQuery),
    ),
  );

  // ── Provider key state (UI-only; catalog owns names/icons/urls) ────────────

  let configuredProviders = $state<string[]>([]);
  let isLoadingConfigured = $state(false);

  // ── Model discovery state ───────────────────────────────────────────────────
  let discoveredModels = $state<Record<string, any[]>>({});
  let isLoadingModels = $state<Record<string, boolean>>({});
  let totalDiscovered = $state(0);

  // ── Budget state ────────────────────────────────────────────────────────────
  let budgetBotId = $state("");
  let budgetState = $state<any>(null);
  let budgetKind = $state<"unlimited" | "tokens" | "cost">("unlimited");
  let budgetMax = $state<number | null>(null);
  let budgetPeriod = $state("total");
  let budgetBehavior = $state("hard_stop");

  // ── Profile state ───────────────────────────────────────────────────────────
  let currentTheme = $state<ThemeDefinition>(getStoredTheme());
  let availableThemes = $state<ThemeDefinition[]>(getThemes());
  let userAvatarUrl = $state<string | null>(null);
  let userAvatarStyle = $state("micah");
  let showUserAvatarPicker = $state(false);
  let userName = $state("");

  // ── Local AI (Ollama endpoint) state ──────────────────────────────────────
  let ollamaUrl = $state("http://localhost:11434");
  let ollamaProbe = $state<any>(null);
  let ollamaProbing = $state(false);
  let autostartEnabled = $state(false);
  let autostartBusy = $state(false);
  let allowPrivateNetwork = $state(false);
  let privateNetworkBusy = $state(false);
  let serviceStatus = $state<any>(null);
  let serviceBusy = $state(false);
  let serviceError = $state<string | null>(null);
  let remoteStatus = $state<any>(null);
  let remoteBusy = $state(false);
  let remoteError = $state<string | null>(null);
  let remoteSaved = $state(false);
  let remotePort = $state(8790);
  let remoteAllowLan = $state(false);
  let remoteTls = $state(false);
  let remoteRole = $state("viewer");
  let remotePairing = $state<any>(null);
  let telegramStatus = $state<any>(null);
  let telegramEnabled = $state(false);
  let telegramToken = $state("");
  let telegramDefaultBot = $state("");
  let telegramBusy = $state(false);
  let telegramError = $state<string | null>(null);
  let telegramSaved = $state(false);
  let telegramPairing = $state<any>(null);
  let slackStatus = $state<any>(null);
  let slackEnabled = $state(false);
  let slackAppToken = $state("");
  let slackBotToken = $state("");
  let slackDefaultBot = $state("");
  let slackBusy = $state(false);
  let slackError = $state<string | null>(null);
  let slackSaved = $state(false);
  let slackPairing = $state<any>(null);
  let discordStatus = $state<any>(null);
  let discordEnabled = $state(false);
  let discordToken = $state("");
  let discordDefaultBot = $state("");
  let discordBusy = $state(false);
  let discordError = $state<string | null>(null);
  let discordSaved = $state(false);
  let discordPairing = $state<any>(null);
  let whatsappStatus = $state<any>(null);
  let whatsappEnabled = $state(false);
  let whatsappToken = $state("");
  let whatsappAppSecret = $state("");
  let whatsappVerifyToken = $state("");
  let whatsappPhoneId = $state("");
  let whatsappDefaultBot = $state("");
  let whatsappBusy = $state(false);
  let whatsappError = $state<string | null>(null);
  let whatsappSaved = $state(false);
  let whatsappPairing = $state<any>(null);
  let teamsStatus = $state<any>(null);
  let teamsEnabled = $state(false);
  let teamsAppId = $state("");
  let teamsPassword = $state("");
  let teamsTenants = $state("");
  let teamsDefaultBot = $state("");
  let teamsBusy = $state(false);
  let teamsError = $state<string | null>(null);
  let teamsSaved = $state(false);
  let teamsPairing = $state<any>(null);
  let currentAccount = $state<any>(null);
  let restoreFocus: (() => void) | null = null;

  $effect(() => {
    if (open) {
      if (!restoreFocus) restoreFocus = rememberFocus();
    } else if (restoreFocus) {
      restoreFocus();
      restoreFocus = null;
    }
  });
  let accountBusy = $state(false);
  let accountError = $state<string | null>(null);
  const PAID_TOOL_KEYS = [
    "tavily_search",
    "image_gen",
    "voice_input",
    "voice_output",
    "api_tester",
    "http_request",
    "web_search",
    "arxiv",
    "youtube",
  ];
  let toolPrices = $state<Record<string, string>>({});
  let toolPricesSaving = $state(false);
  let toolPricesSaved = $state(false);
  let ollamaSaving = $state(false);
  let ollamaSaved = $state(false);
  let ollamaError = $state<string | null>(null);

  // ── Global default model state ────────────────────────────────────────────
  let defaultProvider = $state("ollama");
  let defaultModel = $state("llama3.1");
  let defaultSource = $state("settings");
  let defaultSaving = $state(false);
  let defaultSaved = $state(false);
  let defaultModels = $state<any[]>([]);
  let defaultLoadingModels = $state(false);
  let defaultAgent = $state<any | null>(null);
  let defaultAgentSaving = $state(false);
  let defaultAgentError = $state<string | null>(null);
  // Language servers used by the agent tool and the Projects diagnostics button.
  let lspConfigText = $state("");
  let lspConfigSaving = $state(false);
  let lspConfigError = $state<string | null>(null);
  let lspConfigNotice = $state("");
  // Honest facts for the chosen default (discovery cache first, list second).
  let defaultFacts = $derived(
    modelSummary(modelMetaFor(defaultProvider, defaultModel)) ||
      modelSummary(defaultModels.find((m: any) => m.id === defaultModel)),
  );

  onMount(() => {
    void loadLspConfig();
    const unsubTheme = subscribeTheme((t) => {
      currentTheme = t;
    });
    const unsubCatalogue = subscribeThemeCatalogue((list) => {
      availableThemes = list;
    });
    return () => {
      unsubTheme();
      unsubCatalogue();
    };
  });

  // ── Custom providers (P8) ─────────────────────────────────────────────────
  interface CustomProviderRow {
    id: string; display_name: string; kind: string; base_url: string;
    default_model: string; supports_tools: boolean; enabled: boolean; has_key: boolean;
  }
  let customProviders = $state<CustomProviderRow[]>([]);
  let showCustomDialog = $state(false);
  let customEditing = $state(""); // "" = creating
  let customForm = $state({
    display_name: "", kind: "openai", base_url: "", api_key: "",
    default_model: "", supports_tools: true, enabled: true,
  });
  let customSaving = $state(false);
  let customTesting = $state(false);
  let customTestResult = $state<string | null>(null);
  let customError = $state<string | null>(null);

  async function loadCustomProviders() {
    try {
      customProviders = await invoke<CustomProviderRow[]>("list_custom_providers");
    } catch {
      customProviders = [];
    }
  }

  function openCustomDialog(row?: CustomProviderRow) {
    customError = null;
    customTestResult = null;
    if (row) {
      customEditing = row.id;
      customForm = {
        display_name: row.display_name, kind: row.kind, base_url: row.base_url,
        api_key: "", default_model: row.default_model,
        supports_tools: row.supports_tools, enabled: row.enabled,
      };
    } else {
      customEditing = "";
      customForm = {
        display_name: "", kind: "openai", base_url: "", api_key: "",
        default_model: "", supports_tools: true, enabled: true,
      };
    }
    showCustomDialog = true;
  }

  function customIdFromName(name: string): string {
    const slug = name.trim().toLowerCase().replace(/[^a-z0-9_-]+/g, "-").replace(/^-+/, "").slice(0, 32);
    return /^[a-z]/.test(slug) ? slug : `p-${slug}`.slice(0, 32);
  }

  /** Reload catalog (customs merged) + configured keys so every surface sees changes. */
  async function refreshProviderSurfaces() {
    await loadCustomProviders();
    const list = await getCatalog(true);
    catalog = list;
    for (const p of list) {
      if (!ui[p.id]) ui[p.id] = defaultUi();
    }
    loadConfiguredProviders();
  }

  async function saveCustomProvider() {
    customSaving = true;
    customError = null;
    try {
      const trimmedKey = customForm.api_key.trim();
      await invoke("upsert_custom_provider", {
        provider: {
          id: customEditing || customIdFromName(customForm.display_name),
          display_name: customForm.display_name.trim(),
          kind: customForm.kind,
          base_url: customForm.base_url.trim(),
          api_key: trimmedKey === "" ? null : trimmedKey,
          default_model: customForm.default_model.trim(),
          supports_tools: customForm.supports_tools,
          enabled: customForm.enabled,
        },
      });
      showCustomDialog = false;
      await refreshProviderSurfaces();
    } catch (e) {
      customError = String(e);
    } finally {
      customSaving = false;
    }
  }

  async function testCustomProvider(id: string) {
    customTesting = true;
    customTestResult = null;
    try {
      const reply = await invoke<string>("test_custom_provider", { id });
      customTestResult = reply ? t("settings.testReply", { reply }) : t("settings.testOk");
    } catch (e) {
      customTestResult = String(e);
    } finally {
      customTesting = false;
    }
  }

  async function deleteCustomProvider(row: CustomProviderRow) {
    if (!confirm(t("settings.deleteCustomConfirm", { name: row.display_name }))) return;
    try {
      await invoke("delete_custom_provider", { id: row.id });
    } catch (e) {
      // Backend refuses while bots reference it — surface the count, allow force.
      if (!confirm(`${String(e)} ${t("settings.forceDeleteQuestion")}`)) return;
      try {
        await invoke("delete_custom_provider", { id: row.id, force: true });
      } catch (e2) {
        customError = String(e2);
        return;
      }
    }
    await refreshProviderSurfaces();
  }

  // ── Effects ─────────────────────────────────────────────────────────────────
  let modelsRefreshed = false;
  /**
   * Refresh every configured provider's live model list once when Settings
   * opens.
   *
   * The model picker already fetches when opened, but the provider cards showed
   * "0 models" until someone pressed Test — which made an auto-synced catalog
   * look empty. This is silent and cached by the backend (1h), so opening
   * Settings twice does not re-hit every provider.
   */
  async function refreshConfiguredModels() {
    if (modelsRefreshed) return;
    modelsRefreshed = true;
    try {
      const all = await invoke<Record<string, any[]>>("fetch_all_provider_models");
      for (const [id, models] of Object.entries(all || {})) {
        if (!Array.isArray(models)) continue;
        discoveredModels[id] = models;
        const st = ui[id];
        if (st) st.models = models.length;
        noteDiscovery(id, models);
      }
      totalDiscovered = Object.values(discoveredModels).reduce((sum, arr) => sum + arr.length, 0);
    } catch {
      // Fallbacks stay visible; a failed refresh must not look like a broken key.
    }
  }

  $effect(() => {
    if (open) {
      sectionQuery = "";
      if (initialSection && initialSection !== lastInitialSection) {
        lastInitialSection = initialSection;
        selectSection(mapSection(initialSection));
      }
      // Catalog first (everything else keys off it), then keys + ollama.
      getCatalog().then((list) => {
        catalog = list;
        for (const p of list) {
          if (!ui[p.id]) ui[p.id] = defaultUi();
        }
        loadConfiguredProviders().then(refreshConfiguredModels);
        loadOllamaUrl();
        loadAutostart();
        loadServiceStatus();
        loadRemoteStatus();
        loadTelegramStatus();
        loadSlackStatus();
        loadDiscordStatus();
        loadWhatsAppStatus();
        loadTeamsStatus();
        loadCurrentAccount();
        loadPrivateNetworkPolicy();
        loadToolPrices();
        loadDefaultModel();
        loadDefaultAgent();
        loadCustomProviders();
      }).catch(() => {
        loadConfiguredProviders();
      });
      if (typeof localStorage !== "undefined") {
        userAvatarUrl = localStorage.getItem("ravenbot_user_avatar");
        const s = localStorage.getItem("ravenbot_user_avatar_style");
        if (s) userAvatarStyle = s;
        userName = localStorage.getItem("ravenbot_user_name") || "";
      }
    }
  });

  $effect(() => {
    if (budgetBotId && open) loadBudget();
  });

  // ── Functions ───────────────────────────────────────────────────────────────
  function hasKey(id: string): boolean {
    const target = id.toLowerCase();
    return configuredProviders.some((p) => {
      const pid = p.toLowerCase();
      return pid === target ||
        (target === "anthropic" && pid === "claude") ||
        (target === "claude" && pid === "anthropic") ||
        (target === "xai" && pid === "grok") ||
        (target === "grok" && pid === "xai");
    });
  }

  /**
   * When the provider status was last actually read.
   *
   * The numbers below this block — connected, models found — are a snapshot,
   * and a snapshot with no timestamp is one the user cannot reason about: an
   * infrastructure tool that says "2 / 16" without saying when is indistinguishable
   * from one that is simply stale. `null` until the first read, which is a
   * real state and is labelled "never" rather than rendered as a zero.
   */
  let statusCheckedAt = $state<number | null>(null);
  /** Bumped once a minute; the only reason the "time ago" label is reactive. */
  let statusTick = $state(0);
  let statusTicker: ReturnType<typeof setInterval> | null = null;

  /** Live "time ago", so the timestamp does not need a timer to stay true. */
  let checkedAge = $derived.by(() => {
    if (statusCheckedAt === null) return null;
    void statusTick;
    return Math.floor((Date.now() - statusCheckedAt) / 1000);
  });

  let statusLabel = $derived.by(() => {
    const s = checkedAge;
    if (s === null) return t("settings.never");
    if (s < 10) return t("settings.justNow");
    if (s < 60) return t("settings.agoSeconds", { n: s });
    if (s < 3600) return t("settings.agoMinutes", { n: Math.floor(s / 60) });
    return t("settings.agoHours", { n: Math.floor(s / 3600) });
  });

  async function loadConfiguredProviders() {
    isLoadingConfigured = true;
    try {
      configuredProviders = await invoke<string[]>("get_configured_providers");
      statusCheckedAt = Date.now();
      statusTick++;
    } catch (e) {
      console.error("Failed to load configured providers:", e);
    } finally {
      isLoadingConfigured = false;
    }
  }

  async function saveKey(provider: string) {
    const st = ensureUi(provider);
    if (!st.key.trim()) return;
    st.saveError = null;
    try {
      // One persisted setter (DB + runtime + keychain). The old code called
      // both set_api_key and set_provider_api_key — now the same thing.
      await invoke("set_provider_api_key", { provider, apiKey: st.key.trim() });
      st.saved = true;
      st.key = "";
      if (!configuredProviders.includes(provider)) {
        configuredProviders = [...configuredProviders, provider];
      }
      // Refresh the live model count right away so the badge is truthful.
      testProvider(provider);
      setTimeout(() => { st.saved = false; }, 2500);
    } catch (e: any) {
      st.saveError = String(e);
    }
  }

  async function clearKey(provider: string) {
    const st = ensureUi(provider);
    st.saveError = null;
    try {
      await invoke("set_provider_api_key", { provider, apiKey: "" });
      configuredProviders = configuredProviders.filter((id) => id !== provider);
      st.models = null;
      discoveredModels[provider] = [];
      totalDiscovered = Object.values(discoveredModels).reduce((sum, arr) => sum + arr.length, 0);
    } catch (e: any) {
      st.saveError = String(e);
    }
  }

  async function testProvider(provider: string) {
    const st = ensureUi(provider);
    st.testing = true;
    st.models = null;
    try {
      const models = await invoke<any[]>("fetch_provider_models", { provider });
      st.models = models?.length || 0;
      discoveredModels[provider] = models || [];
      noteDiscovery(provider, models || []);
      totalDiscovered = Object.values(discoveredModels).reduce((sum, arr) => sum + arr.length, 0);
    } catch (e) {
      st.models = -1;
    } finally {
      st.testing = false;
    }
  }

  async function testAllProviders() {
    // Mark every configured/keyless provider as probing, then fire ONE
    // parallel backend call instead of N sequential spawns.
    const targets = catalog.filter((p) => p.keyless || hasKey(p.id)).map((p) => p.id);
    for (const id of targets) {
      const st = ensureUi(id);
      st.testing = true;
      st.models = null;
    }
    try {
      const all: Record<string, any[]> = await invoke("fetch_all_provider_models");
      for (const id of targets) {
        const models = all[id] || [];
        const st = ensureUi(id);
        st.models = models.length;
        discoveredModels[id] = models;
        noteDiscovery(id, models);
      }
      totalDiscovered = Object.values(discoveredModels).reduce((sum, arr) => sum + arr.length, 0);
    } catch (e) {
      for (const id of targets) ensureUi(id).models = -1;
    } finally {
      for (const id of targets) ensureUi(id).testing = false;
    }
    if (targets.includes("ollama")) probeOllama(true);
  }

  // ── Local AI (Ollama) ─────────────────────────────────────────────────────
  async function loadOllamaUrl() {
    try {
      ollamaUrl = await invoke<string>("get_ollama_url");
    } catch { /* default stands */ }
  }

  async function loadAutostart() {
    try {
      autostartEnabled = await invoke<boolean>("get_autostart_enabled");
    } catch {
      autostartEnabled = false;
    }
  }

  async function loadServiceStatus() {
    try {
      serviceStatus = await invoke("get_service_status");
    } catch (e) {
      serviceStatus = null;
      serviceError = String(e);
    }
  }

  async function loadRemoteStatus() {
    try {
      remoteStatus = await invoke("get_remote_status");
      remotePort = remoteStatus?.port || 8790;
      remoteAllowLan = Boolean(remoteStatus?.allow_lan);
      remoteTls = Boolean(remoteStatus?.tls);
    } catch (e) {
      remoteStatus = null;
      remoteError = String(e);
    }
  }

  function applyRemoteStatus(status: any) {
    remoteStatus = status;
    remotePort = status?.port || remotePort;
    remoteAllowLan = Boolean(status?.allow_lan);
    remoteTls = Boolean(status?.tls);
    if (!status?.running) remotePairing = null;
  }

  async function saveRemoteAccess(enabled = Boolean(remoteStatus?.enabled)) {
    if (remoteBusy) return;
    remoteBusy = true;
    remoteError = null;
    remoteSaved = false;
    try {
      applyRemoteStatus(await invoke("configure_remote_access", {
        enabled,
        port: Number(remotePort) || 8790,
        allowLan: remoteAllowLan,
        tls: remoteTls,
      }));
      remoteSaved = true;
      setTimeout(() => (remoteSaved = false), 1600);
    } catch (e) {
      remoteError = String(e);
      await loadRemoteStatus();
    } finally {
      remoteBusy = false;
    }
  }

  async function generatePairing() {
    if (remoteBusy) return;
    remoteBusy = true;
    remoteError = null;
    try {
      remotePairing = await invoke("create_remote_pairing", { role: remoteRole });
    } catch (e) {
      remoteError = String(e);
    } finally {
      remoteBusy = false;
    }
  }

  async function revokeRemoteDevice(deviceId: string) {
    if (remoteBusy) return;
    if (!confirm(t("settings.remoteRevokeConfirm"))) return;
    remoteBusy = true;
    remoteError = null;
    try {
      await invoke("revoke_remote_device", { deviceId });
      await loadRemoteStatus();
    } catch (e) {
      remoteError = String(e);
    } finally {
      remoteBusy = false;
    }
  }

  async function copyPairingCode() {
    if (!remotePairing?.code) return;
    try {
      await navigator.clipboard.writeText(remotePairing.code);
      remoteSaved = true;
      setTimeout(() => (remoteSaved = false), 1200);
    } catch {
      /* clipboard unavailable; the code is still visible */
    }
  }

  function remoteTime(value: string | null | undefined): string {
    if (!value) return "—";
    const normalized = value.includes("T")
      ? value
      : `${value.replace(" ", "T")}Z`;
    const date = new Date(normalized);
    return Number.isNaN(date.getTime()) ? value : date.toLocaleString();
  }

  async function loadTelegramStatus() {
    try {
      telegramStatus = await invoke("get_telegram_status");
      telegramEnabled = Boolean(telegramStatus?.enabled);
      telegramDefaultBot = telegramStatus?.default_bot || "";
    } catch (e) {
      telegramStatus = null;
      telegramError = String(e);
    }
  }

  async function saveTelegram() {
    if (telegramBusy) return;
    telegramBusy = true;
    telegramError = null;
    telegramSaved = false;
    try {
      telegramStatus = await invoke("set_telegram_config", {
        enabled: telegramEnabled,
        token: telegramToken.trim() ? telegramToken.trim() : null,
        defaultBot: telegramDefaultBot || "00000000-0000-0000-0000-000000000000",
      });
      telegramEnabled = Boolean(telegramStatus?.enabled);
      telegramDefaultBot = telegramStatus?.default_bot || "";
      telegramToken = "";
      if (!telegramEnabled) telegramPairing = null;
      telegramSaved = true;
      setTimeout(() => (telegramSaved = false), 1600);
    } catch (e) {
      telegramError = String(e);
      await loadTelegramStatus();
    } finally {
      telegramBusy = false;
    }
  }

  async function removeTelegramToken() {
    if (telegramBusy) return;
    if (!confirm(t("settings.telegramRemoveTokenConfirm"))) return;
    telegramBusy = true;
    telegramError = null;
    try {
      telegramStatus = await invoke("set_telegram_config", {
        enabled: false,
        token: "",
        defaultBot: telegramDefaultBot || null,
      });
      telegramEnabled = false;
      telegramToken = "";
    } catch (e) {
      telegramError = String(e);
    } finally {
      telegramBusy = false;
    }
  }

  async function createTelegramPairing() {
    if (telegramBusy) return;
    telegramBusy = true;
    telegramError = null;
    try {
      telegramPairing = await invoke("create_telegram_pairing", {
        botId: telegramDefaultBot || null,
      });
    } catch (e) {
      telegramError = String(e);
    } finally {
      telegramBusy = false;
    }
  }

  async function unlinkTelegramChat(chatId: string) {
    if (telegramBusy) return;
    if (!confirm(t("settings.telegramUnlinkConfirm"))) return;
    telegramBusy = true;
    telegramError = null;
    try {
      await invoke("unlink_telegram_chat", { chatId });
      await loadTelegramStatus();
    } catch (e) {
      telegramError = String(e);
    } finally {
      telegramBusy = false;
    }
  }

  function telegramBotName(botId: string): string {
    return bots.find((bot: any) => bot.id === botId)?.name || botId.slice(0, 8);
  }

  async function loadSlackStatus() {
    try {
      slackStatus = await invoke("get_slack_status");
      slackEnabled = Boolean(slackStatus?.enabled);
      slackDefaultBot = slackStatus?.default_bot || "";
    } catch (e) {
      slackStatus = null;
      slackError = String(e);
    }
  }

  async function saveSlack() {
    if (slackBusy) return;
    slackBusy = true;
    slackError = null;
    slackSaved = false;
    try {
      slackStatus = await invoke("set_slack_config", {
        enabled: slackEnabled,
        appToken: slackAppToken.trim() ? slackAppToken.trim() : null,
        botToken: slackBotToken.trim() ? slackBotToken.trim() : null,
        defaultBot: slackDefaultBot || "00000000-0000-0000-0000-000000000000",
      });
      slackEnabled = Boolean(slackStatus?.enabled);
      slackDefaultBot = slackStatus?.default_bot || "";
      slackAppToken = "";
      slackBotToken = "";
      if (!slackEnabled) slackPairing = null;
      slackSaved = true;
      setTimeout(() => (slackSaved = false), 1600);
    } catch (e) {
      slackError = String(e);
      await loadSlackStatus();
    } finally {
      slackBusy = false;
    }
  }

  async function removeSlackTokens() {
    if (slackBusy) return;
    if (!confirm(t("settings.slackRemoveTokensConfirm"))) return;
    slackBusy = true;
    slackError = null;
    try {
      slackStatus = await invoke("set_slack_config", {
        enabled: false,
        appToken: "",
        botToken: "",
        defaultBot: slackDefaultBot || "00000000-0000-0000-0000-000000000000",
      });
      slackEnabled = false;
      slackAppToken = "";
      slackBotToken = "";
      slackPairing = null;
    } catch (e) {
      slackError = String(e);
    } finally {
      slackBusy = false;
    }
  }

  async function createSlackPairing() {
    if (slackBusy) return;
    slackBusy = true;
    slackError = null;
    try {
      slackPairing = await invoke("create_slack_pairing", {
        botId: slackDefaultBot || null,
      });
    } catch (e) {
      slackError = String(e);
    } finally {
      slackBusy = false;
    }
  }

  async function unlinkSlackChannel(channelId: string) {
    if (slackBusy) return;
    if (!confirm(t("settings.slackUnlinkConfirm"))) return;
    slackBusy = true;
    slackError = null;
    try {
      await invoke("unlink_slack_channel", { channelId });
      await loadSlackStatus();
    } catch (e) {
      slackError = String(e);
    } finally {
      slackBusy = false;
    }
  }

  function slackBotName(botId: string): string {
    return bots.find((bot: any) => bot.id === botId)?.name || botId.slice(0, 8);
  }

  async function loadDiscordStatus() {
    try {
      discordStatus = await invoke("get_discord_status");
      discordEnabled = Boolean(discordStatus?.enabled);
      discordDefaultBot = discordStatus?.default_bot || "";
    } catch (e) {
      discordStatus = null;
      discordError = String(e);
    }
  }

  async function saveDiscord() {
    if (discordBusy) return;
    discordBusy = true;
    discordError = null;
    discordSaved = false;
    try {
      discordStatus = await invoke("set_discord_config", {
        enabled: discordEnabled,
        token: discordToken.trim() ? discordToken.trim() : null,
        defaultBot: discordDefaultBot || "00000000-0000-0000-0000-000000000000",
      });
      discordEnabled = Boolean(discordStatus?.enabled);
      discordDefaultBot = discordStatus?.default_bot || "";
      discordToken = "";
      if (!discordEnabled) discordPairing = null;
      discordSaved = true;
      setTimeout(() => (discordSaved = false), 1600);
    } catch (e) {
      discordError = String(e);
      await loadDiscordStatus();
    } finally {
      discordBusy = false;
    }
  }

  async function removeDiscordToken() {
    if (discordBusy) return;
    if (!confirm(t("settings.discordRemoveTokenConfirm"))) return;
    discordBusy = true;
    discordError = null;
    try {
      discordStatus = await invoke("set_discord_config", {
        enabled: false,
        token: "",
        defaultBot: discordDefaultBot || "00000000-0000-0000-0000-000000000000",
      });
      discordEnabled = false;
      discordToken = "";
      discordPairing = null;
    } catch (e) {
      discordError = String(e);
    } finally {
      discordBusy = false;
    }
  }

  async function createDiscordPairing() {
    if (discordBusy) return;
    discordBusy = true;
    discordError = null;
    try {
      discordPairing = await invoke("create_discord_pairing", {
        botId: discordDefaultBot || null,
      });
    } catch (e) {
      discordError = String(e);
    } finally {
      discordBusy = false;
    }
  }

  async function unlinkDiscordChannel(channelId: string) {
    if (discordBusy) return;
    if (!confirm(t("settings.discordUnlinkConfirm"))) return;
    discordBusy = true;
    discordError = null;
    try {
      await invoke("unlink_discord_channel", { channelId });
      await loadDiscordStatus();
    } catch (e) {
      discordError = String(e);
    } finally {
      discordBusy = false;
    }
  }

  function discordBotName(botId: string): string {
    return bots.find((bot: any) => bot.id === botId)?.name || botId.slice(0, 8);
  }

  async function loadWhatsAppStatus() {
    try {
      whatsappStatus = await invoke("get_whatsapp_status");
      whatsappEnabled = Boolean(whatsappStatus?.enabled);
      whatsappDefaultBot = whatsappStatus?.default_bot || "";
      whatsappPhoneId = whatsappStatus?.phone_number_id || "";
    } catch (e) {
      whatsappStatus = null;
      whatsappError = String(e);
    }
  }

  async function saveWhatsApp() {
    if (whatsappBusy) return;
    whatsappBusy = true;
    whatsappError = null;
    whatsappSaved = false;
    try {
      whatsappStatus = await invoke("set_whatsapp_config", {
        enabled: whatsappEnabled,
        token: whatsappToken.trim() ? whatsappToken.trim() : null,
        appSecret: whatsappAppSecret.trim() ? whatsappAppSecret.trim() : null,
        verifyToken: whatsappVerifyToken.trim() ? whatsappVerifyToken.trim() : null,
        phoneNumberId: whatsappPhoneId.trim() ? whatsappPhoneId.trim() : "",
        defaultBot: whatsappDefaultBot || "00000000-0000-0000-0000-000000000000",
      });
      whatsappEnabled = Boolean(whatsappStatus?.enabled);
      whatsappDefaultBot = whatsappStatus?.default_bot || "";
      whatsappPhoneId = whatsappStatus?.phone_number_id || "";
      whatsappToken = "";
      whatsappAppSecret = "";
      whatsappVerifyToken = "";
      if (!whatsappEnabled) whatsappPairing = null;
      whatsappSaved = true;
      setTimeout(() => (whatsappSaved = false), 1600);
    } catch (e) {
      whatsappError = String(e);
      await loadWhatsAppStatus();
    } finally {
      whatsappBusy = false;
    }
  }

  async function removeWhatsAppConfig() {
    if (whatsappBusy) return;
    if (!confirm(t("settings.whatsappRemoveConfirm"))) return;
    whatsappBusy = true;
    whatsappError = null;
    try {
      whatsappStatus = await invoke("set_whatsapp_config", {
        enabled: false,
        token: "",
        appSecret: "",
        verifyToken: "",
        phoneNumberId: "",
        defaultBot: whatsappDefaultBot || "00000000-0000-0000-0000-000000000000",
      });
      whatsappEnabled = false;
      whatsappToken = "";
      whatsappAppSecret = "";
      whatsappVerifyToken = "";
      whatsappPhoneId = "";
      whatsappPairing = null;
    } catch (e) {
      whatsappError = String(e);
    } finally {
      whatsappBusy = false;
    }
  }

  async function createWhatsAppPairing() {
    if (whatsappBusy) return;
    whatsappBusy = true;
    whatsappError = null;
    try {
      whatsappPairing = await invoke("create_whatsapp_pairing", {
        botId: whatsappDefaultBot || null,
      });
    } catch (e) {
      whatsappError = String(e);
    } finally {
      whatsappBusy = false;
    }
  }

  async function unlinkWhatsAppNumber(waId: string) {
    if (whatsappBusy) return;
    if (!confirm(t("settings.whatsappUnlinkConfirm"))) return;
    whatsappBusy = true;
    whatsappError = null;
    try {
      await invoke("unlink_whatsapp_number", { waId });
      await loadWhatsAppStatus();
    } catch (e) {
      whatsappError = String(e);
    } finally {
      whatsappBusy = false;
    }
  }

  function whatsappBotName(botId: string): string {
    return bots.find((bot: any) => bot.id === botId)?.name || botId.slice(0, 8);
  }

  async function loadTeamsStatus() {
    try {
      teamsStatus = await invoke("get_teams_status");
      teamsEnabled = Boolean(teamsStatus?.enabled);
      teamsAppId = teamsStatus?.app_id || "";
      teamsTenants = (teamsStatus?.tenants || []).join(", ");
      teamsDefaultBot = teamsStatus?.default_bot || "";
    } catch (e) {
      teamsStatus = null;
      teamsError = String(e);
    }
  }

  async function saveTeams() {
    if (teamsBusy) return;
    teamsBusy = true;
    teamsError = null;
    teamsSaved = false;
    try {
      teamsStatus = await invoke("set_teams_config", {
        enabled: teamsEnabled,
        appId: teamsAppId.trim() ? teamsAppId.trim() : "",
        appPassword: teamsPassword.trim() ? teamsPassword.trim() : null,
        tenants: teamsTenants.trim() ? teamsTenants.trim() : "",
        defaultBot: teamsDefaultBot || "00000000-0000-0000-0000-000000000000",
      });
      teamsEnabled = Boolean(teamsStatus?.enabled);
      teamsAppId = teamsStatus?.app_id || "";
      teamsTenants = (teamsStatus?.tenants || []).join(", ");
      teamsDefaultBot = teamsStatus?.default_bot || "";
      teamsPassword = "";
      if (!teamsEnabled) teamsPairing = null;
      teamsSaved = true;
      setTimeout(() => (teamsSaved = false), 1600);
    } catch (e) {
      teamsError = String(e);
      await loadTeamsStatus();
    } finally {
      teamsBusy = false;
    }
  }

  async function removeTeamsConfig() {
    if (teamsBusy) return;
    if (!confirm(t("settings.teamsRemoveConfirm"))) return;
    teamsBusy = true;
    teamsError = null;
    try {
      teamsStatus = await invoke("set_teams_config", {
        enabled: false,
        appId: "",
        appPassword: "",
        tenants: "",
        defaultBot: teamsDefaultBot || "00000000-0000-0000-0000-000000000000",
      });
      teamsEnabled = false;
      teamsAppId = "";
      teamsPassword = "";
      teamsTenants = "";
      teamsPairing = null;
    } catch (e) {
      teamsError = String(e);
    } finally {
      teamsBusy = false;
    }
  }

  async function createTeamsPairing() {
    if (teamsBusy) return;
    teamsBusy = true;
    teamsError = null;
    try {
      teamsPairing = await invoke("create_teams_pairing", {
        botId: teamsDefaultBot || null,
      });
    } catch (e) {
      teamsError = String(e);
    } finally {
      teamsBusy = false;
    }
  }

  async function unlinkTeamsConversation(conversationId: string) {
    if (teamsBusy) return;
    if (!confirm(t("settings.teamsUnlinkConfirm"))) return;
    teamsBusy = true;
    teamsError = null;
    try {
      await invoke("unlink_teams_conversation", { conversationId });
      await loadTeamsStatus();
    } catch (e) {
      teamsError = String(e);
    } finally {
      teamsBusy = false;
    }
  }

  function accountRoleLabel(role: string | undefined): string {
    if (role === "operator") return t("settings.accountRoleOperator");
    if (role === "viewer") return t("settings.accountRoleViewer");
    return t("settings.accountRoleOwner");
  }

  function teamsBotName(botId: string): string {
    return bots.find((bot: any) => bot.id === botId)?.name || botId.slice(0, 8);
  }

  async function loadCurrentAccount() {
    try {
      currentAccount = await invoke("get_current_account");
      if (currentAccount?.role && currentAccount.role !== "owner") {
        activeSection = "profile";
      }
    } catch (e) {
      currentAccount = null;
      accountError = String(e);
    }
  }

  async function logoutAccount() {
    if (accountBusy) return;
    if (!confirm(t("settings.accountLogoutConfirm"))) return;
    accountBusy = true;
    accountError = null;
    try {
      await invoke("logout_account");
    } catch (e) {
      accountError = String(e);
      accountBusy = false;
    }
  }

  async function installService() {
    if (serviceBusy) return;
    serviceBusy = true;
    serviceError = null;
    try {
      serviceStatus = await invoke("install_background_service");
      // The backend disables the plain login item so only one launcher runs.
      autostartEnabled = false;
    } catch (e) {
      serviceError = String(e);
    } finally {
      serviceBusy = false;
    }
  }

  async function uninstallService() {
    if (serviceBusy) return;
    if (!confirm(t("settings.backgroundUninstallConfirm"))) return;
    serviceBusy = true;
    serviceError = null;
    try {
      serviceStatus = await invoke("uninstall_background_service");
    } catch (e) {
      serviceError = String(e);
    } finally {
      serviceBusy = false;
    }
  }

  async function toggleServiceLinger() {
    if (serviceBusy || !serviceStatus) return;
    serviceBusy = true;
    serviceError = null;
    try {
      serviceStatus = await invoke("set_background_service_linger", {
        enabled: !serviceStatus.linger,
      });
    } catch (e) {
      serviceError = String(e);
    } finally {
      serviceBusy = false;
    }
  }

  async function handoffService() {
    if (serviceBusy || !serviceStatus) return;
    if (!confirm(t("settings.backgroundHandoffConfirm"))) return;
    serviceBusy = true;
    serviceError = null;
    try {
      await invoke("handoff_to_background_service");
      // The app exits shortly after this resolves.
    } catch (e) {
      serviceError = String(e);
      serviceBusy = false;
    }
  }

  async function loadToolPrices() {
    try {
      const prices = await invoke<Record<string, number>>("get_tool_prices");
      const next: Record<string, string> = {};
      for (const key of PAID_TOOL_KEYS) {
        next[key] = prices?.[key] ? String(prices[key]) : "";
      }
      toolPrices = next;
    } catch {
      toolPrices = {};
    }
  }

  async function saveToolPrices() {
    if (toolPricesSaving) return;
    toolPricesSaving = true;
    toolPricesSaved = false;
    try {
      const payload: Record<string, number> = {};
      for (const [key, value] of Object.entries(toolPrices)) {
        const price = Number(value);
        if (Number.isFinite(price) && price > 0) payload[key] = price;
      }
      await invoke("set_tool_prices", { prices: payload });
      toolPricesSaved = true;
      setTimeout(() => (toolPricesSaved = false), 1500);
    } catch (e) {
      alert(String(e));
    } finally {
      toolPricesSaving = false;
    }
  }

  async function loadPrivateNetworkPolicy() {
    try {
      allowPrivateNetwork = await invoke<boolean>(
        "get_allow_private_tool_network",
      );
    } catch {
      allowPrivateNetwork = false;
    }
  }

  async function togglePrivateNetwork() {
    if (privateNetworkBusy) return;
    privateNetworkBusy = true;
    const next = !allowPrivateNetwork;
    try {
      await invoke("set_allow_private_tool_network", { allow: next });
      allowPrivateNetwork = next;
    } catch (e) {
      alert(String(e));
    } finally {
      privateNetworkBusy = false;
    }
  }

  async function toggleAutostart() {
    if (autostartBusy) return;
    autostartBusy = true;
    const next = !autostartEnabled;
    try {
      await invoke("set_autostart_enabled", { enabled: next });
      autostartEnabled = next;
    } catch (e) {
      alert(String(e));
    } finally {
      autostartBusy = false;
    }
  }

  async function saveOllamaUrl() {
    ollamaSaving = true;
    ollamaError = null;
    try {
      ollamaUrl = await invoke<string>("set_ollama_url", { url: ollamaUrl });
      ollamaSaved = true;
      setTimeout(() => { ollamaSaved = false; }, 2500);
      probeOllama(true);
    } catch (e: any) {
      ollamaError = String(e);
    } finally {
      ollamaSaving = false;
    }
  }

  async function probeOllama(silent = false) {
    if (!silent) ollamaProbing = true;
    else ollamaProbing = true;
    ollamaError = null;
    try {
      ollamaProbe = await invoke<any>("probe_ollama");
      const st = ensureUi("ollama");
      st.models = ollamaProbe?.count ?? 0;
    } catch (e: any) {
      ollamaError = String(e);
      ollamaProbe = null;
    } finally {
      ollamaProbing = false;
    }
  }

  // ── Global default model ──────────────────────────────────────────────────
  async function loadDefaultModel() {
    try {
      const res: any = await invoke("get_default_model");
      defaultProvider = res?.provider || "ollama";
      defaultModel = res?.model || "llama3.1";
      defaultSource = res?.source || "settings";
      loadDefaultModels(defaultProvider);
    } catch { /* compiled default stands */ }
  }

  async function loadDefaultModels(provider: string) {
    defaultLoadingModels = true;
    try {
      defaultModels = (await invoke<any[]>("fetch_provider_models", { provider })) || [];
      noteDiscovery(provider, defaultModels);
      if (defaultModels.length && !defaultModels.find((m: any) => m.id === defaultModel)) {
        const entry = catalog.find((p) => p.id === provider);
        defaultModel = entry?.default_model || defaultModels[0].id;
      }
    } catch {
      defaultModels = [];
    } finally {
      defaultLoadingModels = false;
    }
  }

  async function saveDefaultModel() {
    defaultSaving = true;
    try {
      await invoke("set_default_model", { provider: defaultProvider, model: defaultModel });
      defaultSource = "settings";
      defaultSaved = true;
      setTimeout(() => { defaultSaved = false; }, 2500);
    } catch (e: any) {
      alert(t("settings.alertDefaultFailed") + String(e));
    } finally {
      defaultSaving = false;
    }
  }

  // ── Default agent ───────────────────────────────────────────────────────
  async function loadDefaultAgent() {
    try {
      defaultAgent = await invoke<any>("get_default_agent");
    } catch {
      defaultAgent = null;
    }
  }

  async function loadLspConfig() {
    try {
      const config = await invoke<Record<string, unknown>>("get_lsp_config");
      lspConfigText = JSON.stringify(config, null, 2);
      lspConfigError = null;
    } catch (error) {
      lspConfigError = String(error);
    }
  }

  async function saveLspConfig() {
    if (lspConfigSaving) return;
    lspConfigSaving = true;
    lspConfigError = null;
    lspConfigNotice = "";
    try {
      const parsed = JSON.parse(lspConfigText || "{}");
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
        throw new Error("The language-server config must be a JSON object.");
      }
      const saved = await invoke<Record<string, unknown>>("set_lsp_config", {
        config: parsed,
      });
      lspConfigText = JSON.stringify(saved, null, 2);
      lspConfigNotice = "Language servers saved.";
    } catch (error) {
      lspConfigError = String(error);
    } finally {
      lspConfigSaving = false;
    }
  }

  async function restoreLspDefaults() {
    lspConfigText = "{}";
    await saveLspConfig();
  }

  async function saveDefaultAgent(botId: string) {
    if (!botId) return;
    defaultAgentSaving = true;
    defaultAgentError = null;
    try {
      defaultAgent = await invoke<any>("set_default_agent", { botId });
      window.dispatchEvent(new CustomEvent("bots-changed"));
    } catch (e) {
      defaultAgentError = String(e);
    } finally {
      defaultAgentSaving = false;
    }
  }

  async function createDefaultAgentHere() {
    defaultAgentSaving = true;
    defaultAgentError = null;
    try {
      defaultAgent = await invoke<any>("create_default_agent", {
        name: "The Raven",
        provider: defaultProvider,
        model: defaultModel,
      });
      window.dispatchEvent(new CustomEvent("bots-changed"));
    } catch (e) {
      defaultAgentError = String(e);
    } finally {
      defaultAgentSaving = false;
    }
  }

  async function loadBudget() {
    if (!budgetBotId) return;
    budgetState = null;
    try {
      const res: any = await invoke("get_bot_budget", { botId: budgetBotId });
      budgetState = res;
      const limit = res?.budget?.limit;
      budgetKind = limit?.kind || "unlimited";
      budgetMax = limit?.kind && limit.kind !== "unlimited" ? limit.max : null;
      budgetPeriod = res?.budget?.period || "total";
      budgetBehavior = res?.budget?.behavior || "hard_stop";
    } catch (e) { console.error("Failed to load budget:", e); }
  }

  async function saveBudget() {
    if (!budgetBotId) return;
    try {
      await invoke("set_bot_budget", {
        botId: budgetBotId, kind: budgetKind,
        max: budgetKind === "unlimited" ? 0 : Number(budgetMax || 0),
        period: budgetPeriod,
        behavior: budgetBehavior,
      });
      await loadBudget();
    } catch (e) { alert(t("settings.alertBudgetFailed") + String(e)); }
  }

  async function resetBudget() {
    if (!budgetBotId) return;
    try {
      await invoke("reset_bot_budget", { botId: budgetBotId });
      await loadBudget();
    } catch (e) { alert(t("settings.alertResetFailed") + String(e)); }
  }

  function saveUserAvatar(url: string, style: string) {
    userAvatarUrl = url;
    userAvatarStyle = style;
    localStorage.setItem("ravenbot_user_avatar", url);
    localStorage.setItem("ravenbot_user_avatar_style", style);
    window.dispatchEvent(new Event("user-avatar-changed"));
    showUserAvatarPicker = false;
  }

  function pickTheme(t: ThemeDefinition) {
    currentTheme = t;
    applyTheme(t.id);
  }

  let filteredProviders = $derived(
    searchQuery
      ? catalog.filter(p => {
          const q = searchQuery.toLowerCase().trim();
          return p.name.toLowerCase().includes(q) ||
            p.id.toLowerCase().includes(q) ||
            p.description.toLowerCase().includes(q) ||
            (q === "claude" && (p.id === "anthropic" || p.name.toLowerCase().includes("claude"))) ||
            (q === "grok" && (p.id === "xai" || p.name.toLowerCase().includes("grok"))) ||
            (q.includes("router") && (p.id === "openrouter" || p.name.toLowerCase().includes("openrouter"))) ||
            (q === "9 router" && p.id === "openrouter");
        })
      : catalog
  );

  let keyedProviders = $derived(catalog.filter((p) => !p.keyless && p.id !== "local"));
  let connectedCount = $derived(keyedProviders.filter((p) => hasKey(p.id)).length);
  let totalModels = $derived(
    catalog.reduce((sum, p) => {
      const n = ui[p.id]?.models;
      return sum + (n && n > 0 ? n : 0);
    }, 0)
  );
</script>

{#if open}
<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="fixed inset-0 z-50 flex items-center justify-center bg-[var(--scrim)] " onclick={(e) => { if (e.target === e.currentTarget) onClose(); }} onkeydown={(e) => { if (e.key === "Escape") onClose(); }} role="dialog" aria-modal="true" aria-label={t("settings.title")} tabindex="-1">
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div role="document" class="modal-panel w-[95vw] max-w-[1400px] h-[92vh] flex overflow-hidden" onclick={(e) => e.stopPropagation()}>

    <!-- ── Left Sidebar Navigation ─────────────────────────────────────────── -->
    <div class="w-64 shrink-0 border-r flex flex-col" style="border-color: {currentTheme.borderHex}; background-color: {currentTheme.cardHex}cc;">
      <!-- Logo / Header -->
      <div class="p-5 border-b" style="border-color: {currentTheme.borderHex};">
        <div class="flex items-center gap-3">
          <div class="size-10 rounded-xl flex items-center justify-center border" style="background-color: {currentTheme.primaryColor}25; border-color: {currentTheme.primaryColor}50;">
            <Settings class="size-5" style="color: {currentTheme.accentColor};" />
          </div>
          <div>
            <h2 class="font-bold text-sm text-[var(--text-primary)]">{t("settings.title")}</h2>
            <p class="text-[11px] text-[var(--text-muted)] font-mono">RAVENBOT v{packageJson.version}</p>
          </div>
        </div>
      </div>

      <!-- Navigation search -->
      <div class="px-3 pt-3">
        <div class="relative">
          <Search class="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-[var(--text-muted)]" />
          <Input
            bind:value={sectionQuery}
            type="search"
            aria-label={t("palette.settingsSearch")}
            placeholder={t("palette.settingsSearch")}
            class="h-8 pl-8 text-xs"
          />
        </div>
      </div>

      <!-- Navigation -->
      <nav class="flex-1 overflow-y-auto no-scrollbar p-3 space-y-1">
        {#each filteredSections as section}
          {@const SectionIcon = section.icon}
          <button
            type="button"
            class="w-full flex items-center gap-3 px-3 py-2.5 rounded-xl text-left transition-all cursor-pointer {activeSection === section.id ? 'bg-[var(--surface-3)] text-[var(--text-primary)] shadow-lg' : 'text-[var(--text-tertiary)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-3)]'}"
            onclick={() => selectSection(section.id)}
            aria-pressed={activeSection === section.id}
          >
            <SectionIcon class="size-4 {section.color || ''}" />
            <span class="text-sm font-medium flex-1">{section.label}</span>
            <!--
              The count badge sits on `--surface-3`, the *hover* surface, where
              9px `--text-tertiary` measures 4.25:1 — under the 4.5:1 body-text
              floor at that size. `--surface-2` is OpenBot's raised row and is
              the right surface for a badge anyway; moving it there fixes the
              ratio without brightening the ramp everywhere.
            -->
            {#if section.id === "providers"}
              <span class="text-[11px] font-mono px-1.5 py-0.5 rounded-full bg-[var(--surface-2)] text-[var(--text-tertiary)]">{providersBadge}</span>
            {:else if section.badge}
              <span class="text-[11px] font-mono px-1.5 py-0.5 rounded-full bg-[var(--surface-2)] text-[var(--text-tertiary)]">{section.badge}</span>
            {/if}
            {#if activeSection === section.id}
              <ChevronRight class="size-3 text-[var(--text-muted)]" />
            {/if}
          </button>
        {/each}
        {#if filteredSections.length === 0}
          <div class="px-3 py-4 text-center">
            <p class="text-[11px] font-medium text-[var(--text-secondary)]">{t("palette.noSettingsMatch")}</p>
            <p class="mt-0.5 text-[11px] text-[var(--text-muted)]">{t("palette.noSettingsMatchHint")}</p>
          </div>
        {/if}
      </nav>

      <!--
        System status.

        Three numbers and a timestamp, because a snapshot without one is
        indistinguishable from a stale one — and this is the strip that stays on
        screen for the whole session. The counts are what the reviewer liked
        about it and they have not changed; what was missing was the third
        question, which is always "and how old is this?".

        Relabelled rather than added to, because "Connected 2 / 16" and
        "Connections 2 / 16" are the same fact and the shorter name leaves room
        for the timestamp on the same row width.
      -->
      <div class="p-4 border-t space-y-2" style="border-color: {currentTheme.borderHex};">
        <span class="block text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
          {t("settings.systemStatus")}
        </span>
        <div class="flex items-center justify-between text-[11px] font-mono text-[var(--text-tertiary)]">
          <span>{t("settings.connections")}</span>
          <span class="text-success">{connectedCount} / {keyedProviders.length}</span>
        </div>
        <div class="flex items-center justify-between text-[11px] font-mono text-[var(--text-tertiary)]">
          <span>{t("settings.models")}</span>
          <span class="text-[var(--brand-text)]">{totalModels}</span>
        </div>
        <div class="flex items-center justify-between text-[11px] font-mono text-[var(--text-tertiary)]">
          <span>{t("settings.lastChecked")}</span>
          <span class="text-[var(--text-secondary)]">{statusLabel}</span>
        </div>
        <!--
          A full-width action that was 15px tall. WCAG 2.2 asks 24x24 of any
          pointer target, and a full-width strip is easy to hit — it just needs
          the padding to be honest about that. It also reflects the loading
          state, which it did not before: a status strip whose refresh button
          gives no feedback while the thing it refreshes is in flight is worse
          than one without a button.
        -->
        <button type="button" onclick={loadConfiguredProviders} disabled={isLoadingConfigured}
          class="w-full py-1.5 mt-1 text-[11px] text-[var(--brand-text)] hover:text-[var(--brand-text)] flex items-center justify-center gap-1 cursor-pointer rounded-md transition-colors hover:bg-[var(--brand-soft)] disabled:opacity-60 disabled:cursor-default">
          <RefreshCw class={cn("size-3.5", isLoadingConfigured && "animate-spin")} />
          {isLoadingConfigured ? t("connector.syncing") : t("settings.refreshStatus")}
        </button>
      </div>
    </div>

    <!-- ── Main Content Area ───────────────────────────────────────────────── -->
    <div class="flex-1 flex flex-col min-w-0 overflow-hidden">
      <!-- Top Header Bar with Close Button -->
      <div class="h-12 px-6 border-b flex items-center justify-between shrink-0" style="border-color: {currentTheme.borderHex}; background-color: {currentTheme.cardHex}80;">
        <div class="flex items-center gap-2">
          <span class="text-xs font-mono uppercase tracking-wider text-[var(--text-muted)]">{t("settings.title")}</span>
          <span class="text-[var(--text-muted)]">/</span>
          <span class="text-xs font-bold text-[var(--text-primary)] capitalize">{navSections.find(s => s.id === activeSection)?.label || activeSection}</span>
        </div>
        <button
          type="button"
          class="size-8 rounded-xl border border-[var(--hairline)] bg-[var(--surface-2)] hover:bg-[var(--surface-3)] flex items-center justify-center text-[var(--text-tertiary)] hover:text-[var(--text-primary)] transition-colors cursor-pointer"
          onclick={onClose}
          aria-label={t("settings.close")}
          title={t("settings.close")}
        >
          <X class="size-4" />
        </button>
      </div>

      <!-- Section: Providers -->
      {#if activeSection === "providers"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-4xl mx-auto space-y-6">
            <!-- Header -->
            <div>
              <h3 class="text-lg font-bold text-[var(--text-primary)] flex items-center gap-2">
                <Key class="size-5 text-[var(--brand-text)]" /> {t("settings.providerKeys")}
              </h3>
              <p class="text-sm text-[var(--text-tertiary)] mt-1">{t("settings.providerKeysDesc")}</p>
            </div>

            <!-- Search + Actions -->
            <div class="flex items-center gap-3">
              <div class="relative flex-1">
                <Input bind:value={searchQuery} aria-label={t("settings.searchProviders")} placeholder={t("settings.searchProviders")} class="h-9 pl-8 text-sm" />
                <svg class="absolute left-2.5 top-1/2 -translate-y-1/2 size-4 text-[var(--text-muted)]" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M21 21l-6-6m2-5a7 7 0 11-14 0 7 7 0 0114 0z"/></svg>
              </div>
              <Button size="sm" variant="outline" class="h-9 gap-1.5 text-xs border-[var(--hairline-strong)]" onclick={testAllProviders} disabled={connectedCount === 0}>
                <Zap class="size-3.5" /> {t("settings.testAll")}
              </Button>
              <Button size="sm" variant="outline" class="h-9 gap-1.5 text-xs border-[var(--hairline-strong)]" onclick={loadConfiguredProviders}>
                <RefreshCw class="size-3.5" /> {t("settings.refresh")}
              </Button>
            </div>

            <!-- Provider Cards Grid (keyed providers; Ollama lives in Local AI) -->
            <div class="grid grid-cols-2 gap-4">
              {#each filteredProviders.filter((p) => p.id !== "ollama" && p.id !== "local") as ps (ps.id)}
                {@const st = ui[ps.id] || defaultUi()}
                {@const connected = hasKey(ps.id)}
                <div id={`provider-${ps.id}`} class="rounded-2xl border p-4 transition-all hover:shadow-lg {focusProvider === ps.id ? 'ring-2 ring-[var(--brand)] border-[var(--brand)]' : connected ? 'border-success/30 bg-success/10' : 'border-[var(--hairline)] bg-card/60'}">
                  <div class="flex items-start justify-between mb-3">
                    <div class="flex items-center gap-2">
                      <span class="text-lg">{ps.icon}</span>
                      <div>
                        <h4 class="text-sm font-bold text-[var(--text-primary)]">{ps.name}</h4>
                        <p class="text-[11px] text-[var(--text-muted)]">{ps.description}</p>
                      </div>
                    </div>
                    <div class="flex items-center gap-1">
                      {#if connected}
                        <Wifi class="size-3.5 text-success" />
                      {:else}
                        <WifiOff class="size-3.5 text-[var(--text-muted)]" />
                      {/if}
                    </div>
                  </div>

                  <!-- Status badges -->
                  <div class="flex items-center gap-2 mb-3">
                    {#if st.saved}
                      <span class="text-[11px] text-success font-bold flex items-center gap-0.5 bg-success/10 px-1.5 py-0.5 rounded-full"><Check class="size-2.5" /> {t("settings.saved")}</span>
                    {:else if connected}
                      <span class="text-[11px] text-success font-mono bg-success/10 px-1.5 py-0.5 rounded-full">{t("settings.connected")}</span>
                    {:else}
                      <span class="text-[11px] text-[var(--text-tertiary)] font-mono bg-[var(--surface-2)] px-1.5 py-0.5 rounded-full">{t("settings.notConfigured")}</span>
                    {/if}
                    {#if st.models !== null && st.models >= 0}
                      <span class="text-[11px] text-[var(--brand-text)] font-mono bg-[var(--brand-soft)] px-1.5 py-0.5 rounded-full">{t("settings.modelsCount", { n: st.models })}</span>
                    {:else if st.models === -1}
                      <span class="text-[11px] text-danger font-mono bg-danger/10 px-1.5 py-0.5 rounded-full">{t("settings.failed")}</span>
                    {/if}
                  </div>

                  <!-- Key input -->
                  <div class="flex gap-2">
                    <div class="relative flex-1">
                      <Input type={st.show ? "text" : "password"} bind:value={ui[ps.id].key} placeholder={ps.key_placeholder} class="pr-9 h-8 text-xs font-mono" />
                      <!--
                        The reveal toggle is the only way to check what you just
                        pasted, so it needs a name — a screen reader announcing
                        "button" for the control that shows your API key is not
                        a detail. It was 14×14, which is also below the 24×24
                        WCAG 2.2 floor, so the hit area is padded out to 24
                        while the icon stays 14 and the field stays the same
                        size. The padding is negative on the right to keep the
                        icon where it was rather than shifting it inward.
                      -->
                      <button
                        type="button"
                        class="absolute right-0 top-1/2 -translate-y-1/2 grid place-items-center size-6 text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                        onclick={() => ui[ps.id].show = !ui[ps.id].show}
                        aria-label={st.show ? t("settings.hideApiKey") : t("settings.showApiKey")}
                        aria-pressed={st.show}
                        title={st.show ? t("settings.hideApiKey") : t("settings.showApiKey")}
                      >
                        {#if st.show}<EyeOff class="size-3.5" />{:else}<Eye class="size-3.5" />{/if}
                      </button>
                    </div>
                    <!--
                      Three icon-only buttons in a row. `title` does supply an
                      accessible name, but only as a last resort — it is not
                      reliably announced, it does not survive being read by a
                      screen reader in browse mode, and it disappears the moment
                      the pointer moves away. For the row that saves, tests and
                      *deletes an API key*, "button" is not a name. All three get
                      an explicit one, including which provider they act on,
                      because there are eight of these rows on screen at once.
                    -->
                    <Button size="sm" class="h-8 gap-1 text-[11px] px-3" onclick={() => saveKey(ps.id)} disabled={!st.key.trim()} aria-label={`${t("ui.save")} — ${ps.name}`} title={t("ui.save")}>
                      <Save class="size-3" />
                    </Button>
                    {#if connected}
                      <Button size="sm" variant="ghost" class="h-8 px-2 text-[var(--text-tertiary)] hover:text-[var(--text-primary)]" onclick={() => testProvider(ps.id)} title={t("settings.testConnection")} aria-label={`${t("settings.testConnection")} — ${ps.name}`}>
                        {#if st.testing}<Loader2 class="size-3.5 animate-spin" />{:else}<Zap class="size-3.5" />{/if}
                      </Button>
                      <Button size="sm" variant="ghost" class="h-8 px-2 text-[var(--text-muted)] hover:text-danger" onclick={() => clearKey(ps.id)} title={t("settings.removeKey")} aria-label={`${t("settings.removeKey")} — ${ps.name}`}>
                        <Trash2 class="size-3.5" />
                      </Button>
                    {/if}
                  </div>
                  {#if st.saveError}
                    <p class="text-[11px] text-danger mt-2">{st.saveError}</p>
                  {/if}

                  <!-- Provider rules: env-var fallback the runtime also reads -->
                  {#if ps.key_env}
                    <p class="text-[11px] font-mono text-[var(--text-muted)] mt-1.5" title={t("settings.envHintTitle")}>
                      env: {ps.key_env}
                    </p>
                  {/if}

                  <!-- Get key link -->
                  {#if !connected && ps.key_url}
                    <button type="button" onclick={() => openExternal(ps.key_url)} class="inline-flex items-center gap-1 text-[11px] text-[var(--brand-text)] hover:text-[var(--brand-text)] mt-2 cursor-pointer">
                      {t("settings.getApiKey")} <ExternalLink class="size-2.5" />
                    </button>
                  {/if}
                </div>
              {/each}
              {#if filteredProviders.filter((p) => p.id !== "ollama" && p.id !== "local").length === 0}
                <div class="col-span-2 text-center py-10 rounded-2xl border border-dashed border-[var(--hairline)] bg-[var(--surface-2)]/50">
                  <Key class="size-8 mx-auto text-[var(--text-muted)] mb-2 opacity-60" />
                  <p class="text-sm font-semibold text-[var(--text-secondary)]">{t("settings.noProvidersMatch", { q: searchQuery })}</p>
                  <p class="text-xs text-[var(--text-muted)] mt-1">{t("settings.availableLabel")}: {catalog.map((p) => p.name).join(", ")}</p>
                </div>
              {/if}
            </div>
            <!-- Custom providers (P8): any OpenAI/Anthropic/Ollama-compatible endpoint -->
            <div class="rounded-2xl border border-[var(--hairline)] bg-card/60 p-4 space-y-3">
              <div class="flex items-center justify-between gap-3">
                <div>
                  <h4 class="text-sm font-bold text-[var(--text-primary)] flex items-center gap-2">
                    <Plug class="size-4 text-[var(--brand-text)]" /> {t("settings.customProviders")}
                  </h4>
                  <p class="text-[11px] text-[var(--text-muted)] mt-0.5">{t("settings.customProvidersDesc")}</p>
                </div>
                <Button size="sm" class="h-8 gap-1.5 text-xs" onclick={() => openCustomDialog()}>
                  <Plus class="size-3.5" /> {t("settings.addProvider")}
                </Button>
              </div>
              {#each customProviders as cp (cp.id)}
                <div class="flex items-center gap-3 rounded-xl border border-[var(--hairline)] bg-[var(--surface-2)]/60 px-3 py-2">
                  <div class="min-w-0 flex-1">
                    <p class="text-xs font-semibold text-[var(--text-primary)] truncate">
                      {cp.display_name}
                      <span class="text-[11px] font-mono text-[var(--text-muted)]">· {cp.id}</span>
                    </p>
                    <p class="text-[11px] font-mono text-[var(--text-muted)] truncate">{cp.base_url}</p>
                  </div>
                  <span class="text-[11px] font-mono px-1.5 py-0.5 rounded-full bg-[var(--surface-2)] text-[var(--text-tertiary)] shrink-0">{cp.kind}</span>
                  {#if !cp.supports_tools}
                    <span class="text-[11px] font-mono px-1.5 py-0.5 rounded-full bg-warning/15 text-warning shrink-0">{t("model.noToolsShort")}</span>
                  {/if}
                  {#if cp.has_key}
                    <span class="text-[11px] font-mono px-1.5 py-0.5 rounded-full bg-success/10 text-success shrink-0">{t("settings.keySet")}</span>
                  {/if}
                  <button type="button" class="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer p-1" aria-label={t("settings.editProvider")} title={t("settings.editProvider")} onclick={() => openCustomDialog(cp)}>
                    <Settings class="size-3.5" />
                  </button>
                  <button type="button" class="text-[var(--text-muted)] hover:text-danger cursor-pointer p-1" aria-label={t("settings.deleteProvider")} title={t("settings.deleteProvider")} onclick={() => deleteCustomProvider(cp)}>
                    <Trash2 class="size-3.5" />
                  </button>
                </div>
              {:else}
                <p class="text-[11px] text-[var(--text-muted)] text-center py-2">{t("settings.customEmpty")}</p>
              {/each}
              {#if customTestResult}
                <p class="text-[11px] font-mono text-[var(--text-tertiary)] break-words">{customTestResult}</p>
              {/if}
            </div>
            <!--
              An inline link inside a sentence. An inline link is WCAG's one
              exception to the 24×24 target floor, so the *text* keeps its size
              — but the target is padded out vertically with a negative margin
              so the hit area reaches 24px without the line above or below
              moving. It also needs a name of its own: the sentence around it
              otherwise becomes this button's label, which is a 60-character
              description of "Local AI".
            -->
            <p class="text-[11px] text-[var(--text-muted)]">{t("settings.ollamaKeylessA")} <button type="button" class="inline-flex items-center h-6 -my-1.5 px-0.5 text-[var(--brand-text)] hover:text-[var(--brand-text)] cursor-pointer underline underline-offset-2 decoration-[var(--brand-text)]/40 hover:decoration-[var(--brand-text)] rounded-sm transition-colors hover:bg-[var(--brand-soft)]" onclick={() => activeSection = "local"} aria-label={t("settings.navLocal")}>{t("settings.navLocal")}</button>{t("settings.ollamaKeylessB")}</p>
          </div>
        </div>

        <!-- Custom provider add/edit dialog -->
        <Dialog.Root open={showCustomDialog} onOpenChange={(o) => (showCustomDialog = o)}>
          <Dialog.Content class="sm:max-w-lg bg-[var(--surface-1)] border border-[var(--brand)]/30 rounded-xl p-6 text-[var(--text-primary)] no-scrollbar max-h-[85vh] overflow-y-auto">
            <Dialog.Header class="pb-3">
              <Dialog.Title class="text-base font-bold flex items-center gap-2">
                <Plug class="size-4 text-[var(--brand-text)]" />
                {customEditing ? t("settings.editProvider") : t("settings.addProvider")}
              </Dialog.Title>
              <Dialog.Description class="text-xs text-[var(--text-tertiary)]">{t("settings.customProvidersDesc")}</Dialog.Description>
            </Dialog.Header>
            <div class="space-y-3">
              <div class="grid grid-cols-2 gap-3">
                <div class="space-y-1">
                  <Label for="cp-display" class="text-[11px] font-mono uppercase text-[var(--text-muted)]">{t("settings.displayName")}</Label>
                  <Input id="cp-display" bind:value={customForm.display_name} placeholder="LM Studio" class="h-8 text-xs" />
                </div>
                <div class="space-y-1">
                  <Label class="text-[11px] font-mono uppercase text-[var(--text-muted)]">{t("settings.kindLabel")}</Label>
                  <SimpleSelect
                    value={customForm.kind}
                    options={[
                      { value: "openai", label: t("settings.kindOpenai") },
                      { value: "anthropic", label: t("settings.kindAnthropic") },
                      { value: "ollama", label: t("settings.kindOllama") },
                    ]}
                    onValueChange={(v) => (customForm.kind = v)}
                  />
                </div>
              </div>
              <div class="space-y-1">
                <Label for="cp-baseurl" class="text-[11px] font-mono uppercase text-[var(--text-muted)]">{t("settings.baseUrl")}</Label>
                <Input id="cp-baseurl" bind:value={customForm.base_url} placeholder="http://192.168.1.10:1234/v1" class="h-8 text-xs font-mono" />
              </div>
              <div class="grid grid-cols-2 gap-3">
                <div class="space-y-1">
                  <Label for="cp-model" class="text-[11px] font-mono uppercase text-[var(--text-muted)]">{t("settings.defaultModel")}</Label>
                  <Input id="cp-model" bind:value={customForm.default_model} placeholder="qwen/qwen3-8b" class="h-8 text-xs font-mono" />
                </div>
                <div class="space-y-1">
                  <Label for="cp-key" class="text-[11px] font-mono uppercase text-[var(--text-muted)]">{t("settings.apiKeyWriteOnly")}</Label>
                  <Input id="cp-key" type="password" bind:value={customForm.api_key} placeholder={customEditing ? t("settings.apiKeyKeepBlank") : "sk-..."} class="h-8 text-xs font-mono" />
                </div>
              </div>
              <label class="flex items-center gap-2 text-xs text-[var(--text-secondary)] cursor-pointer select-none">
                <input type="checkbox" class="size-3.5 accent-[var(--brand)]" bind:checked={customForm.supports_tools} />
                {t("settings.supportsTools")}
              </label>
              {#if customError}
                <p role="alert" class="text-[11px] text-danger break-words">{customError}</p>
              {/if}
              <div class="flex items-center gap-2 pt-2">
                {#if customEditing}
                  <Button size="sm" variant="outline" class="h-8 gap-1.5 text-xs border-[var(--hairline-strong)]" onclick={() => testCustomProvider(customEditing)} disabled={customTesting}>
                    {#if customTesting}<Loader2 class="size-3.5 animate-spin" />{:else}<Zap class="size-3.5" />{/if} {t("settings.testConnection")}
                  </Button>
                {/if}
                <div class="flex gap-2 ml-auto">
                  <Button size="sm" variant="ghost" class="h-8 text-xs" onclick={() => (showCustomDialog = false)}>{t("settings.cancel")}</Button>
                  <Button size="sm" class="h-8 gap-1.5 text-xs" onclick={saveCustomProvider} disabled={customSaving || !customForm.display_name.trim() || !customForm.base_url.trim()}>
                    {#if customSaving}<Loader2 class="size-3 animate-spin" />{:else}<Save class="size-3" />{/if} {t("settings.save")}
                  </Button>
                </div>
              </div>
            </div>
          </Dialog.Content>
        </Dialog.Root>
      {/if}

      <!-- Section: Connectors -->
      {#if activeSection === "connectors"}
        <div class="flex-1 overflow-y-auto no-scrollbar">
          <ConnectorCenter {bots} />
        </div>
      {/if}

      <!-- Section: Local skills -->
      {#if activeSection === "skills"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-5xl mx-auto">
            <LocalSkillsPanel onClose={onClose} />
          </div>
        </div>
      {/if}

      <!-- Section: Model Manager -->
      {#if activeSection === "agent"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-4xl mx-auto space-y-6">
            <div>
              <h3 class="text-lg font-bold text-[var(--text-primary)] flex items-center gap-2">
                <Bot class="size-5 text-[var(--brand-text)]" /> {t("settings.navDefaultAgent")}
              </h3>
              <p class="text-sm text-[var(--text-tertiary)] mt-1">
                The Raven is the primary assistant and the agent that designs new offices.
                Set it up once after login; you can replace it with any existing agent later.
              </p>
            </div>
            <!-- Default agent -->
            <div class="p-4 rounded-2xl border border-[var(--hairline)] bg-card/60 space-y-3">
              <div class="flex items-start justify-between gap-3">
                <div class="min-w-0">
                  <h4 class="text-sm font-bold text-[var(--text-primary)]">The Raven — default agent</h4>
                  <p class="text-[11px] text-[var(--text-muted)] leading-relaxed">
                    The agent that leads the fleet and designs each new office from its name and
                    mission, using only the skills, connectors, and plugins installed here.
                  </p>
                </div>
                <span class="size-8 rounded-xl bg-[var(--brand-soft)] border border-[var(--brand)]/30 flex items-center justify-center text-[var(--brand-text)] shrink-0">
                  <Bot class="size-4" />
                </span>
              </div>

              {#if defaultAgent}
                <div class="flex items-center gap-2 rounded-xl bg-[var(--surface-2)] border border-[var(--hairline)] px-3 py-2 min-w-0">
                  <span class="size-7 rounded-lg bg-[var(--surface-3)] flex items-center justify-center shrink-0">
                    <Bot class="size-3.5 text-[var(--brand-text)]" />
                  </span>
                  <div class="min-w-0">
                    <div class="text-xs font-bold text-[var(--text-primary)] truncate">{defaultAgent.name}</div>
                    <div class="text-[11px] font-mono text-[var(--text-muted)] truncate">
                      {defaultAgent.config?.model_provider}/{defaultAgent.config?.model_id}
                    </div>
                  </div>
                </div>
              {:else}
                <p class="text-[11px] text-warning leading-snug">
                  No default agent set. New offices fall back to the default model and an anonymous designer.
                </p>
              {/if}

              <div class="flex items-center gap-2">
                <Select.Root type="single" value={defaultAgent?.id ?? ""} onValueChange={(v) => v && saveDefaultAgent(v)}>
                  <Select.Trigger class="flex-1 min-w-0 h-9 rounded-xl bg-[var(--surface-2)] border border-[var(--hairline)] hover:border-[var(--hairline-strong)] px-3 flex items-center justify-between text-xs cursor-pointer">
                    <span class="truncate {defaultAgent ? 'text-[var(--text-secondary)]' : 'text-[var(--text-muted)]'}">
                      {defaultAgent?.name ?? "Choose an existing agent"}
                    </span>
                    <ChevronDown class="size-4 text-[var(--text-muted)] shrink-0" />
                  </Select.Trigger>
                  <Select.Content class="max-h-72">
                    {#each bots as b (b.id)}
                      <Select.Item value={b.id} class="text-xs">
                        {b.name}{b.is_orchestrator ? " · lead" : ""}
                      </Select.Item>
                    {/each}
                  </Select.Content>
                </Select.Root>
                <Button
                  size="sm"
                  variant="outline"
                  class="h-9 gap-1.5 text-xs border-[var(--hairline-strong)] shrink-0"
                  onclick={createDefaultAgentHere}
                  disabled={defaultAgentSaving}
                >
                  {#if defaultAgentSaving}<Loader2 class="size-3 animate-spin" />{:else}<Sparkles class="size-3" />{/if}
                  Create The Raven
                </Button>
              </div>
              {#if defaultAgentError}
                <p class="text-[11px] text-danger leading-snug">{defaultAgentError}</p>
              {/if}
            </div>

          </div>
        </div>
      {/if}

      {#if activeSection === "models"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-4xl mx-auto space-y-6">
            <div>
              <h3 class="text-lg font-bold text-[var(--text-primary)] flex items-center gap-2">
                <Cpu class="size-5 text-warning" /> {t("settings.navModels")}
              </h3>
              <p class="text-sm text-[var(--text-tertiary)] mt-1">{t("settings.modelsDesc")}</p>
            </div>

            <!-- Summary -->
            <div class="grid grid-cols-4 gap-3">
              <div class="p-3 rounded-xl bg-[var(--brand-soft)] border border-[var(--brand)]/25 text-center">
                <span class="text-2xl font-bold text-[var(--brand-text)] block">{connectedCount}</span>
                <span class="text-[11px] text-[var(--text-muted)] font-mono uppercase">{t("settings.connected")}</span>
              </div>
              <div class="p-3 rounded-xl bg-warning/10 border border-warning/20 text-center">
                <span class="text-2xl font-bold text-warning block">{totalModels}</span>
                <span class="text-[11px] text-[var(--text-muted)] font-mono uppercase">{t("settings.totalModels")}</span>
              </div>
              <div class="p-3 rounded-xl bg-success/10 border border-success/20 text-center">
                <span class="text-2xl font-bold text-success block">{Object.values(discoveredModels).flat().filter(m => m.is_free).length}</span>
                <span class="text-[11px] text-[var(--text-muted)] font-mono uppercase">{t("settings.freeModels")}</span>
              </div>
              <div class="p-3 rounded-xl bg-[var(--brand-soft)] border border-[var(--brand)]/25 text-center">
                <span class="text-2xl font-bold text-[var(--brand-text)] block">{Object.values(discoveredModels).flat().filter(m => m.supports_vision).length}</span>
                <span class="text-[11px] text-[var(--text-muted)] font-mono uppercase">{t("settings.vision")}</span>
              </div>
            </div>

            <!-- Actions -->
            <div class="flex items-center gap-3">
              <Button size="sm" class="gap-1.5 text-xs" onclick={testAllProviders} disabled={connectedCount === 0}>
                <Zap class="size-3.5" /> {t("settings.discoverAll")}
              </Button>
              <Button size="sm" variant="outline" class="gap-1.5 text-xs border-[var(--hairline-strong)]" onclick={() => { discoveredModels = {}; totalDiscovered = 0; }}>
                <Trash2 class="size-3.5" /> {t("settings.clear")}
              </Button>
            </div>

            <!-- Default model for new agents -->
            <div class="p-4 rounded-2xl border border-[var(--hairline)] bg-card/60 space-y-3">
              <div class="flex items-center justify-between">
                <div>
                  <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.defaultForNew")}</h4>
                  <p class="text-[11px] text-[var(--text-muted)]">{t("settings.defaultDesc", { source: defaultSource })}</p>
                </div>
                {#if defaultSaved}
                  <span class="text-[11px] text-success font-bold flex items-center gap-1 bg-success/10 px-2 py-1 rounded-full"><Check class="size-3" /> {t("settings.saved")}</span>
                {/if}
              </div>
              <ModelPicker
                providers={catalog.filter((p) => p.id !== "local")}
                provider={defaultProvider}
                model={defaultModel}
                models={defaultModels.length
                  ? defaultModels.map((m: any) => ({ id: m.id, name: m.name || m.id, is_free: m.is_free, supports_vision: m.supports_vision }))
                  : (catalog.find((p) => p.id === defaultProvider)?.fallback_models ?? [])}
                configured={configuredProviders}
                loading={defaultLoadingModels}
                onSelectProvider={(id: string) => { defaultProvider = id; loadDefaultModels(id); }}
                onSelectModel={(id: string) => (defaultModel = id)}
                onRefresh={() => loadDefaultModels(defaultProvider)}
                heightClass="max-h-[18rem]"
              />
              {#if defaultModel && defaultFacts}
                <p class="text-[11px] font-mono text-[var(--text-tertiary)]">
                  <span class="text-[var(--brand-text)]">{defaultProvider}/{defaultModel}</span> · {defaultFacts}
                </p>
              {/if}
              <div class="flex justify-end">
                <Button size="sm" class="h-8 gap-1.5 text-xs" onclick={saveDefaultModel} disabled={defaultSaving}>
                  {#if defaultSaving}<Loader2 class="size-3 animate-spin" />{:else}<Save class="size-3" />{/if} {t("settings.saveDefault")}
                </Button>
              </div>
            </div>

            <!-- Discovered models by provider -->
            {#each Object.entries(discoveredModels) as [providerId, models]}
              {#if models.length > 0}
                {@const entry = catalog.find((p) => p.id === providerId)}
                <div class="rounded-2xl border border-[var(--hairline)] bg-card/60 overflow-hidden">
                  <div class="px-4 py-3 border-b border-[var(--hairline)] flex items-center justify-between">
                    <div class="flex items-center gap-2">
                      <span class="text-lg">{entry?.icon || '🔌'}</span>
                      <h4 class="text-sm font-bold text-[var(--text-primary)]">{entry?.name || providerId}</h4>
                      <span class="text-[11px] font-mono text-[var(--text-muted)]">{t("settings.modelsCount", { n: models.length })}</span>
                    </div>
                  </div>
                  <div class="p-3 max-h-64 overflow-y-auto no-scrollbar">
                    <div class="grid grid-cols-2 gap-2">
                      {#each models as model}
                        {@const facts = modelSummary(model)}
                        <div class="flex items-center justify-between gap-2 p-2 rounded-lg bg-[var(--surface-2)] text-xs">
                          <div class="flex items-center gap-2 min-w-0">
                            <span class="min-w-0">
                              <span class="block truncate text-[var(--text-secondary)]">{model.name || model.id}</span>
                              {#if facts}
                                <span class="block text-[11px] font-mono text-[var(--text-muted)] truncate">{facts}</span>
                              {/if}
                            </span>
                          </div>
                          <div class="flex items-center gap-1 shrink-0">
                            {#if model.is_free}
                              <span class="text-[11px] text-success bg-success/10 px-1 py-0.5 rounded">{t("settings.free")}</span>
                            {/if}
                            {#if model.supports_vision}
                              <span class="text-[11px] text-[var(--brand-text)] bg-[var(--brand-soft)] px-1 py-0.5 rounded">{t("settings.vision")}</span>
                            {/if}
                            {#if model.supports_tools}
                              <span class="text-[11px] text-[var(--text-tertiary)] bg-[var(--surface-2)] border border-[var(--hairline)] px-1 py-0.5 rounded">{t("model.tools")}</span>
                            {/if}
                          </div>
                        </div>
                      {/each}
                    </div>
                  </div>
                </div>
              {/if}
            {:else}
              <div class="text-center py-12 text-[var(--text-muted)]">
                <Cpu class="size-12 mx-auto mb-3 text-[var(--text-muted)]" />
                <p class="text-sm">{t("settings.noModels")}</p>
                <p class="text-xs mt-1">{t("settings.noModelsHint")}</p>
              </div>
            {/each}
          </div>
        </div>
      {/if}

      <!-- Section: Budgets -->
      {#if activeSection === "budgets"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-3xl mx-auto space-y-6">
            <div>
              <h3 class="text-lg font-bold text-[var(--text-primary)] flex items-center gap-2">
                <DollarSign class="size-5 text-success" /> {t("settings.agentBudgets")}
              </h3>
              <p class="text-sm text-[var(--text-tertiary)] mt-1">{t("settings.budgetsDesc")}</p>
            </div>

            <div class="p-5 rounded-2xl border bg-card/60" style="border-color: {currentTheme.borderHex};">
              <div class="mb-4">
                <Select.Root type="single" value={budgetBotId} onValueChange={(v) => (budgetBotId = v ?? "")}>
                  <Select.Trigger class="w-full h-9 rounded-xl bg-[var(--surface-2)] border border-[var(--hairline)] hover:border-[var(--hairline-strong)] px-3 flex items-center justify-between text-sm cursor-pointer">
                    <span class={budgetBotId ? "text-[var(--text-secondary)]" : "text-[var(--text-muted)]"}>
                      {budgetBotId
                        ? (bots.find((b) => b.id === budgetBotId)?.name ?? t("settings.selectAgent"))
                        : t("settings.selectAgent")}
                    </span>
                    <ChevronDown class="size-4 text-[var(--text-muted)] shrink-0" />
                  </Select.Trigger>
                  <Select.Content class="max-h-72">
                    {#each bots as b (b.id)}
                      <Select.Item value={b.id} class="text-xs">{b.name}</Select.Item>
                    {/each}
                  </Select.Content>
                </Select.Root>
              </div>

              {#if budgetBotId && budgetState}
                <div class="space-y-4">
                  <div class="flex items-center justify-between text-sm">
                    <span class="text-[var(--text-tertiary)]">{t("settings.tokensUsed")}</span>
                    <span class="font-mono text-[var(--text-primary)]">{budgetState.tokens_used.toLocaleString()}</span>
                  </div>
                  <div class="flex items-center justify-between text-sm">
                    <span class="text-[var(--text-tertiary)]">{t("thread.cost")}</span>
                    <span class="font-mono text-[var(--text-primary)]">${budgetState.cost_used.toFixed(4)}</span>
                  </div>
                  <div class="h-2 rounded-full bg-[var(--surface-0)] overflow-hidden">
                    <div class="h-full rounded-full transition-all {budgetState.should_warn ? 'bg-warning' : budgetState.allowed ? 'bg-success' : 'bg-danger'}" style="width: {Math.min(budgetState.percentage_used, 100)}%"></div>
                  </div>
                  <p class="text-xs text-[var(--text-muted)]">{t("settings.pctUsed", { pct: budgetState.percentage_used.toFixed(0) })}{budgetState.allowed ? '' : ' — ' + t("settings.blocked")}</p>
                  {#if budgetState.should_warn && budgetState.allowed}
                    <p class="text-xs text-[var(--text-warning)]">{t("settings.budgetWarning")}</p>
                  {/if}

                  <div class="grid grid-cols-2 gap-3 pt-3 border-t" style="border-color: {currentTheme.borderHex};">
                    <SimpleSelect
                      value={budgetKind}
                      options={[
                        { value: "unlimited", label: t("settings.noLimit") },
                        { value: "tokens", label: t("settings.maxTokens") },
                        { value: "cost", label: t("settings.maxCost") },
                      ]}
                      onValueChange={(v) => (budgetKind = v as "unlimited" | "tokens" | "cost")}
                    />
                    <Input type="number" bind:value={budgetMax} placeholder={t("settings.limit")} class="h-9 text-xs font-mono" disabled={budgetKind === "unlimited"} />
                    <SimpleSelect
                      value={budgetPeriod}
                      options={[
                        { value: "total", label: t("settings.periodLifetime") },
                        { value: "daily", label: t("settings.periodDaily") },
                        { value: "weekly", label: t("settings.periodWeekly") },
                        { value: "monthly", label: t("settings.periodMonthly") },
                      ]}
                      onValueChange={(v) => (budgetPeriod = v)}
                    />
                    <SimpleSelect
                      value={budgetBehavior}
                      options={[
                        { value: "hard_stop", label: t("settings.behaviorHardStop") },
                        { value: "warn", label: t("settings.behaviorWarn") },
                      ]}
                      onValueChange={(v) => (budgetBehavior = v)}
                    />
                  </div>
                  <div class="flex justify-between">
                    <Button size="sm" variant="outline" class="h-8 gap-1.5 text-xs border-danger/30 text-danger" onclick={resetBudget}>
                      <Trash2 class="size-3" /> {t("settings.resetUsage")}
                    </Button>
                    <Button size="sm" class="h-8 gap-1.5 text-xs" onclick={saveBudget}>
                      <Save class="size-3" /> {t("settings.saveBudget")}
                    </Button>
                  </div>
                </div>
              {:else if budgetBotId}
                <p class="text-sm text-[var(--text-muted)]">{t("settings.loadingBudget")}</p>
              {:else}
                <p class="text-sm text-[var(--text-muted)]">{t("settings.selectAgentHint")}</p>
              {/if}
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <div class="flex items-center justify-between gap-3">
                <div>
                  <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.toolPricing")}</h4>
                  <p class="text-xs text-[var(--text-tertiary)] mt-1">{t("settings.toolPricingDesc")}</p>
                </div>
                {#if toolPricesSaved}
                  <span class="text-[11px] text-success font-bold flex items-center gap-1 bg-success/10 px-2 py-1 rounded-full"><Check class="size-3" /> {t("settings.saved")}</span>
                {/if}
              </div>
              <div class="grid grid-cols-2 gap-2">
                {#each PAID_TOOL_KEYS as key (key)}
                  <label class="flex items-center gap-2 text-[11px] text-[var(--text-secondary)]">
                    <span class="font-mono truncate flex-1">{key}</span>
                    <Input
                      type="number"
                      min="0"
                      step="0.0001"
                      bind:value={toolPrices[key]}
                      placeholder="0"
                      aria-label={t("settings.toolPricePerCall", { tool: key })}
                      class="h-8 w-24 text-xs font-mono"
                    />
                  </label>
                {/each}
              </div>
              <div class="flex justify-end">
                <Button size="sm" class="h-8 gap-1.5 text-xs" onclick={saveToolPrices} disabled={toolPricesSaving}>
                  {#if toolPricesSaving}<Loader2 class="size-3.5 animate-spin" />{:else}<Save class="size-3.5" />{/if}
                  {t("settings.saveToolPricing")}
                </Button>
              </div>
            </div>
          </div>
        </div>
      {/if}

      <!-- Section: Profile -->
      {#if activeSection === "usage"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="mx-auto max-w-5xl">
            <UsagePanel {bots} />
          </div>
        </div>
      {/if}

      {#if activeSection === "mail"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="mx-auto max-w-3xl">
            <MailPanel />
          </div>
        </div>
      {/if}

      {#if activeSection === "commerce"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="mx-auto max-w-3xl">
            <CommercePanel />
          </div>
        </div>
      {/if}

      {#if activeSection === "chatapps"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="mx-auto max-w-3xl space-y-5">
            <div>
              <h3 class="text-lg font-bold text-[var(--text-primary)] flex items-center gap-2">
                <MessageSquare class="size-5 text-info" /> {t("settings.telegramTitle")}
              </h3>
              <p class="text-sm text-[var(--text-tertiary)] mt-1">{t("settings.telegramDesc")}</p>
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-4" style="border-color: {currentTheme.borderHex};">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <span class="size-2 rounded-full {telegramStatus?.enabled ? 'bg-success' : 'bg-[var(--text-muted)]'}" aria-hidden="true"></span>
                  <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.telegramConnector")}</h4>
                </div>
                <span class="text-[11px] font-mono px-2 py-0.5 rounded-full {telegramStatus?.enabled ? 'text-success bg-success/10' : 'text-[var(--text-muted)] bg-[var(--surface-2)]'}">
                  {telegramStatus?.enabled ? t("settings.telegramOn") : t("settings.telegramOff")}
                </span>
              </div>
              <p class="text-[11px] leading-relaxed text-[var(--text-tertiary)]">{t("settings.telegramTokenHint")}</p>
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.telegramToken")}</span>
                  <Input
                    type="password"
                    bind:value={telegramToken}
                    placeholder={telegramStatus?.token_present ? "••••••••" : "123456:ABC…"}
                    class="h-9 font-mono text-xs"
                    aria-label={t("settings.telegramToken")}
                  />
                </label>
                <label class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.telegramDefaultBot")}</span>
                  <SimpleSelect
                    value={telegramDefaultBot}
                    class="h-9"
                    options={[
                      { value: "", label: t("settings.telegramChooseBot") },
                      ...bots.map((bot: any) => ({ value: bot.id, label: bot.name })),
                    ]}
                    onValueChange={(value) => (telegramDefaultBot = value)}
                  />
                </label>
              </div>
              <label class="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
                <input type="checkbox" bind:checked={telegramEnabled} class="size-4 accent-[var(--brand)]" />
                <span>{t("settings.telegramEnable")}</span>
              </label>
              <div class="flex flex-wrap items-center gap-2">
                <Button size="sm" class="gap-1.5" onclick={saveTelegram} disabled={telegramBusy}>
                  {#if telegramBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Save class="size-3.5" />{/if}
                  {t("ui.save")}
                </Button>
                {#if telegramStatus?.token_present}
                  <Button size="sm" variant="outline" class="gap-1.5 border-[var(--danger-border)] text-[var(--danger-text)]" onclick={removeTelegramToken} disabled={telegramBusy}>
                    <Trash2 class="size-3.5" /> {t("settings.telegramRemoveToken")}
                  </Button>
                {/if}
                {#if telegramSaved}
                  <span class="text-[11px] text-success font-bold flex items-center gap-1"><Check class="size-3" /> {t("settings.saved")}</span>
                {/if}
              </div>
              {#if telegramError}
                <p class="text-[11px] text-danger bg-danger/10 border border-danger/20 rounded-lg px-2.5 py-2">{telegramError}</p>
              {/if}
              <p class="text-[11px] leading-relaxed text-[var(--text-muted)]">{t("settings.telegramPollingHint")}</p>
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.telegramPair")}</h4>
              <p class="text-[11px] leading-relaxed text-[var(--text-tertiary)]">{t("settings.telegramPairHint")}</p>
              <Button size="sm" class="gap-1.5" onclick={createTelegramPairing} disabled={telegramBusy || !telegramStatus?.enabled || !telegramStatus?.token_present || !telegramDefaultBot}>
                {#if telegramBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Key class="size-3.5" />{/if}
                {t("settings.telegramPairGenerate")}
              </Button>
              {#if telegramPairing}
                <div class="flex flex-wrap items-center gap-3 rounded-xl border border-[var(--brand)]/30 bg-[var(--brand-soft)] px-4 py-3">
                  <span class="font-mono text-2xl tracking-[0.2em] text-[var(--text-primary)]">{telegramPairing.code}</span>
                  <span class="text-[11px] text-[var(--text-muted)]">
                    {t("settings.telegramPairInstruction", { code: telegramPairing.code })}
                  </span>
                  <span class="text-[11px] text-[var(--text-muted)]">
                    {t("settings.remotePairingExpires", { time: remoteTime(telegramPairing.expires_at) })}
                  </span>
                </div>
              {/if}
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.telegramChats")}</h4>
              {#if !telegramStatus || telegramStatus.links.length === 0}
                <p class="text-[11px] text-[var(--text-muted)]">{t("settings.telegramNoChats")}</p>
              {:else}
                <ul class="divide-y divide-[var(--hairline)]">
                  {#each telegramStatus.links as link (link.chat_id)}
                    <li class="flex flex-wrap items-center justify-between gap-2 py-2.5">
                      <div class="min-w-0">
                        <p class="text-xs font-semibold text-[var(--text-primary)]">{link.chat_title || link.chat_id}</p>
                        <p class="text-[11px] text-[var(--text-muted)]">
                          {telegramBotName(link.bot_id)} · {t("settings.telegramLastSeen", { time: remoteTime(link.last_seen_at) })}
                        </p>
                      </div>
                      <Button size="sm" variant="outline" class="h-7 gap-1.5 border-[var(--danger-border)] text-[var(--danger-text)]" onclick={() => unlinkTelegramChat(link.chat_id)} disabled={telegramBusy}>
                        <Trash2 class="size-3" /> {t("settings.telegramUnlink")}
                      </Button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-4" style="border-color: {currentTheme.borderHex};">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <span class="size-2 rounded-full {slackStatus?.enabled ? 'bg-success' : 'bg-[var(--text-muted)]'}" aria-hidden="true"></span>
                  <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.slackConnector")}</h4>
                </div>
                <span class="text-[11px] font-mono px-2 py-0.5 rounded-full {slackStatus?.enabled ? 'text-success bg-success/10' : 'text-[var(--text-muted)] bg-[var(--surface-2)]'}">
                  {slackStatus?.enabled ? t("settings.slackOn") : t("settings.slackOff")}
                </span>
              </div>
              <p class="text-[11px] leading-relaxed text-[var(--text-tertiary)]">{t("settings.slackTokenHint")}</p>
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.slackAppToken")}</span>
                  <Input
                    type="password"
                    bind:value={slackAppToken}
                    placeholder={slackStatus?.app_token_present ? "••••••••" : "xapp-…"}
                    class="h-9 font-mono text-xs"
                    aria-label={t("settings.slackAppToken")}
                  />
                </label>
                <label class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.slackBotToken")}</span>
                  <Input
                    type="password"
                    bind:value={slackBotToken}
                    placeholder={slackStatus?.bot_token_present ? "••••••••" : "xoxb-…"}
                    class="h-9 font-mono text-xs"
                    aria-label={t("settings.slackBotToken")}
                  />
                </label>
              </div>
              <label class="text-[11px] text-[var(--text-muted)] block">
                <span class="block mb-1">{t("settings.slackDefaultBot")}</span>
                <SimpleSelect
                  value={slackDefaultBot}
                  class="h-9"
                  options={[
                    { value: "", label: t("settings.telegramChooseBot") },
                    ...bots.map((bot: any) => ({ value: bot.id, label: bot.name })),
                  ]}
                  onValueChange={(value) => (slackDefaultBot = value)}
                />
              </label>
              <label class="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
                <input type="checkbox" bind:checked={slackEnabled} class="size-4 accent-[var(--brand)]" />
                <span>{t("settings.slackEnable")}</span>
              </label>
              <div class="flex flex-wrap items-center gap-2">
                <Button size="sm" class="gap-1.5" onclick={saveSlack} disabled={slackBusy}>
                  {#if slackBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Save class="size-3.5" />{/if}
                  {t("ui.save")}
                </Button>
                {#if slackStatus?.app_token_present || slackStatus?.bot_token_present}
                  <Button size="sm" variant="outline" class="gap-1.5 border-[var(--danger-border)] text-[var(--danger-text)]" onclick={removeSlackTokens} disabled={slackBusy}>
                    <Trash2 class="size-3.5" /> {t("settings.slackRemoveTokens")}
                  </Button>
                {/if}
                {#if slackSaved}
                  <span class="text-[11px] text-success font-bold flex items-center gap-1"><Check class="size-3" /> {t("settings.saved")}</span>
                {/if}
              </div>
              {#if slackError}
                <p class="text-[11px] text-danger bg-danger/10 border border-danger/20 rounded-lg px-2.5 py-2">{slackError}</p>
              {/if}
              <p class="text-[11px] leading-relaxed text-[var(--text-muted)]">{t("settings.slackSocketHint")}</p>
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.slackPair")}</h4>
              <p class="text-[11px] leading-relaxed text-[var(--text-tertiary)]">{t("settings.slackPairHint")}</p>
              <Button size="sm" class="gap-1.5" onclick={createSlackPairing} disabled={slackBusy || !slackStatus?.enabled || !slackStatus?.app_token_present || !slackStatus?.bot_token_present || !slackDefaultBot}>
                {#if slackBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Key class="size-3.5" />{/if}
                {t("settings.slackPairGenerate")}
              </Button>
              {#if slackPairing}
                <div class="flex flex-wrap items-center gap-3 rounded-xl border border-[var(--brand)]/30 bg-[var(--brand-soft)] px-4 py-3">
                  <span class="font-mono text-2xl tracking-[0.2em] text-[var(--text-primary)]">{slackPairing.code}</span>
                  <span class="text-[11px] text-[var(--text-muted)]">
                    {t("settings.slackPairInstruction", { code: slackPairing.code })}
                  </span>
                  <span class="text-[11px] text-[var(--text-muted)]">
                    {t("settings.remotePairingExpires", { time: remoteTime(slackPairing.expires_at) })}
                  </span>
                </div>
              {/if}
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.slackChannels")}</h4>
              {#if !slackStatus || slackStatus.links.length === 0}
                <p class="text-[11px] text-[var(--text-muted)]">{t("settings.slackNoChannels")}</p>
              {:else}
                <ul class="divide-y divide-[var(--hairline)]">
                  {#each slackStatus.links as link (link.channel_id)}
                    <li class="flex flex-wrap items-center justify-between gap-2 py-2.5">
                      <div class="min-w-0">
                        <p class="text-xs font-semibold text-[var(--text-primary)]">{link.chat_title || link.channel_id}</p>
                        <p class="text-[11px] text-[var(--text-muted)]">
                          {slackBotName(link.bot_id)} · {t("settings.telegramLastSeen", { time: remoteTime(link.last_seen_at) })}
                        </p>
                      </div>
                      <Button size="sm" variant="outline" class="h-7 gap-1.5 border-[var(--danger-border)] text-[var(--danger-text)]" onclick={() => unlinkSlackChannel(link.channel_id)} disabled={slackBusy}>
                        <Trash2 class="size-3" /> {t("settings.telegramUnlink")}
                      </Button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-4" style="border-color: {currentTheme.borderHex};">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <span class="size-2 rounded-full {discordStatus?.enabled ? 'bg-success' : 'bg-[var(--text-muted)]'}" aria-hidden="true"></span>
                  <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.discordConnector")}</h4>
                </div>
                <span class="text-[11px] font-mono px-2 py-0.5 rounded-full {discordStatus?.enabled ? 'text-success bg-success/10' : 'text-[var(--text-muted)] bg-[var(--surface-2)]'}">
                  {discordStatus?.enabled ? t("settings.discordOn") : t("settings.discordOff")}
                </span>
              </div>
              <p class="text-[11px] leading-relaxed text-[var(--text-tertiary)]">{t("settings.discordTokenHint")}</p>
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.discordToken")}</span>
                  <Input
                    type="password"
                    bind:value={discordToken}
                    placeholder={discordStatus?.token_present ? "••••••••" : "Bot token"}
                    class="h-9 font-mono text-xs"
                    aria-label={t("settings.discordToken")}
                  />
                </label>
                <label class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.discordDefaultBot")}</span>
                  <SimpleSelect
                    value={discordDefaultBot}
                    class="h-9"
                    options={[
                      { value: "", label: t("settings.telegramChooseBot") },
                      ...bots.map((bot: any) => ({ value: bot.id, label: bot.name })),
                    ]}
                    onValueChange={(value) => (discordDefaultBot = value)}
                  />
                </label>
              </div>
              <label class="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
                <input type="checkbox" bind:checked={discordEnabled} class="size-4 accent-[var(--brand)]" />
                <span>{t("settings.discordEnable")}</span>
              </label>
              <div class="flex flex-wrap items-center gap-2">
                <Button size="sm" class="gap-1.5" onclick={saveDiscord} disabled={discordBusy}>
                  {#if discordBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Save class="size-3.5" />{/if}
                  {t("ui.save")}
                </Button>
                {#if discordStatus?.token_present}
                  <Button size="sm" variant="outline" class="gap-1.5 border-[var(--danger-border)] text-[var(--danger-text)]" onclick={removeDiscordToken} disabled={discordBusy}>
                    <Trash2 class="size-3.5" /> {t("settings.discordRemoveToken")}
                  </Button>
                {/if}
                {#if discordSaved}
                  <span class="text-[11px] text-success font-bold flex items-center gap-1"><Check class="size-3" /> {t("settings.saved")}</span>
                {/if}
              </div>
              {#if discordError}
                <p class="text-[11px] text-danger bg-danger/10 border border-danger/20 rounded-lg px-2.5 py-2">{discordError}</p>
              {/if}
              <p class="text-[11px] leading-relaxed text-[var(--text-muted)]">{t("settings.discordGatewayHint")}</p>
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.discordPair")}</h4>
              <p class="text-[11px] leading-relaxed text-[var(--text-tertiary)]">{t("settings.discordPairHint")}</p>
              <Button size="sm" class="gap-1.5" onclick={createDiscordPairing} disabled={discordBusy || !discordStatus?.enabled || !discordStatus?.token_present || !discordDefaultBot}>
                {#if discordBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Key class="size-3.5" />{/if}
                {t("settings.discordPairGenerate")}
              </Button>
              {#if discordPairing}
                <div class="flex flex-wrap items-center gap-3 rounded-xl border border-[var(--brand)]/30 bg-[var(--brand-soft)] px-4 py-3">
                  <span class="font-mono text-2xl tracking-[0.2em] text-[var(--text-primary)]">{discordPairing.code}</span>
                  <span class="text-[11px] text-[var(--text-muted)]">
                    {t("settings.discordPairInstruction", { code: discordPairing.code })}
                  </span>
                  <span class="text-[11px] text-[var(--text-muted)]">
                    {t("settings.remotePairingExpires", { time: remoteTime(discordPairing.expires_at) })}
                  </span>
                </div>
              {/if}
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.discordChannels")}</h4>
              {#if !discordStatus || discordStatus.links.length === 0}
                <p class="text-[11px] text-[var(--text-muted)]">{t("settings.discordNoChannels")}</p>
              {:else}
                <ul class="divide-y divide-[var(--hairline)]">
                  {#each discordStatus.links as link (link.channel_id)}
                    <li class="flex flex-wrap items-center justify-between gap-2 py-2.5">
                      <div class="min-w-0">
                        <p class="text-xs font-semibold text-[var(--text-primary)]">{link.chat_title || link.channel_id}</p>
                        <p class="text-[11px] text-[var(--text-muted)]">
                          {discordBotName(link.bot_id)} · {t("settings.telegramLastSeen", { time: remoteTime(link.last_seen_at) })}
                        </p>
                      </div>
                      <Button size="sm" variant="outline" class="h-7 gap-1.5 border-[var(--danger-border)] text-[var(--danger-text)]" onclick={() => unlinkDiscordChannel(link.channel_id)} disabled={discordBusy}>
                        <Trash2 class="size-3" /> {t("settings.discordUnlink")}
                      </Button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-4" style="border-color: {currentTheme.borderHex};">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <span class="size-2 rounded-full {whatsappStatus?.enabled ? 'bg-success' : 'bg-[var(--text-muted)]'}" aria-hidden="true"></span>
                  <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.whatsappConnector")}</h4>
                </div>
                <span class="text-[11px] font-mono px-2 py-0.5 rounded-full {whatsappStatus?.enabled ? 'text-success bg-success/10' : 'text-[var(--text-muted)] bg-[var(--surface-2)]'}">
                  {whatsappStatus?.enabled ? t("settings.whatsappOn") : t("settings.whatsappOff")}
                </span>
              </div>
              <p class="text-[11px] leading-relaxed text-[var(--text-tertiary)]">{t("settings.whatsappTokenHint")}</p>
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.whatsappToken")}</span>
                  <Input
                    type="password"
                    bind:value={whatsappToken}
                    placeholder={whatsappStatus?.token_present ? "••••••••" : "EAAG…"}
                    class="h-9 font-mono text-xs"
                    aria-label={t("settings.whatsappToken")}
                  />
                </label>
                <label class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.whatsappAppSecret")}</span>
                  <Input
                    type="password"
                    bind:value={whatsappAppSecret}
                    placeholder={whatsappStatus?.app_secret_present ? "••••••••" : t("settings.whatsappAppSecretPlaceholder")}
                    class="h-9 font-mono text-xs"
                    aria-label={t("settings.whatsappAppSecret")}
                  />
                </label>
                <label class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.whatsappVerifyToken")}</span>
                  <Input
                    type="password"
                    bind:value={whatsappVerifyToken}
                    placeholder={whatsappStatus?.verify_token_present ? "••••••••" : t("settings.whatsappVerifyTokenPlaceholder")}
                    class="h-9 font-mono text-xs"
                    aria-label={t("settings.whatsappVerifyToken")}
                  />
                </label>
                <label class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.whatsappPhoneId")}</span>
                  <Input
                    bind:value={whatsappPhoneId}
                    placeholder="1234567890"
                    class="h-9 font-mono text-xs"
                    aria-label={t("settings.whatsappPhoneId")}
                  />
                </label>
              </div>
              <label class="text-[11px] text-[var(--text-muted)] block">
                <span class="block mb-1">{t("settings.whatsappDefaultBot")}</span>
                <SimpleSelect
                  value={whatsappDefaultBot}
                  class="h-9"
                  options={[
                    { value: "", label: t("settings.telegramChooseBot") },
                    ...bots.map((bot: any) => ({ value: bot.id, label: bot.name })),
                  ]}
                  onValueChange={(value) => (whatsappDefaultBot = value)}
                />
              </label>
              <label class="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
                <input type="checkbox" bind:checked={whatsappEnabled} class="size-4 accent-[var(--brand)]" />
                <span>{t("settings.whatsappEnable")}</span>
              </label>
              <div class="flex flex-wrap items-center gap-2">
                <Button size="sm" class="gap-1.5" onclick={saveWhatsApp} disabled={whatsappBusy}>
                  {#if whatsappBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Save class="size-3.5" />{/if}
                  {t("ui.save")}
                </Button>
                {#if whatsappStatus?.token_present || whatsappStatus?.app_secret_present || whatsappStatus?.verify_token_present || whatsappStatus?.phone_number_id}
                  <Button size="sm" variant="outline" class="gap-1.5 border-[var(--danger-border)] text-[var(--danger-text)]" onclick={removeWhatsAppConfig} disabled={whatsappBusy}>
                    <Trash2 class="size-3.5" /> {t("settings.whatsappRemove")}
                  </Button>
                {/if}
                {#if whatsappSaved}
                  <span class="text-[11px] text-success font-bold flex items-center gap-1"><Check class="size-3" /> {t("settings.saved")}</span>
                {/if}
              </div>
              {#if whatsappError}
                <p class="text-[11px] text-danger bg-danger/10 border border-danger/20 rounded-lg px-2.5 py-2">{whatsappError}</p>
              {/if}
              <div class="rounded-xl border border-[var(--hairline)] bg-[var(--surface-2)] px-3 py-2.5 space-y-1">
                <p class="text-[11px] font-medium text-[var(--text-secondary)]">{t("settings.whatsappWebhook")}</p>
                <code class="block text-[11px] font-mono text-[var(--text-primary)] break-all">{whatsappStatus?.local_webhook_url || "http://127.0.0.1:8801/whatsapp"}</code>
                <p class="text-[11px] leading-relaxed text-[var(--text-muted)]">{t("settings.whatsappWebhookHint")}</p>
              </div>
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.whatsappPair")}</h4>
              <p class="text-[11px] leading-relaxed text-[var(--text-tertiary)]">{t("settings.whatsappPairHint")}</p>
              <Button size="sm" class="gap-1.5" onclick={createWhatsAppPairing} disabled={whatsappBusy || !whatsappStatus?.enabled || !whatsappStatus?.token_present || !whatsappStatus?.phone_number_id || !whatsappDefaultBot}>
                {#if whatsappBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Key class="size-3.5" />{/if}
                {t("settings.whatsappPairGenerate")}
              </Button>
              {#if whatsappPairing}
                <div class="flex flex-wrap items-center gap-3 rounded-xl border border-[var(--brand)]/30 bg-[var(--brand-soft)] px-4 py-3">
                  <span class="font-mono text-2xl tracking-[0.2em] text-[var(--text-primary)]">{whatsappPairing.code}</span>
                  <span class="text-[11px] text-[var(--text-muted)]">
                    {t("settings.whatsappPairInstruction", { code: whatsappPairing.code })}
                  </span>
                  <span class="text-[11px] text-[var(--text-muted)]">
                    {t("settings.remotePairingExpires", { time: remoteTime(whatsappPairing.expires_at) })}
                  </span>
                </div>
              {/if}
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.whatsappNumbers")}</h4>
              {#if !whatsappStatus || whatsappStatus.links.length === 0}
                <p class="text-[11px] text-[var(--text-muted)]">{t("settings.whatsappNoNumbers")}</p>
              {:else}
                <ul class="divide-y divide-[var(--hairline)]">
                  {#each whatsappStatus.links as link (link.wa_id)}
                    <li class="flex flex-wrap items-center justify-between gap-2 py-2.5">
                      <div class="min-w-0">
                        <p class="text-xs font-semibold text-[var(--text-primary)]">{link.display_name || link.wa_id}</p>
                        <p class="text-[11px] text-[var(--text-muted)]">
                          {whatsappBotName(link.bot_id)} · {t("settings.telegramLastSeen", { time: remoteTime(link.last_seen_at) })}
                        </p>
                      </div>
                      <Button size="sm" variant="outline" class="h-7 gap-1.5 border-[var(--danger-border)] text-[var(--danger-text)]" onclick={() => unlinkWhatsAppNumber(link.wa_id)} disabled={whatsappBusy}>
                        <Trash2 class="size-3" /> {t("settings.whatsappUnlink")}
                      </Button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-4" style="border-color: {currentTheme.borderHex};">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <span class="size-2 rounded-full {teamsStatus?.enabled ? 'bg-success' : 'bg-[var(--text-muted)]'}" aria-hidden="true"></span>
                  <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.teamsConnector")}</h4>
                </div>
                <span class="text-[11px] font-mono px-2 py-0.5 rounded-full {teamsStatus?.enabled ? 'text-success bg-success/10' : 'text-[var(--text-muted)] bg-[var(--surface-2)]'}">
                  {teamsStatus?.enabled ? t("settings.teamsOn") : t("settings.teamsOff")}
                </span>
              </div>
              <p class="text-[11px] leading-relaxed text-[var(--text-tertiary)]">{t("settings.teamsTokenHint")}</p>
              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.teamsAppId")}</span>
                  <Input
                    bind:value={teamsAppId}
                    placeholder="00000000-0000-0000-0000-000000000000"
                    class="h-9 font-mono text-xs"
                    aria-label={t("settings.teamsAppId")}
                  />
                </label>
                <label class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.teamsAppPassword")}</span>
                  <Input
                    type="password"
                    bind:value={teamsPassword}
                    placeholder={teamsStatus?.app_password_present ? "••••••••" : t("settings.teamsAppPasswordPlaceholder")}
                    class="h-9 font-mono text-xs"
                    aria-label={t("settings.teamsAppPassword")}
                  />
                </label>
              </div>
              <label class="text-[11px] text-[var(--text-muted)] block">
                <span class="block mb-1">{t("settings.teamsTenants")}</span>
                <Input
                  bind:value={teamsTenants}
                  placeholder="00000000-0000-0000-0000-000000000000"
                  class="h-9 font-mono text-xs"
                  aria-label={t("settings.teamsTenants")}
                />
              </label>
              <label class="text-[11px] text-[var(--text-muted)] block">
                <span class="block mb-1">{t("settings.teamsDefaultBot")}</span>
                <SimpleSelect
                  value={teamsDefaultBot}
                  class="h-9"
                  options={[
                    { value: "", label: t("settings.telegramChooseBot") },
                    ...bots.map((bot: any) => ({ value: bot.id, label: bot.name })),
                  ]}
                  onValueChange={(value) => (teamsDefaultBot = value)}
                />
              </label>
              <label class="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
                <input type="checkbox" bind:checked={teamsEnabled} class="size-4 accent-[var(--brand)]" />
                <span>{t("settings.teamsEnable")}</span>
              </label>
              <div class="flex flex-wrap items-center gap-2">
                <Button size="sm" class="gap-1.5" onclick={saveTeams} disabled={teamsBusy}>
                  {#if teamsBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Save class="size-3.5" />{/if}
                  {t("ui.save")}
                </Button>
                {#if teamsStatus?.app_id || teamsStatus?.app_password_present || (teamsStatus?.tenants && teamsStatus.tenants.length)}
                  <Button size="sm" variant="outline" class="gap-1.5 border-[var(--danger-border)] text-[var(--danger-text)]" onclick={removeTeamsConfig} disabled={teamsBusy}>
                    <Trash2 class="size-3.5" /> {t("settings.teamsRemove")}
                  </Button>
                {/if}
                {#if teamsSaved}
                  <span class="text-[11px] text-success font-bold flex items-center gap-1"><Check class="size-3" /> {t("settings.saved")}</span>
                {/if}
              </div>
              {#if teamsError}
                <p class="text-[11px] text-danger bg-danger/10 border border-danger/20 rounded-lg px-2.5 py-2">{teamsError}</p>
              {/if}
              <div class="rounded-xl border border-[var(--hairline)] bg-[var(--surface-2)] px-3 py-2.5 space-y-1">
                <p class="text-[11px] font-medium text-[var(--text-secondary)]">{t("settings.teamsWebhook")}</p>
                <code class="block text-[11px] font-mono text-[var(--text-primary)] break-all">{teamsStatus?.local_webhook_url || "http://127.0.0.1:8801/teams"}</code>
                <p class="text-[11px] leading-relaxed text-[var(--text-muted)]">{t("settings.teamsWebhookHint")}</p>
              </div>
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.teamsPair")}</h4>
              <p class="text-[11px] leading-relaxed text-[var(--text-tertiary)]">{t("settings.teamsPairHint")}</p>
              <Button size="sm" class="gap-1.5" onclick={createTeamsPairing} disabled={teamsBusy || !teamsStatus?.enabled || !teamsStatus?.app_id || !teamsStatus?.app_password_present || !teamsDefaultBot}>
                {#if teamsBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Key class="size-3.5" />{/if}
                {t("settings.teamsPairGenerate")}
              </Button>
              {#if teamsPairing}
                <div class="flex flex-wrap items-center gap-3 rounded-xl border border-[var(--brand)]/30 bg-[var(--brand-soft)] px-4 py-3">
                  <span class="font-mono text-2xl tracking-[0.2em] text-[var(--text-primary)]">{teamsPairing.code}</span>
                  <span class="text-[11px] text-[var(--text-muted)]">
                    {t("settings.teamsPairInstruction", { code: teamsPairing.code })}
                  </span>
                  <span class="text-[11px] text-[var(--text-muted)]">
                    {t("settings.remotePairingExpires", { time: remoteTime(teamsPairing.expires_at) })}
                  </span>
                </div>
              {/if}
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.teamsConversations")}</h4>
              {#if !teamsStatus || teamsStatus.links.length === 0}
                <p class="text-[11px] text-[var(--text-muted)]">{t("settings.teamsNoConversations")}</p>
              {:else}
                <ul class="divide-y divide-[var(--hairline)]">
                  {#each teamsStatus.links as link (link.conversation_id)}
                    <li class="flex flex-wrap items-center justify-between gap-2 py-2.5">
                      <div class="min-w-0">
                        <p class="text-xs font-semibold text-[var(--text-primary)]">{link.chat_title || link.conversation_id}</p>
                        <p class="text-[11px] text-[var(--text-muted)]">
                          {teamsBotName(link.bot_id)} · {t("settings.telegramLastSeen", { time: remoteTime(link.last_seen_at) })}
                        </p>
                      </div>
                      <Button size="sm" variant="outline" class="h-7 gap-1.5 border-[var(--danger-border)] text-[var(--danger-text)]" onclick={() => unlinkTeamsConversation(link.conversation_id)} disabled={teamsBusy}>
                        <Trash2 class="size-3" /> {t("settings.teamsUnlink")}
                      </Button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>

            <p class="text-[11px] leading-relaxed text-[var(--text-muted)]">{t("settings.telegramOtherApps")}</p>
          </div>
        </div>
      {/if}

      {#if activeSection === "remote"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="mx-auto max-w-3xl space-y-5">
            <div>
              <h3 class="text-lg font-bold text-[var(--text-primary)] flex items-center gap-2">
                <Globe class="size-5 text-info" /> {t("settings.remoteTitle")}
              </h3>
              <p class="text-sm text-[var(--text-tertiary)] mt-1">{t("settings.remoteDesc")}</p>
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-4" style="border-color: {currentTheme.borderHex};">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <span class="size-2 rounded-full {remoteStatus?.running ? 'bg-success' : 'bg-[var(--text-muted)]'}" aria-hidden="true"></span>
                  <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.remoteAccess")}</h4>
                </div>
                <span class="text-[11px] font-mono px-2 py-0.5 rounded-full {remoteStatus?.running ? 'text-success bg-success/10' : 'text-[var(--text-muted)] bg-[var(--surface-2)]'}">
                  {remoteStatus?.running ? t("settings.remoteRunning") : t("settings.remoteStopped")}
                </span>
              </div>

              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <label class="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
                  <span class="flex-1">{t("settings.remotePort")}</span>
                  <Input
                    type="number"
                    min="1024"
                    max="65535"
                    bind:value={remotePort}
                    class="h-8 w-28 font-mono text-xs"
                    aria-label={t("settings.remotePort")}
                  />
                </label>
                <label class="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
                  <input type="checkbox" bind:checked={remoteAllowLan} class="size-4 accent-[var(--brand)]" />
                  <span>{t("settings.remoteAllowLan")}</span>
                </label>
                <label class="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
                  <input type="checkbox" bind:checked={remoteTls} class="size-4 accent-[var(--brand)]" />
                  <span>{t("settings.remoteTls")}</span>
                </label>
              </div>

              {#if remoteAllowLan && !remoteTls}
                <p class="text-[11px] leading-relaxed text-warning bg-warning/10 border border-warning/20 rounded-lg px-3 py-2">
                  {t("settings.remoteLanWarning")}
                </p>
              {/if}
              {#if remoteTls}
                <p class="text-[11px] leading-relaxed text-warning bg-warning/10 border border-warning/20 rounded-lg px-3 py-2">
                  {t("settings.remoteTlsHint")}
                </p>
              {/if}

              <div class="flex flex-wrap items-center gap-2">
                <Button size="sm" class="gap-1.5" onclick={() => saveRemoteAccess(!remoteStatus?.enabled)} disabled={remoteBusy}>
                  {#if remoteBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Globe class="size-3.5" />{/if}
                  {remoteStatus?.enabled ? t("settings.remoteStop") : t("settings.remoteStart")}
                </Button>
                {#if remoteStatus?.enabled}
                  <Button size="sm" variant="outline" class="gap-1.5 border-[var(--hairline-strong)]" onclick={() => saveRemoteAccess(true)} disabled={remoteBusy}>
                    <Save class="size-3.5" /> {t("ui.save")}
                  </Button>
                {/if}
                <Button size="sm" variant="outline" class="gap-1.5 border-[var(--hairline-strong)]" onclick={loadRemoteStatus} disabled={remoteBusy}>
                  <RefreshCw class="size-3.5" /> {t("settings.refresh")}
                </Button>
                {#if remoteSaved}
                  <span class="text-[11px] text-success font-bold flex items-center gap-1"><Check class="size-3" /> {t("settings.saved")}</span>
                {/if}
              </div>

              {#if remoteStatus?.running}
                <div class="rounded-xl border border-[var(--hairline)] bg-[var(--surface-2)] px-3 py-2">
                  <p class="text-[11px] text-[var(--text-muted)]">{t("settings.remoteUrl")}</p>
                  <p class="font-mono text-xs text-[var(--text-primary)] break-all">{remoteStatus.url}</p>
                  {#if remoteStatus.tls && remoteStatus.fingerprint}
                    <p class="mt-2 text-[11px] text-[var(--text-muted)]">{t("settings.remoteFingerprint")}</p>
                    <p class="font-mono text-[11px] text-[var(--text-secondary)] break-all">{remoteStatus.fingerprint}</p>
                  {/if}
                </div>
              {/if}
              {#if remoteError}
                <p class="text-[11px] text-danger bg-danger/10 border border-danger/20 rounded-lg px-2.5 py-2">{remoteError}</p>
              {/if}
              <p class="text-[11px] leading-relaxed text-[var(--text-muted)]">{t("settings.remoteTunnelHint")}</p>
            </div>

            <RemoteSsoCard
              sso={remoteStatus?.sso ?? null}
              enabled={Boolean(remoteStatus?.sso_enabled)}
              onSaved={applyRemoteStatus}
            />

            <RemoteScimCard
              scim={remoteStatus?.scim ?? null}
              onSaved={applyRemoteStatus}
            />

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.remotePairing")}</h4>
              <p class="text-[11px] leading-relaxed text-[var(--text-tertiary)]">{t("settings.remotePairingHint")}</p>
              <div class="flex flex-wrap items-end gap-2">
                <div class="text-[11px] text-[var(--text-muted)]">
                  <span class="block mb-1">{t("settings.remotePairingRole")}</span>
                  <SimpleSelect
                    value={remoteRole}
                    class="h-8 w-56"
                    options={[
                      { value: "viewer", label: t("settings.remoteRoleViewer") },
                      { value: "operator", label: t("settings.remoteRoleOperator") },
                      { value: "admin", label: t("settings.remoteRoleAdmin") },
                    ]}
                    onValueChange={(value) => (remoteRole = value)}
                  />
                </div>
                <Button size="sm" class="gap-1.5" onclick={generatePairing} disabled={remoteBusy || !remoteStatus?.running}>
                  {#if remoteBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Key class="size-3.5" />{/if}
                  {t("settings.remotePairingGenerate")}
                </Button>
              </div>
              {#if remotePairing}
                <div class="flex flex-wrap items-center gap-3 rounded-xl border border-[var(--brand)]/30 bg-[var(--brand-soft)] px-4 py-3">
                  <span class="font-mono text-2xl tracking-[0.2em] text-[var(--text-primary)]" aria-label={t("settings.remotePairing")}>{remotePairing.code}</span>
                  <Button size="sm" variant="outline" class="h-7 gap-1.5 border-[var(--brand)]/30" onclick={copyPairingCode}>
                    <Check class="size-3" /> {t("settings.remoteCopy")}
                  </Button>
                  <span class="text-[11px] text-[var(--text-muted)]">
                    {t("settings.remotePairingExpires", { time: remoteTime(remotePairing.expires_at) })}
                  </span>
                </div>
              {/if}
            </div>

            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.remoteDevices")}</h4>
              {#if !remoteStatus || remoteStatus.devices.filter((device: any) => !device.revoked_at).length === 0}
                <p class="text-[11px] text-[var(--text-muted)]">{t("settings.remoteNoDevices")}</p>
              {:else}
                <ul class="divide-y divide-[var(--hairline)]">
                  {#each remoteStatus.devices.filter((device: any) => !device.revoked_at) as device (device.id)}
                    <li class="flex flex-wrap items-center justify-between gap-2 py-2.5">
                      <div class="min-w-0">
                        <p class="text-xs font-semibold text-[var(--text-primary)]">{device.name}</p>
                        <p class="text-[11px] text-[var(--text-muted)]">
                          {device.role}{#if device.account_name} · @{device.account_name}{/if} · {t("settings.remoteLastSeen", { time: remoteTime(device.last_seen_at) })}
                        </p>
                      </div>
                      <Button size="sm" variant="outline" class="h-7 gap-1.5 border-[var(--danger-border)] text-[var(--danger-text)]" onclick={() => revokeRemoteDevice(device.id)} disabled={remoteBusy}>
                        <Trash2 class="size-3" /> {t("settings.remoteRevoke")}
                      </Button>
                    </li>
                  {/each}
                </ul>
              {/if}
            </div>

            {#if remoteStatus?.audit?.length}
              <div class="p-5 rounded-2xl border bg-card/60 space-y-2" style="border-color: {currentTheme.borderHex};">
                <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.remoteAudit")}</h4>
                <ul class="space-y-1 font-mono text-[11px] text-[var(--text-muted)]">
                  {#each remoteStatus.audit.slice(0, 20) as entry (entry.id)}
                    <li class="flex flex-wrap items-center gap-2">
                      <span class="text-[var(--text-secondary)]">{entry.device_name || "local"}</span>
                      {#if entry.account_name}<span class="text-[var(--text-secondary)]">@{entry.account_name}</span>{/if}
                      <span>{entry.method}</span>
                      <span class="truncate">{entry.path}</span>
                      <span class={entry.status >= 400 ? "text-danger" : "text-success"}>{entry.status}</span>
                      <span class="ml-auto">{remoteTime(entry.created_at)}</span>
                    </li>
                  {/each}
                </ul>
              </div>
            {/if}
          </div>
        </div>
      {/if}

      {#if activeSection === "diagnostics"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-4xl mx-auto space-y-6">
            <div>
              <h3 class="text-lg font-bold text-[var(--text-primary)] flex items-center gap-2">
                <Activity class="size-5 text-[var(--text-tertiary)]" /> Diagnostics
              </h3>
              <p class="text-sm text-[var(--text-tertiary)] mt-1">Recent runs and the fleet-wide audit trail: model spend, tool calls, file and network access.</p>
            </div>
            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <div class="flex items-start justify-between gap-3">
                <div class="min-w-0">
                  <h4 class="text-sm font-bold text-[var(--text-primary)] flex items-center gap-1.5">
                    <Activity class="size-4 text-[var(--brand-text)]" /> Language servers
                  </h4>
                  <p class="text-[11px] text-[var(--text-muted)] leading-relaxed mt-1">
                    RAVENBOT runs installed LSP servers on changed files. Defaults:
                    rust-analyzer, pyright-langserver, typescript-language-server,
                    gopls, and clangd. Commands must be on PATH, and agents need
                    the Shell capability. Edit the JSON map to override a command
                    or extension; save <code class="font-mono">&#123;&#125;</code> to
                    restore the defaults.
                  </p>
                </div>
              </div>
              <textarea
                bind:value={lspConfigText}
                rows={10}
                spellcheck="false"
                aria-label={t("a11y.lspConfig")}
                class="w-full resize-y rounded-xl border border-[var(--hairline)] bg-[var(--surface-2)] px-3 py-2 font-mono text-[11px] leading-relaxed text-[var(--text-primary)] focus:outline-none focus:border-[var(--brand)]/50"
              ></textarea>
              {#if lspConfigError}
                <p class="text-[11px] text-danger leading-snug whitespace-pre-wrap">{lspConfigError}</p>
              {/if}
              {#if lspConfigNotice}
                <p class="text-[11px] text-success leading-snug">{lspConfigNotice}</p>
              {/if}
              <div class="flex flex-wrap gap-2">
                <Button
                  size="sm"
                  variant="outline"
                  class="h-8 gap-1.5 text-xs border-[var(--hairline-strong)]"
                  onclick={() => void loadLspConfig()}
                  disabled={lspConfigSaving}
                >
                  <RefreshCw class="size-3" /> Reload
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  class="h-8 gap-1.5 text-xs border-[var(--hairline-strong)]"
                  onclick={() => void restoreLspDefaults()}
                  disabled={lspConfigSaving}
                >
                  Restore defaults
                </Button>
                <Button
                  size="sm"
                  class="h-8 gap-1.5 text-xs"
                  onclick={() => void saveLspConfig()}
                  disabled={lspConfigSaving}
                >
                  {#if lspConfigSaving}<Loader2 class="size-3 animate-spin" />{:else}<Save class="size-3" />{/if}
                  Save language servers
                </Button>
              </div>
            </div>
            <div class="p-5 rounded-2xl border bg-card/60" style="border-color: {currentTheme.borderHex};">
              <RunsPanel />
            </div>
            <div class="p-5 rounded-2xl border bg-card/60" style="border-color: {currentTheme.borderHex};">
              <AuditLogPanel {bots} onClose={onClose} />
            </div>
          </div>
        </div>
      {/if}

      {#if activeSection === "memory"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-3xl mx-auto">
            <MemoryEmbeddingSettings />
          </div>
        </div>
      {/if}

      {#if activeSection === "notifications"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-2xl mx-auto">
            <NotificationSettings />
          </div>
        </div>
      {/if}

      {#if activeSection === "browser"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-3xl mx-auto">
            <BrowserProfilesPanel />
          </div>
        </div>
      {/if}

      {#if activeSection === "team"}
        <TeamPanel {currentAccount} />
      {/if}

      {#if activeSection === "profile"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-2xl mx-auto space-y-6">
            <div>
              <h3 class="text-lg font-bold text-[var(--text-primary)] flex items-center gap-2">
                <User class="size-5 text-[var(--brand-text)]" /> {t("settings.navProfile")}
              </h3>
              <p class="text-sm text-[var(--text-tertiary)] mt-1">{t("settings.profileDesc")}</p>
            </div>
            <div class="p-5 rounded-2xl border bg-card/60" style="border-color: {currentTheme.borderHex};">
              <div class="flex items-center gap-5">
                <button type="button" onclick={() => (showUserAvatarPicker = !showUserAvatarPicker)} class="group shrink-0">
                  <div class="size-24 rounded-2xl overflow-hidden bg-muted border-2 p-1 shadow-md group-hover:scale-105 transition-transform" style="border-color: {currentTheme.primaryColor}60;">
                    <RavenAvatar name={t("settings.you")} />
                  </div>
                  <p class="text-[11px] text-muted-foreground mt-1 text-center">{t("settings.tapToChange")}</p>
                </button>
                <div class="flex-1 space-y-3">
                  <div>
                    <Label for="settings-user-name" class="text-xs font-bold">{t("settings.displayName")}</Label>
                    <Input id="settings-user-name" bind:value={userName} placeholder={t("settings.yourName")} class="mt-1" oninput={() => { localStorage.setItem("ravenbot_user_name", userName); window.dispatchEvent(new Event("user-avatar-changed")); }} />
                  </div>
                </div>
              </div>
              {#if showUserAvatarPicker}
                <div class="mt-4 pt-4 border-t" style="border-color: {currentTheme.borderHex};">
                  <AvatarPicker seed={userName || "You"} style={userAvatarStyle} customUrl={userAvatarUrl} onSelect={saveUserAvatar} />
                </div>
              {/if}
            </div>
            <div class="p-5 rounded-2xl border bg-card/60" style="border-color: {currentTheme.borderHex};">
              <div class="flex flex-wrap items-start justify-between gap-3">
                <div class="min-w-0">
                  <p class="text-xs font-bold text-[var(--text-primary)]">{t("settings.accountTitle")}</p>
                  <p class="text-sm text-[var(--text-secondary)] mt-1">
                    {currentAccount?.username || "—"}
                    <span class="text-[11px] text-[var(--text-muted)]"> · {t("settings.accountWorkspace")}: {currentAccount?.workspace || "—"}</span>
                  </p>
                  <p class="text-[11px] text-[var(--text-muted)] mt-1">
                    {accountRoleLabel(currentAccount?.role)} · {t("settings.accountIsolation")}
                  </p>
                </div>
                <div class="flex flex-wrap items-center gap-2">
                  {#if currentAccount?.role === "owner"}
                    <Button
                      size="sm"
                      variant="outline"
                      class="gap-1.5"
                      onclick={() => selectSection("team")}
                    >
                      <Users class="size-3.5" /> {t("workspaceTeam.manage")}
                    </Button>
                  {/if}
                  <Button size="sm" variant="outline" class="gap-1.5 border-[var(--danger-border)] text-[var(--danger-text)]" onclick={logoutAccount} disabled={accountBusy}>
                    <LogOut class="size-3.5" /> {t("settings.accountLogout")}
                  </Button>
                </div>
              </div>
              {#if accountError}
                <p class="text-[11px] text-danger bg-danger/10 border border-danger/20 rounded-lg px-2.5 py-2 mt-3">{accountError}</p>
              {/if}
            </div>
            <div class="p-5 rounded-2xl border bg-card/60" style="border-color: {currentTheme.borderHex};">
              <Label for="settings-locale" class="text-xs font-bold">{t("settings.language")}</Label>
              <p class="text-sm text-[var(--text-tertiary)] mt-0.5 mb-2">{t("settings.languageDesc")}</p>
              <select
                id="settings-locale"
                class="h-9 w-full max-w-xs rounded-lg border bg-[var(--surface-2)] px-2 text-sm text-[var(--text-primary)]"
                style="border-color: {currentTheme.borderHex};"
                value={localeState.current}
                onchange={(e) => setLocale(e.currentTarget.value as Locale)}
              >
                {#each getAvailableLocales() as l (l.code)}
                  <option value={l.code}>{l.nativeName} — {l.name}</option>
                {/each}
              </select>
            </div>
          </div>
        </div>
      {/if}

      <!-- Section: Themes -->
      {#if activeSection === "themes"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-3xl mx-auto space-y-6">
            <div>
              <h3 class="text-lg font-bold text-[var(--text-primary)] flex items-center gap-2">
                <Palette class="size-5 text-info" /> {t("settings.navThemes")}
              </h3>
              <p class="text-sm text-[var(--text-tertiary)] mt-1">{t("settings.themesDesc")}</p>
            </div>
            <div class="rounded-xl border bg-[var(--surface-2)] px-3 py-2.5" style="border-color: {currentTheme.borderHex};">
              <p class="text-xs text-[var(--text-secondary)]">
                {t("settings.paletteFilesHint")}
              </p>
              <code class="mt-1 block font-mono text-[11px] text-[var(--text-tertiary)]">~/RAVENBOT/themes/&lt;name&gt;.json</code>
            </div>
            <div class="grid grid-cols-2 gap-4">
              {#each availableThemes as theme}
                {@const isSelected = currentTheme.id === theme.id}
                <button type="button" class="flex flex-col text-left p-4 rounded-2xl border transition-all {isSelected ? 'shadow-xl ring-2 scale-[1.02]' : 'hover:scale-[1.01]'}" style="{isSelected ? `background-color: ${theme.cardHex}; border-color: ${theme.primaryColor};` : `background-color: ${theme.cardHex}90; border-color: ${theme.borderHex};`} color: ${theme.textColor};" onclick={() => pickTheme(theme)} aria-pressed={isSelected}>
                  <div class="flex items-center gap-3 mb-2">
                    <ThemeLogo theme={theme} size="sm" class="!size-10" />
                    <div class="min-w-0">
                      <span class="font-bold text-sm block truncate" style="color: {theme.textColor}">{theme.name}</span>
                      <span class="text-[11px] font-mono" style="color: {theme.mutedTextColor}">{theme.brand.badgeLabel}</span>
                    </div>
                    {#if theme.source === "palette"}
                      <span class="ml-auto shrink-0 rounded-full border px-1.5 py-0.5 font-mono text-[11px] font-bold" style="border-color: {theme.primaryColor}66; color: {theme.primaryColor};" title={theme.file ?? ""}>LOCAL</span>
                    {/if}
                  </div>
                  <p class="text-xs" style="color: {theme.mutedTextColor}">{theme.description}</p>
                  <div class="flex items-center gap-1 mt-2.5">
                    {#each [theme.bgHex, theme.cardHex, theme.borderHex, theme.primaryColor, theme.accentColor, theme.secondaryAccent].filter(Boolean) as c}
                      <span class="size-3 rounded-sm border border-black/40" style="background-color: {c};" title={c}></span>
                    {/each}
                  </div>
                  {#if isSelected}
                    <div class="mt-2 text-[11px] font-bold flex items-center gap-1" style="color: {theme.secondaryAccent || theme.primaryColor}"><Check class="size-3" /> {t("settings.active")}</div>
                  {/if}
                </button>
              {/each}
            </div>
          </div>
        </div>
      {/if}

      <!-- Section: Local AI -->
      {#if activeSection === "local"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-3xl mx-auto space-y-6">
            <div>
              <h3 class="text-lg font-bold text-[var(--text-primary)] flex items-center gap-2">
                <Server class="size-5 text-success" /> {t("settings.navLocal")}
              </h3>
              <p class="text-sm text-[var(--text-tertiary)] mt-1">{t("settings.localDesc")}</p>
            </div>
            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <div class="flex items-center justify-between">
                <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.ollamaEndpoint")}</h4>
                {#if ollamaSaved}
                  <span class="text-[11px] text-success font-bold flex items-center gap-1 bg-success/10 px-2 py-1 rounded-full"><Check class="size-3" /> {t("settings.saved")}</span>
                {/if}
              </div>
              <div class="flex gap-2">
                <Input bind:value={ollamaUrl} placeholder="http://localhost:11434" class="text-sm font-mono flex-1" />
                <Button size="sm" class="gap-1.5" onclick={saveOllamaUrl} disabled={ollamaSaving}>
                  {#if ollamaSaving}<Loader2 class="size-3.5 animate-spin" />{:else}<Save class="size-3.5" />{/if} {t("ui.save")}
                </Button>
                <Button size="sm" variant="outline" class="gap-1.5 border-[var(--hairline-strong)]" onclick={() => probeOllama()} disabled={ollamaProbing}>
                  {#if ollamaProbing}<Loader2 class="size-3.5 animate-spin" />{:else}<Zap class="size-3.5" />{/if} {t("settings.probe")}
                </Button>
              </div>
              {#if ollamaError}
                <p class="text-[11px] text-danger bg-danger/10 border border-danger/20 rounded-lg px-2.5 py-2">{ollamaError}</p>
              {/if}
              {#if ollamaProbe}
                <div class="rounded-xl border border-success/20 bg-success/10 p-3">
                  <p class="text-[11px] text-success font-mono">✓ {ollamaProbe.base_url} · {ollamaProbe.count === 1 ? t("settings.modelInstalled") : t("settings.modelsInstalled", { n: ollamaProbe.count })}</p>
                  {#if ollamaProbe.count > 0}
                    <div class="flex flex-wrap gap-1.5 mt-2">
                      {#each ollamaProbe.models.slice(0, 12) as m}
                        <span class="text-[11px] font-mono text-[var(--text-secondary)] bg-[var(--surface-1)] border border-[var(--hairline)] px-1.5 py-0.5 rounded">{m.name}</span>
                      {/each}
                      {#if ollamaProbe.count > 12}
                        <span class="text-[11px] font-mono text-[var(--text-muted)]">{t("settings.moreCount", { n: ollamaProbe.count - 12 })}</span>
                      {/if}
                    </div>
                  {/if}
                </div>
              {/if}
              <p class="text-xs text-[var(--text-muted)]">
                {t("settings.installOllamaA")} <button type="button" onclick={() => openExternal("https://ollama.com")} class="text-[var(--brand-text)] hover:underline cursor-pointer">ollama.com</button>{t("settings.installOllamaB")}
                <code class="block mt-1 p-2 rounded bg-[var(--surface-0)] text-[11px] font-mono text-[var(--text-secondary)]">ollama pull llama3.1</code>
              </p>
            </div>
            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <div class="flex items-center gap-2">
                <Power class="size-4 text-[var(--brand-text)]" />
                <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.autostart")}</h4>
              </div>
              <p class="text-xs text-[var(--text-tertiary)] leading-relaxed">{t("settings.autostartDesc")}</p>
              <div class="flex items-center gap-2">
                <Button size="sm" class="gap-1.5" onclick={toggleAutostart} disabled={autostartBusy}>
                  {#if autostartBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Power class="size-3.5" />{/if}
                  {autostartEnabled ? t("settings.autostartDisable") : t("settings.autostartEnable")}
                </Button>
                <span class="text-[11px] font-mono {autostartEnabled ? 'text-success' : 'text-[var(--text-muted)]'}">
                  {autostartEnabled ? t("settings.autostartOn") : t("settings.autostartOff")}
                </span>
              </div>
            </div>
            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex items-center gap-2">
                  <Power class="size-4 text-[var(--brand-text)]" />
                  <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.backgroundService")}</h4>
                </div>
                {#if serviceStatus}
                  <span class="text-[11px] font-mono px-2 py-0.5 rounded-full {serviceStatus.running ? 'text-success bg-success/10' : serviceStatus.installed ? 'text-warning bg-warning/10' : 'text-[var(--text-muted)] bg-[var(--surface-2)]'}">
                    {#if !serviceStatus.supported}{t("settings.backgroundUnavailable")}
                    {:else if serviceStatus.running}{t("settings.backgroundRunning")}
                    {:else if serviceStatus.installed}{t("settings.backgroundInstalled")}
                    {:else}{t("settings.backgroundNotInstalled")}{/if}
                  </span>
                {/if}
              </div>
              <p class="text-xs text-[var(--text-tertiary)] leading-relaxed">{t("settings.backgroundServiceDesc")}</p>
              {#if serviceStatus && !serviceStatus.supported}
                <p class="text-[11px] text-[var(--text-muted)] leading-relaxed">{t("settings.backgroundUnsupported")}</p>
              {:else if serviceStatus}
                <div class="grid grid-cols-2 gap-x-4 gap-y-1.5 text-[11px]">
                  <span class="text-[var(--text-muted)]">{t("settings.backgroundPlatform")}</span>
                  <span class="font-mono text-[var(--text-secondary)]">{serviceStatus.platform}</span>
                  <span class="text-[var(--text-muted)]">{t("settings.backgroundEnabled")}</span>
                  <span class="font-mono text-[var(--text-secondary)]">{serviceStatus.enabled ? t("settings.backgroundOn") : t("settings.backgroundOff")}</span>
                  <span class="text-[var(--text-muted)]">{t("settings.backgroundRunningLabel")}</span>
                  <span class="font-mono text-[var(--text-secondary)]">{serviceStatus.running ? t("settings.backgroundOn") : t("settings.backgroundOff")}</span>
                  {#if serviceStatus.linger !== null}
                    <span class="text-[var(--text-muted)]">{t("settings.backgroundLinger")}</span>
                    <span class="font-mono text-[var(--text-secondary)]">{serviceStatus.linger ? t("settings.backgroundOn") : t("settings.backgroundOff")}</span>
                  {/if}
                </div>
                <p class="text-[11px] font-mono text-[var(--text-muted)] break-all">{serviceStatus.path}</p>
                {#if serviceStatus.installed}
                  <p class="text-[11px] text-[var(--text-tertiary)] leading-relaxed">{t("settings.backgroundInstalledHint")}</p>
                {/if}
                <div class="flex flex-wrap items-center gap-2">
                  {#if !serviceStatus.installed}
                    <Button size="sm" class="gap-1.5" onclick={installService} disabled={serviceBusy}>
                      {#if serviceBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Power class="size-3.5" />{/if}
                      {t("settings.backgroundInstall")}
                    </Button>
                  {:else}
                    <Button size="sm" class="gap-1.5" onclick={handoffService} disabled={serviceBusy || serviceStatus.running}>
                      {#if serviceBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Power class="size-3.5" />{/if}
                      {t("settings.backgroundHandoff")}
                    </Button>
                    <Button size="sm" variant="outline" class="gap-1.5 border-[var(--hairline-strong)]" onclick={uninstallService} disabled={serviceBusy}>
                      <Trash2 class="size-3.5" /> {t("settings.backgroundUninstall")}
                    </Button>
                  {/if}
                  {#if serviceStatus.linger !== null}
                    <Button size="sm" variant="outline" class="gap-1.5 border-[var(--hairline-strong)]" onclick={toggleServiceLinger} disabled={serviceBusy}>
                      <Shield class="size-3.5" /> {serviceStatus.linger ? t("settings.backgroundLingerDisable") : t("settings.backgroundLingerEnable")}
                    </Button>
                  {/if}
                  <Button size="sm" variant="ghost" class="gap-1.5" onclick={loadServiceStatus} disabled={serviceBusy}>
                    <RefreshCw class="size-3.5" /> {t("settings.refresh")}
                  </Button>
                </div>
                {#if serviceStatus.linger === false}
                  <p class="text-[11px] text-[var(--text-muted)] leading-relaxed">{t("settings.backgroundLingerHint")}</p>
                {/if}
                <p class="text-[11px] text-[var(--text-muted)] leading-relaxed">{t("settings.backgroundDisplayNote")}</p>
              {/if}
              {#if serviceError}
                <p class="text-[11px] text-danger bg-danger/10 border border-danger/20 rounded-lg px-2.5 py-2">{serviceError}</p>
              {/if}
            </div>
            <div class="p-5 rounded-2xl border bg-card/60 space-y-3" style="border-color: {currentTheme.borderHex};">
              <div class="flex items-center gap-2">
                <Shield class="size-4 text-[var(--brand-text)]" />
                <h4 class="text-sm font-bold text-[var(--text-primary)]">{t("settings.privateNetwork")}</h4>
              </div>
              <p class="text-xs text-[var(--text-tertiary)] leading-relaxed">{t("settings.privateNetworkDesc")}</p>
              <div class="flex items-center gap-2">
                <Button size="sm" class="gap-1.5" onclick={togglePrivateNetwork} disabled={privateNetworkBusy}>
                  {#if privateNetworkBusy}<Loader2 class="size-3.5 animate-spin" />{:else}<Shield class="size-3.5" />{/if}
                  {allowPrivateNetwork ? t("settings.privateNetworkDisable") : t("settings.privateNetworkEnable")}
                </Button>
                <span class="text-[11px] font-mono {allowPrivateNetwork ? 'text-warning' : 'text-success'}">
                  {allowPrivateNetwork ? t("settings.privateNetworkOn") : t("settings.privateNetworkOff")}
                </span>
              </div>
            </div>
            <div class="p-5 rounded-2xl border bg-warning/5 border-warning/20">
              <div class="flex items-center gap-2 text-warning text-sm font-bold mb-2"><AlertCircle class="size-4" /> {t("settings.experimental")}</div>
              <p class="text-xs text-[var(--text-tertiary)]">
                {t("settings.experimentalDesc")}
              </p>
            </div>
          </div>
        </div>
      {/if}

      <!-- Section: About -->
      {#if activeSection === "about"}
        <div class="flex-1 overflow-y-auto no-scrollbar p-6">
          <div class="max-w-2xl mx-auto space-y-6">
            <div class="text-center py-8">
              <ThemeLogo theme={currentTheme} size="xl" class="mx-auto mb-4" />
              <h3 class="text-xl font-bold text-[var(--text-primary)]">{currentTheme.brand.brandTitle}{currentTheme.brand.brandAccent}</h3>
              <p class="text-sm text-[var(--text-tertiary)] mt-1">{currentTheme.brand.tagline}</p>
              <p class="text-xs text-[var(--text-muted)] font-mono mt-2">v{packageJson.version} · {t("settings.sovereignOs")}</p>
              <Button size="sm" variant="outline" class="mt-4 gap-1.5" onclick={() => (showWhatsNew = true)}>
                <Sparkles class="size-3.5" />
                {t("whatsNew.title")}
              </Button>
            </div>
            <div class="grid grid-cols-4 gap-3">
              <div class="p-3 rounded-xl bg-[var(--brand-soft)] border border-[var(--brand)]/25 text-center">
                <span class="text-2xl font-bold text-[var(--brand-text)] block">{catalog.length}</span>
                <span class="text-[11px] text-[var(--text-muted)] font-mono uppercase">{t("settings.navProviders")}</span>
              </div>
              <div class="p-3 rounded-xl bg-warning/10 border border-warning/20 text-center">
                <span class="text-2xl font-bold text-warning block">{curatedModelCount}+</span>
                <span class="text-[11px] text-[var(--text-muted)] font-mono uppercase">{t("settings.statModels")}</span>
              </div>
              <div class="p-3 rounded-xl bg-[var(--brand-soft)] border border-[var(--brand)]/25 text-center">
                <span class="text-2xl font-bold text-[var(--brand-text)] block">135+</span>
                <span class="text-[11px] text-[var(--text-muted)] font-mono uppercase">{t("settings.statMcpTools")}</span>
              </div>
              <div class="p-3 rounded-xl bg-success/10 border border-success/20 text-center">
                <span class="text-2xl font-bold text-success block">1.5K+</span>
                <span class="text-[11px] text-[var(--text-muted)] font-mono uppercase">{t("settings.statSkills")}</span>
              </div>
            </div>
            <div class="p-4 rounded-2xl border border-[var(--hairline)] bg-card/60 text-center">
              <p class="text-xs text-[var(--text-muted)]">{t("settings.sovereignty")}</p>
            </div>
          </div>
        </div>
      {/if}

    </div>
  </div>
</div>
<WhatsNew open={showWhatsNew} onClose={() => (showWhatsNew = false)} />
{/if}
