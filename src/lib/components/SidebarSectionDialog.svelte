<script lang="ts">
  import { untrack } from "svelte";
  import * as Dialog from "$lib/components/ui/dialog";
  import { Input } from "$lib/components/ui/input";
  import { Label } from "$lib/components/ui/label";
  import { t } from "$lib/i18n";
  import type { SidebarSection } from "$lib/sidebarGroups";

  interface Props {
    section: SidebarSection | null;
    onClose: () => void;
    onSave: (name: string) => Promise<void>;
  }

  let { section, onClose, onSave }: Props = $props();
  let name = $state(untrack(() => section?.name ?? ""));
  let busy = $state(false);
  let error = $state("");
  const max = 40;

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    const trimmed = name.split(/\s+/).join(" ").trim();
    if (!trimmed) {
      error = t("sidebar.sectionNameRequired");
      return;
    }
    if (Array.from(trimmed).length > max) {
      error = t("sidebar.sectionNameTooLong", { max: String(max) });
      return;
    }
    busy = true;
    error = "";
    try {
      await onSave(trimmed);
    } catch (cause) {
      error = String(cause);
    } finally {
      busy = false;
    }
  }
</script>

<Dialog.Root open onOpenChange={(open) => !open && !busy && onClose()}>
  <Dialog.Content class="sm:max-w-md bg-[var(--surface-1)] border-[var(--hairline-strong)] shadow-[var(--shadow-xl)]">
    <Dialog.Header>
      <Dialog.Title class="text-sm font-bold text-[var(--text-primary)]">
        {t(section ? "sidebar.renameSection" : "sidebar.createSection")}
      </Dialog.Title>
      <Dialog.Description class="text-xs leading-5 text-[var(--text-tertiary)]">
        {t(section ? "sidebar.renameSectionHint" : "sidebar.createSectionHint")}
      </Dialog.Description>
    </Dialog.Header>
    <form class="space-y-4" novalidate onsubmit={save}>
      <div class="space-y-1.5">
        <Label for="sidebar-section-name" class="text-[11px]">{t("sidebar.sectionName")}</Label>
        <Input
          id="sidebar-section-name"
          bind:value={name}
          autocomplete="off"
          class="h-9 text-xs bg-[var(--surface-2)]"
          disabled={busy}
        />
        <p class="text-right font-mono text-[11px] text-[var(--text-muted)]">{Array.from(name).length}/{max}</p>
      </div>
      {#if error}
        <p class="rounded-lg border border-[var(--danger-border)] bg-[var(--danger-soft)] px-2.5 py-2 text-[11px] leading-5 text-[var(--danger-text)] break-words" role="alert">{error}</p>
      {/if}
      <Dialog.Footer class="mx-0 mb-0 rounded-none border-t-0 bg-transparent p-0">
        <button type="button" class="inline-flex h-8 items-center rounded-lg border border-[var(--hairline)] bg-[var(--surface-2)] px-3 text-xs font-semibold text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer disabled:opacity-50" disabled={busy} onclick={onClose}>
          {t("ui.cancel")}
        </button>
        <button type="submit" class="inline-flex h-8 items-center rounded-lg bg-[var(--brand)] px-3 text-xs font-semibold text-[var(--text-on-light)] hover:bg-[var(--brand-hover)] cursor-pointer disabled:opacity-50" disabled={busy}>
          {t(section ? "sidebar.saveSection" : "sidebar.createSection")}
        </button>
      </Dialog.Footer>
    </form>
  </Dialog.Content>
</Dialog.Root>
