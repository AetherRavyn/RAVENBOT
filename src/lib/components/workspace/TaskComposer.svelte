<script lang="ts">
  /**
   * Start durable background work without hiding it in a chat composer.
   *
   * Templates only prefill the brief. Submission creates a normal agent_tasks
   * row and its visible task thread; the parent offers a queued-start Undo.
   */
  import { onMount, tick } from "svelte";
  import { Check, Loader2, Search, Telescope, Rocket, LifeBuoy, X } from "@lucide/svelte";
  import { t } from "$lib/i18n";
  import { supportsExplicitHostedSearch } from "$lib/hostedSearch";
  import { rememberFocus, trapFocus } from "$lib/a11y";
  import { workspace } from "$lib/workspace.svelte";
  import SimpleSelect from "$lib/components/SimpleSelect.svelte";
  import { TASK_TEMPLATES, type TaskTemplate, type TaskTemplateId } from "$lib/taskTemplates";
  import type { AgentTask, CreateAgentTaskInput } from "$lib/agentTasks.svelte";

  interface Props {
    initialBotId?: string | null;
    onClose: () => void;
    onCreate: (input: CreateAgentTaskInput) => Promise<AgentTask>;
    onCreated: (task: AgentTask) => void;
  }

  let { initialBotId = null, onClose, onCreate, onCreated }: Props = $props();

  const ICONS = { review: Search, research: Telescope, release: Rocket, support: LifeBuoy } as const;
  const MAX_TITLE = 120;
  const MAX_INSTRUCTION = 8_000;
  const MAX_EXPECTED = 2_000;

  let dialogEl = $state<HTMLElement | null>(null);
  let titleInput = $state<HTMLInputElement | null>(null);
  let restoreFocus: (() => void) | null = null;
  let taskId = $state(globalThis.crypto.randomUUID());
  let targetBotId = $state("");
  let title = $state("");
  let instruction = $state("");
  let expectedResult = $state("");
  let lockBrowser = $state(false);
  let hostedSearch = $state(false);
  let selectedTemplate = $state<TaskTemplateId | null>(null);
  let busy = $state(false);
  let error = $state("");
  let idempotencyConflict = $state(false);

  const bots = $derived(workspace.bots as Array<{
    id: string;
    name: string;
    config?: { model_provider?: string; model_id?: string; hosted_web_search?: boolean };
  }>);
  const agentOptions = $derived(bots.map((bot) => ({ value: bot.id, label: bot.name })));
  const selectedBot = $derived(bots.find((bot) => bot.id === targetBotId));
  const hostedSearchProviderSupported = $derived(
    selectedBot?.config?.model_provider?.toLowerCase() === "openrouter",
  );
  const hostedSearchSupported = $derived(
    supportsExplicitHostedSearch(selectedBot?.config?.model_provider, selectedBot?.config?.model_id),
  );
  const titleCount = $derived(Array.from(title).length);
  const instructionCount = $derived(Array.from(instruction).length);
  const expectedCount = $derived(Array.from(expectedResult).length);

  onMount(() => {
    const validInitial = bots.some((bot) => bot.id === initialBotId);
    targetBotId = validInitial ? initialBotId! : (bots[0]?.id ?? "");
    restoreFocus = rememberFocus();
    void tick().then(() => titleInput?.focus());
    return () => restoreFocus?.();
  });

  $effect(() => {
    hostedSearch = hostedSearchSupported && Boolean(selectedBot?.config?.hosted_web_search);
  });

  $effect(() => {
    const element = dialogEl;
    if (!element) return;
    return trapFocus(element);
  });

  $effect(() => {
    if (busy) dialogEl?.focus();
  });

  function selectTemplate(template: TaskTemplate) {
    selectedTemplate = template.id;
    title = t(template.titleKey);
    instruction = t(template.instructionKey);
    expectedResult = t(template.expectedResultKey);
    lockBrowser = template.browser;
    error = "";
  }

  function clearTemplate() {
    selectedTemplate = null;
    title = "";
    instruction = "";
    expectedResult = "";
    lockBrowser = false;
    error = "";
    void tick().then(() => titleInput?.focus());
  }

  function validationKey(): "tasks.agentRequired" | "tasks.titleRequired" | "tasks.titleTooLong" | "tasks.instructionRequired" | "tasks.instructionTooLong" | "tasks.expectedTooLong" | null {
    if (!targetBotId) return "tasks.agentRequired";
    if (!title.trim()) return "tasks.titleRequired";
    if (titleCount > MAX_TITLE) return "tasks.titleTooLong";
    if (!instruction.trim()) return "tasks.instructionRequired";
    if (instructionCount > MAX_INSTRUCTION) return "tasks.instructionTooLong";
    if (expectedCount > MAX_EXPECTED) return "tasks.expectedTooLong";
    return null;
  }

  async function submit(event?: SubmitEvent) {
    event?.preventDefault();
    if (busy || idempotencyConflict) return;
    const invalid = validationKey();
    if (invalid) {
      const max = invalid === "tasks.titleTooLong"
        ? MAX_TITLE
        : invalid === "tasks.instructionTooLong"
          ? MAX_INSTRUCTION
          : MAX_EXPECTED;
      error = t(invalid, { max: String(max) });
      return;
    }
    busy = true;
    error = "";
    try {
      const task = await onCreate({
        taskId,
        targetBotId,
        title,
        instruction,
        expectedResult,
        resources: lockBrowser ? ["browser"] : [],
        hostedWebSearch: hostedSearchSupported && hostedSearch,
      });
      onCreated(task);
    } catch (cause) {
      error = String(cause);
      idempotencyConflict = error.includes("different request");
    } finally {
      busy = false;
    }
  }

  function startAsNewTask() {
    if (busy) return;
    taskId = globalThis.crypto.randomUUID();
    idempotencyConflict = false;
    error = "";
    void submit();
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === "Escape" && !busy) {
      event.stopPropagation();
      onClose();
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="fixed inset-0 z-[60] flex items-center justify-center bg-[var(--scrim)] p-4"
  onclick={(event) => {
    if (event.target === event.currentTarget && !busy) onClose();
  }}
>
  <div
    class="modal-panel flex max-h-[94vh] w-full max-w-2xl flex-col"
    role="dialog"
    aria-modal="true"
    aria-labelledby="new-task-title"
    aria-describedby="new-task-description"
    tabindex="-1"
    bind:this={dialogEl}
    onkeydown={handleKeydown}
    onclick={(event) => event.stopPropagation()}
  >
    <header class="flex items-start justify-between gap-3 border-b border-[var(--hairline)] px-5 py-4">
      <div class="min-w-0">
        <h2 id="new-task-title" class="text-sm font-bold text-[var(--text-primary)]">{t("tasks.newTask")}</h2>
        <p id="new-task-description" class="mt-1 text-[11px] leading-5 text-[var(--text-tertiary)]">{t("tasks.newTaskHint")}</p>
      </div>
      <button
        type="button"
        class="flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-lg text-[var(--text-tertiary)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] disabled:opacity-50"
        aria-label={t("ui.close")}
        disabled={busy}
        onclick={onClose}
      >
        <X class="size-4" />
      </button>
    </header>

    <form id="new-task-form" class="flex min-h-0 flex-1 flex-col overflow-hidden" novalidate onsubmit={submit}>
      <div class="min-h-0 flex-1 space-y-3.5 overflow-y-auto px-5 py-4">
        <section class="space-y-2" aria-labelledby="task-template-heading">
          <div class="flex flex-wrap items-baseline justify-between gap-2">
            <h3 id="task-template-heading" class="text-[11px] font-bold uppercase tracking-wider text-[var(--text-muted)]">{t("tasks.templates.title")}</h3>
            {#if selectedTemplate}
              <button type="button" class="text-[11px] font-semibold text-[var(--brand-text)] hover:underline cursor-pointer" onclick={clearTemplate}>
                {t("tasks.templates.blank")}
              </button>
            {/if}
          </div>
          <div class="grid gap-1.5 sm:grid-cols-2" role="group" aria-labelledby="task-template-heading">
            {#each TASK_TEMPLATES as template (template.id)}
              {@const Icon = ICONS[template.icon]}
              {@const selected = selectedTemplate === template.id}
              <button
                type="button"
                class="flex min-w-0 items-start gap-2 rounded-xl border px-2.5 py-2 text-left cursor-pointer transition-colors {selected
                  ? 'border-[var(--brand)] bg-[var(--brand-soft)]'
                  : 'border-[var(--hairline)] bg-[var(--surface-2)] hover:border-[var(--hairline-strong)] hover:bg-[var(--surface-3)]'}"
                aria-pressed={selected}
                onclick={() => selectTemplate(template)}
              >
                <span class="mt-0.5 flex size-6 shrink-0 items-center justify-center rounded-lg border border-[var(--hairline)] bg-[var(--surface-1)] text-[var(--brand-text)]">
                  <Icon class="size-3.5" />
                </span>
                <span class="min-w-0 flex-1">
                  <span class="flex items-center gap-1">
                    <span class="truncate text-xs font-semibold text-[var(--text-primary)]">{t(template.nameKey)}</span>
                    {#if selected}<Check class="size-3 shrink-0 text-[var(--success-text)]" aria-hidden="true" />{/if}
                  </span>
                  <span class="mt-0.5 line-clamp-2 text-[11px] leading-4 text-[var(--text-tertiary)]">{t(template.descriptionKey)}</span>
                </span>
              </button>
            {/each}
          </div>
          <p class="text-[11px] leading-4 text-[var(--text-muted)]">{t("tasks.templates.hint")}</p>
        </section>

        <div class="space-y-1.5">
          <label for="new-task-agent" class="text-[11px] font-semibold text-[var(--text-secondary)]">{t("tasks.agent")}</label>
          <SimpleSelect
            id="new-task-agent"
            value={targetBotId}
            options={agentOptions}
            onValueChange={(value) => (targetBotId = value)}
            placeholder={t("tasks.agentRequired")}
            ariaLabel={t("tasks.agent")}
          />
        </div>

        <div class="space-y-1.5">
          <div class="flex items-baseline justify-between gap-2">
            <label for="new-task-name" class="text-[11px] font-semibold text-[var(--text-secondary)]">{t("tasks.titleField")}</label>
            <span class="font-mono text-[11px] text-[var(--text-muted)]">{titleCount}/{MAX_TITLE}</span>
          </div>
          <input
            id="new-task-name"
            bind:this={titleInput}
            bind:value={title}
            required
            autocomplete="off"
            class="h-9 w-full rounded-lg border border-[var(--hairline)] bg-[var(--surface-2)] px-2.5 text-xs text-[var(--text-primary)] outline-none transition-colors focus:border-[var(--brand)]"
          />
        </div>

        <div class="space-y-1.5">
          <div class="flex items-baseline justify-between gap-2">
            <label for="new-task-instruction" class="text-[11px] font-semibold text-[var(--text-secondary)]">{t("tasks.instruction")}</label>
            <span class="font-mono text-[11px] text-[var(--text-muted)]">{instructionCount}/{MAX_INSTRUCTION}</span>
          </div>
          <textarea
            id="new-task-instruction"
            bind:value={instruction}
            required
            rows={5}
            class="w-full resize-y rounded-lg border border-[var(--hairline)] bg-[var(--surface-2)] px-2.5 py-2 text-xs leading-5 text-[var(--text-primary)] outline-none transition-colors focus:border-[var(--brand)]"
          ></textarea>
        </div>

        <div class="space-y-1.5">
          <div class="flex items-baseline justify-between gap-2">
            <label for="new-task-expected" class="text-[11px] font-semibold text-[var(--text-secondary)]">{t("tasks.expectedResult")}</label>
            <span class="font-mono text-[11px] text-[var(--text-muted)]">{expectedCount}/{MAX_EXPECTED}</span>
          </div>
          <textarea
            id="new-task-expected"
            bind:value={expectedResult}
            rows={2}
            class="w-full resize-y rounded-lg border border-[var(--hairline)] bg-[var(--surface-2)] px-2.5 py-2 text-xs leading-5 text-[var(--text-primary)] outline-none transition-colors focus:border-[var(--brand)]"
          ></textarea>
        </div>

        <label class="flex cursor-pointer items-start gap-2 rounded-xl border border-[var(--hairline)] bg-[var(--surface-1)] p-3">
          <input type="checkbox" bind:checked={lockBrowser} class="mt-0.5 size-3.5 accent-[var(--brand)]" />
          <span class="min-w-0">
            <span class="block text-xs font-semibold text-[var(--text-secondary)]">{t("tasks.browserLock")}</span>
            <span class="mt-0.5 block text-[11px] leading-4 text-[var(--text-muted)]">{t("tasks.workspaceLockHint")}</span>
          </span>
        </label>

        <label class="flex cursor-pointer items-start gap-2 rounded-xl border border-[var(--hairline)] bg-[var(--surface-1)] p-3">
          <input
            type="checkbox"
            bind:checked={hostedSearch}
            disabled={!hostedSearchSupported}
            class="mt-0.5 size-3.5 accent-[var(--brand)] disabled:cursor-not-allowed"
          />
          <span class="min-w-0">
            <span class="block text-xs font-semibold text-[var(--text-secondary)]">{t("tasks.hostedSearch")}</span>
            <span class="mt-0.5 block text-[11px] leading-4 text-[var(--text-muted)]">
              {hostedSearchSupported
                ? t("tasks.hostedSearchHint")
                : hostedSearchProviderSupported
                  ? t("settings.hostedSearchModelUnsupported")
                  : t("settings.hostedSearchUnsupported")}
            </span>
          </span>
        </label>

        {#if error}
          <div class="space-y-2 rounded-lg border border-[var(--danger-border)] bg-[var(--danger-soft)] px-2.5 py-2 text-[11px] leading-5 text-[var(--danger-text)]" role="alert">
            <p class="break-words">{idempotencyConflict ? t("tasks.idempotencyConflict") : error}</p>
            {#if idempotencyConflict}
              <p class="break-words text-[var(--text-muted)]">{error}</p>
              <button type="button" class="inline-flex h-7 items-center rounded-md border border-[var(--danger-border)] px-2 text-[11px] font-semibold hover:bg-[var(--surface-1)] cursor-pointer" onclick={startAsNewTask}>
                {t("tasks.startNew")}
              </button>
            {/if}
          </div>
        {/if}
      </div>

      <footer class="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--hairline)] px-5 py-3">
        <p class="max-w-xs text-[11px] leading-4 text-[var(--text-muted)]">{t("tasks.reviewHint")}</p>
        <div class="flex shrink-0 items-center gap-2">
          <button type="button" class="inline-flex h-8 items-center rounded-lg border border-[var(--hairline)] bg-[var(--surface-2)] px-3 text-xs font-semibold text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer disabled:opacity-50" disabled={busy} onclick={onClose}>
            {t("ui.cancel")}
          </button>
          <button type="submit" class="inline-flex h-8 items-center gap-1.5 rounded-lg bg-[var(--brand)] px-3 text-xs font-semibold text-[var(--text-on-light)] hover:bg-[var(--brand-hover)] cursor-pointer disabled:opacity-50" disabled={busy || idempotencyConflict || bots.length === 0}>
            {#if busy}<Loader2 class="size-3.5 animate-spin" />{:else}<Rocket class="size-3.5" />{/if}
            {t("tasks.start")}
          </button>
        </div>
      </footer>
    </form>
  </div>
</div>
