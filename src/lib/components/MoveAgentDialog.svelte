<script lang="ts">
  import { untrack } from "svelte";
  import * as Dialog from "$lib/components/ui/dialog";
  import SimpleSelect from "$lib/components/SimpleSelect.svelte";
  import { t } from "$lib/i18n";
  import { customGroupId, type SidebarGroupId, type SidebarSection } from "$lib/sidebarGroups";

  interface Props {
    botName: string;
    currentGroupId: SidebarGroupId;
    sections: SidebarSection[];
    awaiting: boolean;
    onClose: () => void;
    onMove: (groupId: SidebarGroupId) => Promise<void>;
  }

  let { botName, currentGroupId, sections, awaiting, onClose, onMove }: Props = $props();
  let target = $state<SidebarGroupId>(untrack(() => currentGroupId));
  let busy = $state(false);
  let error = $state("");

  const options = $derived([
    { value: "pinned", label: t("sidebar.groupPinned") },
    { value: "waiting", label: t("sidebar.groupWaiting"), disabled: true },
    ...sections.map((section) => ({
      value: customGroupId(section.id),
      label: section.name,
      disabled: awaiting && currentGroupId === "waiting",
    })),
    { value: "hidden", label: t("sidebar.groupHidden") },
    { value: "agents", label: t("sidebar.groupAgents"), disabled: awaiting && currentGroupId === "waiting" },
  ]);

  async function move(event: SubmitEvent) {
    event.preventDefault();
    if (busy || target === currentGroupId) {
      onClose();
      return;
    }
    busy = true;
    error = "";
    try {
      await onMove(target);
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
        {t("sidebar.moveAgentTitle", { name: botName })}
      </Dialog.Title>
      <Dialog.Description class="text-xs leading-5 text-[var(--text-tertiary)]">
        {t("sidebar.moveAgentHint")}
      </Dialog.Description>
    </Dialog.Header>
    <form class="space-y-4" novalidate onsubmit={move}>
      <div class="space-y-1.5">
        <label for="move-agent-group" class="text-[11px] font-semibold text-[var(--text-secondary)]">{t("sidebar.moveToSection")}</label>
        <SimpleSelect
          id="move-agent-group"
          value={target}
          {options}
          onValueChange={(value) => (target = value as SidebarGroupId)}
          ariaLabel={t("sidebar.moveToSection")}
          disabled={busy}
        />
      </div>
      {#if error}
        <p class="rounded-lg border border-[var(--danger-border)] bg-[var(--danger-soft)] px-2.5 py-2 text-[11px] leading-5 text-[var(--danger-text)] break-words" role="alert">{error}</p>
      {/if}
      <Dialog.Footer class="mx-0 mb-0 rounded-none border-t-0 bg-transparent p-0">
        <button type="button" class="inline-flex h-8 items-center rounded-lg border border-[var(--hairline)] bg-[var(--surface-2)] px-3 text-xs font-semibold text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer disabled:opacity-50" disabled={busy} onclick={onClose}>
          {t("ui.cancel")}
        </button>
        <button type="submit" class="inline-flex h-8 items-center rounded-lg bg-[var(--brand)] px-3 text-xs font-semibold text-[var(--text-on-light)] hover:bg-[var(--brand-hover)] cursor-pointer disabled:opacity-50" disabled={busy}>
          {t("sidebar.moveAgent")}
        </button>
      </Dialog.Footer>
    </form>
  </Dialog.Content>
</Dialog.Root>
