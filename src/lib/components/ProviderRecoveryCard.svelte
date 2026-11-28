<script lang="ts">
  /**
   * Recovery card for a persisted model error.
   *
   * Authentication failures name the provider and open its exact Settings row;
   * other failures keep the existing model-settings path. The error text is
   * rendered as text, never HTML.
   */
  import { AlertTriangle, Key } from "@lucide/svelte";
  import { Button } from "$lib/components/ui/button";
  import { t } from "$lib/i18n";
  import { providerFailureKind } from "$lib/providerFailure";

  interface Props {
    error: string;
    providerId: string;
    providerName: string;
    onOpenSettings: (providerId: string) => void;
  }

  let { error, providerId, providerName, onOpenSettings }: Props = $props();
  let kind = $derived(providerFailureKind(error));
</script>

<div class="rounded-2xl p-4 bg-[var(--danger-soft)] border border-[var(--danger-border)] text-[var(--text-secondary)] space-y-3 shadow-xl">
  <div class="flex items-center gap-2 text-[var(--danger-text)] font-bold text-xs font-mono">
    <AlertTriangle class="size-4 shrink-0" />
    <span>{kind === "auth" ? t("thread.authRecoveryTitle") : t("thread.modelNeeded")}</span>
  </div>

  <p class="text-xs text-[var(--text-secondary)] leading-relaxed font-sans">
    {error.replace("⚠️ **Model Error:** ", "")}
  </p>
  {#if kind === "auth"}
    <p class="rounded-lg border border-[var(--danger-border)] bg-[var(--surface-1)] px-2.5 py-2 text-xs leading-5 text-[var(--text-secondary)]">
      {t("thread.authRecoveryBody", { provider: providerName })}
    </p>
  {/if}

  <div class="pt-1 flex items-center gap-2">
    <Button
      size="sm"
      class="h-8 gap-1.5 text-xs bg-[var(--brand)] hover:bg-[var(--brand-hover)] text-[var(--text-on-light)] font-medium cursor-pointer"
      onclick={() => onOpenSettings(providerId)}
    >
      <Key class="size-3.5" />
      {kind === "auth"
        ? t("thread.fixProvider", { provider: providerName })
        : t("thread.settingsKeys")}
    </Button>
  </div>
</div>
