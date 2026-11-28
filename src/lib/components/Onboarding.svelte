<script lang="ts">
  /**
   * Full-screen first-run flow.
   *
   * The flow is resumable: language is remembered, provider detection is real,
   * The Raven is a real bot, and the last step opens the real office creator.
   * Closing it never fakes completion — the Home checklist remains until all
   * three setup facts exist.
   */
  import { invoke } from "@tauri-apps/api/core";
  import CreateChatRoom from "$lib/components/CreateChatRoom.svelte";
  import SimpleSelect from "$lib/components/SimpleSelect.svelte";
  import {
    Key,
    ChevronRight,
    X,
    Sparkles,
    Bot,
    Loader2,
    CheckCircle2,
    AlertTriangle,
    Building2,
    Check,
    RefreshCw,
  } from "@lucide/svelte";
  import {
    getAvailableLocales,
    localeState,
    setLocale,
    type Locale,
  } from "$lib/i18n";
  import { t } from "$lib/i18n";
  import { hasUsableModelProvider } from "$lib/workspace/setup";

  interface Props {
    open: boolean;
    onOpenSettings: () => void;
    onSkip: () => void;
    bots?: any[];
    officeCount?: number;
    onOfficeCreated?: (room: any) => void;
  }

  let {
    open,
    onOpenSettings,
    onSkip,
    bots = [],
    officeCount = 0,
    onOfficeCreated,
  }: Props = $props();

  type Step = 0 | 1 | 2 | 3;
  let step = $state<Step>(0);
  let checking = $state(false);
  let creating = $state(false);
  let loadingModels = $state(false);
  let modelSeq = 0;
  let error = $state<string | null>(null);
  let agentName = $state("The Raven");
  let provider = $state("");
  let model = $state("");
  let configuredProviders = $state<string[]>([]);
  let existingAgent = $state<any | null>(null);
  let localModels = $state<any[]>([]);
  let cloudModels = $state<any[]>([]);
  let languageChosen = $state(false);
  let showCreateOffice = $state(false);

  let localAvailable = $derived(localModels.length > 0);
  let preferredLocal = $derived(
    localModels.find((item: any) => item.supports_tools) ?? localModels[0] ?? null,
  );
  let providerReady = $derived(
    hasUsableModelProvider(existingAgent, configuredProviders, localModels.length),
  );
  let hasOffice = $derived(officeCount > 0);
  let providerOptions = $derived([
    ...configuredProviders.map((id) => ({ value: id, label: id })),
    ...(localAvailable ? [{ value: "ollama", label: "Ollama" }] : []),
  ]);
  let modelOptions = $derived(
    provider === "ollama"
      ? localModels.map((item: any) => ({
          value: String(item.id || item.name || ""),
          label: String(item.name || item.id || ""),
        }))
      : cloudModels.map((item: any) => ({
          value: String(item.id || item.name || ""),
          label: String(item.name || item.id || ""),
        })),
  );

  let progress = $derived([
    { id: 0 as const, label: t("onboarding.stepLanguage"), done: languageChosen || step > 0 },
    { id: 1 as const, label: t("onboarding.stepProvider"), done: providerReady },
    { id: 2 as const, label: t("onboarding.stepAgent"), done: Boolean(existingAgent) },
    { id: 3 as const, label: t("onboarding.stepOffice"), done: hasOffice },
  ]);

  function readLanguageChoice(): boolean {
    try {
      return localStorage.getItem("raven.onboarding.language") === "1";
    } catch {
      return false;
    }
  }

  function chooseLanguage(code: Locale) {
    setLocale(code);
    languageChosen = true;
    try {
      localStorage.setItem("raven.onboarding.language", "1");
    } catch {
      /* the choice still applies for this session */
    }
  }

  async function loadCloudModels(id: string, preserve = false) {
    if (!id || id === "ollama") return;
    const seq = ++modelSeq;
    loadingModels = true;
    try {
      const models = await invoke<any[]>("fetch_provider_models", { provider: id });
      if (seq !== modelSeq) return;
      cloudModels = Array.isArray(models) ? models : [];
      if (!preserve || !model) model = String(cloudModels[0]?.id || "");
    } catch {
      if (seq === modelSeq) cloudModels = [];
    } finally {
      if (seq === modelSeq) loadingModels = false;
    }
  }

  function selectProvider(id: string) {
    modelSeq += 1;
    provider = id;
    model = "";
    cloudModels = [];
    if (id === "ollama") {
      model = String(preferredLocal?.id || preferredLocal?.name || "");
      return;
    }
    void loadCloudModels(id);
  }

  async function check() {
    modelSeq += 1;
    loadingModels = false;
    checking = true;
    error = null;
    try {
      const [keys, agent, local, def] = await Promise.all([
        invoke<string[]>("get_configured_providers"),
        invoke<any>("get_default_agent").catch(() => null),
        invoke<any>("probe_ollama").catch(() => null),
        invoke<any>("get_default_model").catch(() => null),
      ]);
      configuredProviders = Array.isArray(keys)
        ? keys.filter((id) => id !== "ollama" && id !== "local")
        : [];
      existingAgent = agent ?? null;
      localModels = Array.isArray(local?.models) ? local.models : [];
      languageChosen = readLanguageChoice();
      const ready = hasUsableModelProvider(
        existingAgent,
        configuredProviders,
        localModels.length,
      );

      const defaultProvider = String(def?.provider || "");
      const defaultModel = String(def?.model || "");
      const agentProvider = String(existingAgent?.config?.model_provider || "");
      provider =
        agentProvider ||
        (configuredProviders.includes(defaultProvider)
          ? defaultProvider
          : configuredProviders[0] || (localAvailable ? "ollama" : defaultProvider));
      model =
        String(existingAgent?.config?.model_id || "") ||
        (provider === defaultProvider
          ? defaultModel
          : provider === "ollama"
            ? String(preferredLocal?.id || preferredLocal?.name || "")
            : "");

      if (!languageChosen) step = 0;
      else if (!ready) step = 1;
      else if (!existingAgent) step = 2;
      else step = 3;
    } catch (cause) {
      error = String(cause);
      step = 1;
    } finally {
      checking = false;
    }
  }

  // Re-check whenever the overlay opens. Settings can add a key while this is
  // mounted; Workspace hides and resumes the flow around that Settings visit.
  $effect(() => {
    if (open) void check();
  });

  async function createAgent() {
    if (creating) return;
    creating = true;
    error = null;
    try {
      const bot = await invoke<any>("create_default_agent", {
        name: agentName.trim() || "The Raven",
        provider: provider || undefined,
        model: model || undefined,
      });
      window.dispatchEvent(new CustomEvent("bots-changed"));
      existingAgent = bot;
      step = 3;
    } catch (cause) {
      error = String(cause);
    } finally {
      creating = false;
    }
  }
</script>

{#if open}
  <div
    class="fixed inset-0 z-50 flex bg-[var(--surface-0)]"
    role="dialog"
    aria-modal="true"
    aria-labelledby="onboarding-title"
  >
    <div class="flex h-full w-full flex-col sm:flex-row">
      <aside class="border-b border-[var(--hairline)] bg-[var(--surface-1)] p-4 sm:w-72 sm:shrink-0 sm:border-b-0 sm:border-r sm:p-6">
        <div class="flex items-center gap-3">
          <span class="flex size-10 items-center justify-center rounded-xl border border-[var(--brand)]/30 bg-[var(--brand-soft)] text-[var(--brand-text)]">
            <Sparkles class="size-5" />
          </span>
          <div class="min-w-0">
            <p class="text-sm font-bold text-[var(--text-primary)]">RAVENBOT</p>
            <p class="text-[11px] text-[var(--text-muted)]">{t("onboarding.progress")}</p>
          </div>
          <button
            type="button"
            class="ml-auto flex size-7 items-center justify-center rounded-lg text-[var(--text-tertiary)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] cursor-pointer"
            aria-label={t("onboarding.close")}
            onclick={onSkip}
          >
            <X class="size-4" />
          </button>
        </div>

        <ol class="mt-5 grid grid-cols-4 gap-1 sm:mt-8 sm:space-y-2">
          {#each progress as item (item.id)}
            <li class="min-w-0">
              <div class="flex flex-col items-center gap-1 rounded-lg px-1 py-1.5 text-center sm:flex-row sm:gap-2 sm:px-2 sm:text-left {item.id === step ? 'bg-[var(--brand-soft)] text-[var(--brand-text)]' : 'text-[var(--text-muted)]'}">
                <span class="flex size-5 shrink-0 items-center justify-center rounded-full border {item.done ? 'border-[var(--success-text)] bg-[var(--success-soft)] text-[var(--success-text)]' : 'border-[var(--hairline-strong)] bg-[var(--surface-2)]'}">
                  {#if item.done}
                    <Check class="size-3" />
                  {:else}
                    <span class="font-mono text-[11px]">{item.id + 1}</span>
                  {/if}
                </span>
                <span class="hidden truncate text-[11px] font-semibold sm:block">{item.label}</span>
                <span class="truncate text-[11px] font-semibold sm:hidden">{item.label}</span>
              </div>
            </li>
          {/each}
        </ol>
      </aside>

      <main class="flex min-h-0 flex-1 flex-col overflow-y-auto">
        <header class="border-b border-[var(--hairline)] px-5 py-5 sm:px-10 sm:py-7">
          <h1 id="onboarding-title" class="text-xl font-bold tracking-tight text-[var(--text-primary)]">
            {step === 0
              ? t("onboarding.languageStep")
              : step === 1
                ? t("onboarding.providerStep")
                : step === 2
                  ? t("onboarding.agentStep")
                  : t("onboarding.officeStep")}
          </h1>
          <p class="mt-1 text-xs text-[var(--text-tertiary)]">
            {step === 0
              ? t("onboarding.languageHint")
              : step === 1
                ? t("onboarding.providerHint")
                : step === 2
                  ? t("onboarding.agentIntro")
                  : t("onboarding.officeIntro")}
          </p>
        </header>

        <div class="mx-auto w-full max-w-2xl flex-1 px-5 py-6 sm:px-10 sm:py-8">
          {#if checking}
            <div class="flex items-center gap-2 text-xs text-[var(--text-tertiary)]" role="status">
              <Loader2 class="size-4 animate-spin" />
              {t("onboarding.checking")}
            </div>
          {:else if step === 0}
            <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
              {#each getAvailableLocales() as locale (locale.code)}
                <button
                  type="button"
                  class="flex items-center justify-between gap-3 rounded-xl border px-3 py-2.5 text-left cursor-pointer {localeState.current === locale.code
                    ? 'border-[var(--brand)] bg-[var(--brand-soft)]'
                    : 'border-[var(--hairline)] bg-[var(--surface-1)] hover:border-[var(--hairline-strong)] hover:bg-[var(--surface-2)]'}"
                  aria-pressed={localeState.current === locale.code}
                  onclick={() => chooseLanguage(locale.code)}
                >
                  <span class="min-w-0">
                    <span class="block text-xs font-semibold text-[var(--text-primary)]">{locale.nativeName}</span>
                    <span class="block text-[11px] text-[var(--text-muted)]">{locale.name}</span>
                  </span>
                  {#if localeState.current === locale.code}
                    <Check class="size-4 shrink-0 text-[var(--brand-text)]" />
                  {/if}
                </button>
              {/each}
            </div>
          {:else if step === 1}
            <div class="space-y-4">
              {#if providerReady}
                <div class="rounded-xl border border-[var(--success-text)]/30 bg-[var(--success-soft)] p-3.5">
                  <div class="flex items-center gap-2 text-xs font-bold text-[var(--success-text)]">
                    <CheckCircle2 class="size-4" />
                    {t("onboarding.providerReady")}
                  </div>
                  <p class="mt-1 text-[11px] leading-5 text-[var(--text-secondary)]">{t("onboarding.providerReadyHint")}</p>
                </div>
              {:else}
                <div class="rounded-xl border border-[var(--warning-border)] bg-[var(--warning-soft)] p-3.5 text-xs leading-5 text-[var(--warning-text)]">
                  {t("onboarding.providerMissing")}
                </div>
              {/if}

              {#if localAvailable && preferredLocal}
                <section>
                  <h2 class="text-xs font-bold text-[var(--text-primary)]">{t("onboarding.localDetected")}</h2>
                  <p class="mt-1 text-[11px] text-[var(--text-muted)]">
                    {localModels.length === 1
                      ? t("onboarding.localModelOne")
                      : t("onboarding.localModels", { count: localModels.length })}
                  </p>
                  <div class="mt-2 grid gap-2 sm:grid-cols-2">
                    {#each localModels as localModel (localModel.id || localModel.name)}
                      <button
                        type="button"
                        class="rounded-xl border border-[var(--hairline)] bg-[var(--surface-1)] px-3 py-2 text-left cursor-pointer hover:border-[var(--brand)] hover:bg-[var(--brand-soft)]"
                        onclick={() => {
                          provider = "ollama";
                          model = String(localModel.id || localModel.name || "");
                          step = 2;
                        }}
                      >
                        <span class="block text-xs font-semibold text-[var(--text-primary)]">{localModel.name || localModel.id}</span>
                        <span class="mt-0.5 block font-mono text-[11px] text-[var(--text-muted)]">{localModel.id}</span>
                      </button>
                    {/each}
                  </div>
                </section>
              {/if}

              {#if configuredProviders.length > 0}
                <section>
                  <h2 class="text-xs font-bold text-[var(--text-primary)]">{t("onboarding.connectedProviders")}</h2>
                  <div class="mt-2 flex flex-wrap gap-1.5">
                    {#each configuredProviders as id (id)}
                      <span class="rounded-full border border-[var(--hairline)] bg-[var(--surface-2)] px-2 py-1 font-mono text-[11px] text-[var(--text-secondary)]">{id}</span>
                    {/each}
                  </div>
                </section>
              {/if}

              {#if error}
                <p class="flex items-start gap-1.5 text-xs text-[var(--danger-text)]" role="alert">
                  <AlertTriangle class="mt-0.5 size-3.5 shrink-0" />
                  <span>{error}</span>
                </p>
              {/if}
            </div>
          {:else if step === 2}
            {#if existingAgent}
              <div class="rounded-xl border border-[var(--success-text)]/30 bg-[var(--success-soft)] p-4">
                <div class="flex items-center gap-2 text-xs font-bold text-[var(--success-text)]">
                  <CheckCircle2 class="size-4" />
                  {t("onboarding.ready")}
                </div>
                <p class="mt-2 text-xs leading-5 text-[var(--text-secondary)]">
                  {t("onboarding.readyBody", { name: existingAgent.name || "The Raven" })}
                </p>
                <p class="mt-1 text-[11px] text-[var(--text-muted)]">{t("onboarding.readyHint")}</p>
              </div>
            {:else}
              <div class="space-y-4">
                <div class="space-y-1.5">
                  <label for="onboarding-agent-name" class="text-[11px] font-semibold text-[var(--text-tertiary)]">
                    {t("onboarding.agentNameLabel")}
                  </label>
                  <input
                    id="onboarding-agent-name"
                    bind:value={agentName}
                    class="h-9 w-full rounded-xl border border-[var(--hairline)] bg-[var(--surface-2)] px-3 text-xs text-[var(--text-primary)] focus:border-[var(--brand)] focus:outline-none"
                    placeholder={t("onboarding.agentNamePlaceholder")}
                  />
                </div>

                <div class="grid gap-3 sm:grid-cols-2">
                  <div class="space-y-1.5">
                    <span class="text-[11px] font-semibold text-[var(--text-tertiary)]">{t("settings.navProviders")}</span>
                    {#if providerOptions.length}
                      <SimpleSelect
                        value={provider}
                        options={providerOptions}
                        onValueChange={selectProvider}
                        class="h-9 w-full rounded-xl text-xs"
                      />
                    {/if}
                  </div>
                  <div class="space-y-1.5">
                    <span class="text-[11px] font-semibold text-[var(--text-tertiary)]">{t("onboarding.modelLabel")}</span>
                    {#if loadingModels}
                      <div class="flex h-9 items-center gap-2 text-[11px] text-[var(--text-muted)]">
                        <Loader2 class="size-3.5 animate-spin" />
                        {t("onboarding.loadingModels")}
                      </div>
                    {:else if modelOptions.length}
                      <SimpleSelect
                        value={model}
                        options={modelOptions}
                        onValueChange={(id) => (model = id)}
                        class="h-9 w-full rounded-xl text-xs"
                      />
                    {:else}
                      <input
                        bind:value={model}
                        class="h-9 w-full rounded-xl border border-[var(--hairline)] bg-[var(--surface-2)] px-3 font-mono text-xs text-[var(--text-primary)] focus:border-[var(--brand)] focus:outline-none"
                        placeholder={t("onboarding.modelPlaceholder")}
                      />
                    {/if}
                  </div>
                </div>

                <div class="rounded-xl border border-[var(--hairline)] bg-[var(--surface-2)] px-3 py-2.5">
                  <div class="flex items-center gap-2 text-[11px] text-[var(--text-tertiary)]">
                    <Bot class="size-3.5 shrink-0 text-[var(--brand-text)]" />
                    <span class="font-semibold text-[var(--text-secondary)]">{t("onboarding.modelLabel")}</span>
                    <span class="ml-auto truncate font-mono">{provider}/{model || "—"}</span>
                  </div>
                  <p class="mt-1 text-[11px] leading-5 text-[var(--text-muted)]">{t("onboarding.modelHint")}</p>
                </div>

                {#if error}
                  <p class="flex items-start gap-1.5 text-xs text-[var(--danger-text)]" role="alert">
                    <AlertTriangle class="mt-0.5 size-3.5 shrink-0" />
                    <span>{error}</span>
                  </p>
                {/if}
              </div>
            {/if}
          {:else}
            <div class="space-y-4">
              {#if hasOffice}
                <div class="rounded-xl border border-[var(--success-text)]/30 bg-[var(--success-soft)] p-4">
                  <div class="flex items-center gap-2 text-xs font-bold text-[var(--success-text)]">
                    <CheckCircle2 class="size-4" />
                    {t("onboarding.officeReady")}
                  </div>
                  <p class="mt-2 text-xs leading-5 text-[var(--text-secondary)]">{t("onboarding.officeReadyBody")}</p>
                </div>
              {:else}
                <div class="rounded-2xl border border-[var(--hairline)] bg-[var(--surface-1)] p-5">
                  <span class="flex size-11 items-center justify-center rounded-xl border border-[var(--brand)]/30 bg-[var(--brand-soft)] text-[var(--brand-text)]">
                    <Building2 class="size-5" />
                  </span>
                  <h2 class="mt-3 text-sm font-bold text-[var(--text-primary)]">{t("onboarding.officeCreate")}</h2>
                  <p class="mt-1 text-xs leading-5 text-[var(--text-tertiary)]">{t("onboarding.officeCreateHint")}</p>
                  <button
                    type="button"
                    class="mt-4 inline-flex h-9 items-center gap-1.5 rounded-xl bg-[var(--brand)] px-4 text-xs font-semibold text-[var(--text-on-light)] hover:bg-[var(--brand-hover)] cursor-pointer"
                    onclick={() => (showCreateOffice = true)}
                  >
                    <Building2 class="size-3.5" />
                    {t("office.createFirst")}
                  </button>
                </div>
              {/if}
            </div>
          {/if}
        </div>

        <footer class="flex items-center justify-between gap-3 border-t border-[var(--hairline)] px-5 py-4 sm:px-10">
          <button
            type="button"
            class="text-[11px] text-[var(--text-tertiary)] hover:text-[var(--text-primary)] cursor-pointer"
            onclick={onSkip}
          >
            {t("onboarding.skip")}
          </button>
          <div class="flex items-center gap-2">
            {#if step === 1}
              <button
                type="button"
                class="inline-flex h-9 items-center gap-1.5 rounded-xl border border-[var(--hairline)] bg-[var(--surface-2)] px-3 text-xs text-[var(--text-secondary)] hover:bg-[var(--surface-3)] cursor-pointer disabled:opacity-50"
                onclick={check}
                disabled={checking}
              >
                {#if checking}<Loader2 class="size-3.5 animate-spin" />{:else}<RefreshCw class="size-3.5" />{/if}
                {t("onboarding.connected")}
              </button>
              <button
                type="button"
                class="inline-flex h-9 items-center gap-1.5 rounded-xl border border-[var(--hairline)] bg-[var(--surface-2)] px-3 text-xs text-[var(--text-secondary)] hover:bg-[var(--surface-3)] cursor-pointer"
                onclick={onOpenSettings}
              >
                <Key class="size-3.5" />
                {t("onboarding.openSettings")}
              </button>
              {#if providerReady}
                <button
                  type="button"
                  class="inline-flex h-9 items-center gap-1.5 rounded-xl bg-[var(--brand)] px-4 text-xs font-semibold text-[var(--text-on-light)] hover:bg-[var(--brand-hover)] cursor-pointer"
                  onclick={() => (step = 2)}
                >
                  {t("onboarding.continue")}
                  <ChevronRight class="size-3.5" />
                </button>
              {/if}
            {:else if step === 2}
              {#if existingAgent}
                <button
                  type="button"
                  class="inline-flex h-9 items-center gap-1.5 rounded-xl bg-[var(--brand)] px-4 text-xs font-semibold text-[var(--text-on-light)] hover:bg-[var(--brand-hover)] cursor-pointer"
                  onclick={() => (step = 3)}
                >
                  {t("onboarding.continue")}
                  <ChevronRight class="size-3.5" />
                </button>
              {:else}
                <button
                  type="button"
                  class="inline-flex h-9 items-center gap-1.5 rounded-xl bg-[var(--brand)] px-4 text-xs font-semibold text-[var(--text-on-light)] hover:bg-[var(--brand-hover)] cursor-pointer disabled:opacity-50"
                  onclick={createAgent}
                  disabled={creating || !provider || !model}
                >
                  {#if creating}<Loader2 class="size-3.5 animate-spin" />{:else}<Sparkles class="size-3.5" />{/if}
                  {creating ? t("onboarding.creating") : t("onboarding.create")}
                </button>
              {/if}
            {:else if step === 3}
              <button
                type="button"
                class="inline-flex h-9 items-center gap-1.5 rounded-xl bg-[var(--brand)] px-4 text-xs font-semibold text-[var(--text-on-light)] hover:bg-[var(--brand-hover)] cursor-pointer"
                onclick={onSkip}
              >
                {t("onboarding.start")}
                <ChevronRight class="size-3.5" />
              </button>
            {:else}
              <button
                type="button"
                class="inline-flex h-9 items-center gap-1.5 rounded-xl bg-[var(--brand)] px-4 text-xs font-semibold text-[var(--text-on-light)] hover:bg-[var(--brand-hover)] cursor-pointer"
                onclick={() => (step = 1)}
              >
                {t("onboarding.continue")}
                <ChevronRight class="size-3.5" />
              </button>
            {/if}
          </div>
        </footer>
      </main>
    </div>

    <CreateChatRoom
      open={showCreateOffice}
      bots={bots}
      onClose={() => (showCreateOffice = false)}
      onCreated={(room) => {
        showCreateOffice = false;
        onOfficeCreated?.(room);
      }}
    />
  </div>
{/if}
