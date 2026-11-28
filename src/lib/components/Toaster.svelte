<script lang="ts">
  import { onMount } from "svelte";
  import { dismissToast, subscribeToasts, type Toast } from "$lib/toast";
  import { t } from "$lib/i18n";
  import { CheckCircle2, AlertTriangle, Info, X } from "@lucide/svelte";

  let toasts = $state<Toast[]>([]);
  let busy = $state<Set<number>>(new Set());

  onMount(() => subscribeToasts((next) => (toasts = next)));

  async function runAction(toast: Toast) {
    if (!toast.action || busy.has(toast.id)) return;
    busy = new Set(busy).add(toast.id);
    try {
      if (await toast.action.run()) dismissToast(toast.id);
    } catch {
      // The action owns its error reporting. Keep the toast available rather
      // than turning a failed Undo into an unhandled rejection.
    } finally {
      const next = new Set(busy);
      next.delete(toast.id);
      busy = next;
    }
  }

  function styles(kind: Toast["kind"]) {
    switch (kind) {
      case "success":
        return { border: "border-success/40", bg: "bg-success/10", text: "text-success", icon: CheckCircle2 };
      case "error":
        return { border: "border-danger/40", bg: "bg-danger/10", text: "text-danger", icon: AlertTriangle };
      default:
        return { border: "border-[var(--hairline-strong)]", bg: "bg-[var(--surface-1)]", text: "text-[var(--text-secondary)]", icon: Info };
    }
  }
</script>

<div class="fixed bottom-4 right-4 z-[100] flex flex-col gap-2 w-[22rem] max-w-[calc(100vw-2rem)] pointer-events-none">
  {#each toasts as toast (toast.id)}
    {@const s = styles(toast.kind)}
    <div
      class="pointer-events-auto flex items-start gap-2.5 rounded-xl border {s.border} {s.bg}  px-3.5 py-2.5 shadow-2xl animate-scale-in"
      role="status"
    >
      <s.icon class="size-4 shrink-0 mt-0.5 {s.text}" />
      <div class="min-w-0 flex-1">
        <p class="text-xs leading-relaxed {s.text}">{toast.message}</p>
        {#if toast.action}
          <button
            type="button"
            class="mt-1 inline-flex h-6 items-center rounded-md px-1.5 text-[11px] font-bold underline underline-offset-2 {s.text} hover:bg-[var(--surface-3)] cursor-pointer disabled:opacity-50"
            disabled={busy.has(toast.id)}
            aria-busy={busy.has(toast.id)}
            onclick={() => void runAction(toast)}
          >
            {toast.action.label}
          </button>
        {/if}
      </div>
      <button
        type="button"
        class="size-5 rounded-md flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-3)] cursor-pointer shrink-0"
        onclick={() => dismissToast(toast.id)}
        aria-label={t("ui.dismiss")}
      >
        <X class="size-3" />
      </button>
    </div>
  {/each}
</div>
