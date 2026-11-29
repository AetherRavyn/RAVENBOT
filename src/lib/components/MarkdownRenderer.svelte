<script lang="ts">
  /**
   * The message body renderer.
   *
   * The body renders from tokens instead of injected HTML, so raw HTML in a
   * model's answer is shown as text rather than executed. This layer also owns
   * the one thing that is not markdown: pulling a `<think>` block out into a
   * reasoning panel. Native extended thinking and the external engine paths both
   * emit `<think>…</think>`, and a model can leave one open mid-stream. An unclosed
   * block is treated as reasoning rather than answer text, because a
   * half-reasoned chain dumped in the reader's paragraph is worse than a
   * missing panel.
   */
  import MarkdownMessage from "$lib/markdown/MarkdownMessage.svelte";
  import { t } from "$lib/i18n";
  import { normalizeSourcesWithMap, type OpenSourceHandler } from "$lib/sources";
  import { resolveCitationAnchors } from "$lib/citations";
  import type { CitationAnchor } from "$lib/types";

  interface Props {
    content: string;
    class?: string;
    /** Raw or persisted sources; normalized together with their original indexes. */
    sources?: readonly unknown[];
    /** Half-open UTF-16 ranges into `content`. */
    citation_anchors?: readonly CitationAnchor[];
    onOpenSource?: OpenSourceHandler;
    /**
     * The trailing word of an in-flight reply, shown with a fade.
     *
     * Kept for the call sites that already compute it: the body is the shown
     * prefix and this is the part still fading.
     */
    streamTail?: string;
    /** Whether the body is still being written. */
    streaming?: boolean;
    onOpenArtifact?: (code: string, lang: string) => void;
  }

  let {
    content = "",
    class: customClass = "",
    sources = [],
    citation_anchors = [],
    streamTail = "",
    streaming = false,
    onOpenArtifact,
    onOpenSource,
  }: Props = $props();

  function splitThinking(text: string): {
    thinking: string | null;
    body: string;
    removed?: { start: number; length: number };
  } {
    const closed = text.match(/<think>([\s\S]*?)<\/think>/i);
    if (closed && closed.index !== undefined) {
      return {
        thinking: closed[1].trim() || null,
        body: text.replace(closed[0], ""),
        removed: { start: closed.index, length: closed[0].length },
      };
    }
    const open = text.match(/<think>([\s\S]*)$/i);
    if (open && open.index !== undefined) {
      return {
        thinking: open[1].trim() || null,
        body: text.slice(0, open.index),
        removed: { start: open.index, length: text.length - open.index },
      };
    }
    return { thinking: null, body: text };
  }

  /** Keep anchors before a removed think block and safely shift later ones. */
  function anchorsForBody(
    anchors: readonly unknown[],
    removed?: { start: number; length: number },
  ): unknown[] {
    if (!removed) return [...anchors];
    const removedEnd = removed.start + removed.length;
    const shifted: unknown[] = [];
    for (const raw of anchors) {
      if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
        shifted.push(raw);
        continue;
      }
      const anchor = raw as Record<string, unknown>;
      const start = anchor.start;
      const end = anchor.end;
      if (typeof start !== "number" || typeof end !== "number" || !Number.isSafeInteger(start) || !Number.isSafeInteger(end)) {
        shifted.push(raw);
      } else if (end <= removed.start) {
        shifted.push(raw);
      } else if (start >= removedEnd) {
        shifted.push({
          ...anchor,
          start: start - removed.length,
          end: end - removed.length,
        });
      }
      // A range crossing the removed block has no faithful visible endpoint.
    }
    return shifted;
  }

  const parts = $derived(splitThinking(content));
  const body = $derived(parts.body);
  const citationState = $derived.by(() => {
    const normalized = normalizeSourcesWithMap(sources);
    const anchors = resolveCitationAnchors(
      anchorsForBody(citation_anchors, parts.removed),
      body,
      normalized.sourceIndexMap,
    );
    return { sources: normalized.sources, anchors };
  });

  /** Characters at the end of the body still fading: the tail word. */
  const trailChars = $derived(streaming && streamTail ? streamTail.length + 1 : 0);
</script>

{#if parts.thinking}
  <details class="think-details" open>
    <summary class="think-summary">
      <span>{t("markdown.reasoning")}</span>
    </summary>
    <pre class="think-body">{parts.thinking}</pre>
  </details>
{/if}

<MarkdownMessage
  content={body}
  sources={citationState.sources}
  citation_anchors={citationState.anchors}
  {onOpenSource}
  {streaming}
  {trailChars}
  class={customClass}
  {onOpenArtifact}
/>

{#if streamTail}
  <span class="stream-tail">{streamTail}</span>
{/if}
