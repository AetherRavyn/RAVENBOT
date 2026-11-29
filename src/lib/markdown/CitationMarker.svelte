<script lang="ts">
  import { t } from "$lib/i18n";
  import { openSource, type OpenSourceHandler, type WebSource } from "$lib/sources";

  interface Props {
    source: WebSource;
    /** Zero-based index in the final normalized source list. */
    sourceIndex: number;
    onOpenSource?: OpenSourceHandler;
  }

  let { source, sourceIndex, onOpenSource }: Props = $props();
  const number = $derived(sourceIndex + 1);
</script>

<button
  type="button"
  class="md-citation ml-0.5 inline-flex h-4 min-w-4 items-center justify-center rounded border border-[var(--hairline)] bg-[var(--surface-2)] px-1 align-baseline font-mono text-[11px] leading-none text-[var(--brand-text)] transition-colors hover:border-[var(--brand)]/40 hover:bg-[var(--brand-soft)] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--brand)]"
  aria-label={t("markdown.citationOpen", { number })}
  title={t("markdown.citationTitle", { number, title: source.title })}
  onclick={() => void openSource(source.url, onOpenSource)}
>
  [{number}]
</button>
