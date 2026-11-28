<script lang="ts">
  /**
   * In-app release notes.
   *
   * The content is parsed from the repository changelog at build time. This is
   * a local overlay, not a remote update feed, and it renders text only.
   */
  import { onMount, tick } from "svelte";
  import { Sparkles, X } from "@lucide/svelte";
  import { t } from "$lib/i18n";
  import { releaseNotes } from "$lib/releaseNotes";

  interface Props {
    open: boolean;
    onClose: () => void;
  }

  let { open, onClose }: Props = $props();
  let sheetEl = $state<HTMLElement | null>(null);

  onMount(() => {
    const handler = (event: KeyboardEvent) => {
      if (!open || event.key !== "Escape") return;
      event.preventDefault();
      onClose();
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  });

  $effect(() => {
    if (open) void tick().then(() => sheetEl?.focus());
  });
</script>

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="fixed inset-0 z-[60] flex items-center justify-center bg-[var(--scrim)] p-4"
    role="dialog"
    aria-modal="true"
    aria-labelledby="whats-new-title"
    tabindex="-1"
    bind:this={sheetEl}
    onclick={(event) => {
      if (event.target === event.currentTarget) onClose();
    }}
  >
    <div class="max-h-[88vh] w-full max-w-xl overflow-y-auto rounded-2xl border border-[var(--hairline)] bg-[var(--surface-1)] p-5 shadow-2xl">
      <header class="flex items-start justify-between gap-3">
        <div class="min-w-0">
          <h2 id="whats-new-title" class="flex items-center gap-2 text-sm font-bold text-[var(--text-primary)]">
            <Sparkles class="size-4 text-[var(--brand-text)]" />
            {t("whatsNew.title")}
          </h2>
          <p class="mt-1 text-xs text-[var(--text-tertiary)]">{t("whatsNew.subtitle")}</p>
          <p class="mt-1 font-mono text-[11px] text-[var(--text-muted)]">
            {t("whatsNew.version")}: {releaseNotes.version}
          </p>
        </div>
        <button
          type="button"
          class="flex size-7 shrink-0 items-center justify-center rounded-lg text-[var(--text-tertiary)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] cursor-pointer"
          aria-label={t("ui.close")}
          onclick={onClose}
        >
          <X class="size-4" />
        </button>
      </header>

      {#if releaseNotes.sections.length === 0}
        <p class="mt-5 text-xs text-[var(--text-muted)]">{t("whatsNew.empty")}</p>
      {:else}
        <div class="mt-4 space-y-4">
          {#each releaseNotes.sections as section (section.title)}
            <section>
              <h3 class="text-xs font-bold text-[var(--text-primary)]">{section.title}</h3>
              {#if section.bullets.length}
                <ul class="mt-1.5 space-y-1.5">
                  {#each section.bullets as bullet, index (index)}
                    <li class="flex gap-2 text-xs leading-5 text-[var(--text-secondary)]">
                      <span class="mt-2 size-1.5 shrink-0 rounded-full bg-[var(--brand)]" aria-hidden="true"></span>
                      <span class="min-w-0">{bullet}</span>
                    </li>
                  {/each}
                </ul>
              {/if}
            </section>
          {/each}
        </div>
      {/if}

      <footer class="mt-5 flex justify-end">
        <button
          type="button"
          class="inline-flex h-8 items-center rounded-lg border border-[var(--hairline)] bg-[var(--surface-2)] px-3 text-xs font-semibold text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer"
          onclick={onClose}
        >
          {t("ui.close")}
        </button>
      </footer>
    </div>
  </div>
{/if}
