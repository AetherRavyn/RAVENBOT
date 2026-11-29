<script lang="ts">
  /**
   * Inline markdown: strong, emphasis, strikethrough, code spans, links,
   * images, and the text between them.
   *
   * The old renderer emitted these through `marked`'s HTML output. Here each
   * one is an element built from a token, which is what makes a `javascript:`
   * link refusable and lets text inside the streaming trail be wrapped
   * individually.
   */
  import type { Token, Tokens } from "marked";
  // Svelte 5 resolves a component by filename, so this is the recursive
  // reference rather than an import cycle.
  import MarkdownInline from "./MarkdownInline.svelte";
  import CitationMarker from "./CitationMarker.svelte";
  import { lexInline } from "$lib/markdown/lex";
  import { tailInside, splitTrail, type RevealChunk } from "$lib/chat/reveal";
  import { safeHref, safeImageSrc, isExternal } from "$lib/markdown/safeUrl";
  import { openExternal } from "$lib/external";
  import MathBlock from "./MathBlock.svelte";
  import type { CitationAnchor } from "$lib/types";
  import type { OpenSourceHandler, WebSource } from "$lib/sources";

  interface Props {
    /** Inline tokens, or a raw string to lex. */
    tokens?: Token[];
    inlineSource?: string;
    /** Absolute UTF-16 start of this inline group in the Markdown body. */
    sourceOffset?: number;
    sources?: readonly WebSource[];
    citation_anchors?: readonly CitationAnchor[];
    onOpenSource?: OpenSourceHandler;
    /** Body characters that come after this run of text. */
    after?: number;
    /** Steps still fading, for the text-fade treatment. */
    trail?: RevealChunk[];
    streaming?: boolean;
    onOpenArtifact?: (code: string, lang: string) => void;
  }

  let {
    tokens,
    inlineSource,
    sourceOffset,
    sources = [],
    citation_anchors = [],
    after = 0,
    trail = [],
    streaming = false,
    onOpenArtifact,
    onOpenSource,
  }: Props = $props();

  const resolved = $derived(tokens ?? (inlineSource ? lexInline(inlineSource) : []));

  /** Absolute source start of each sibling, derived only from token.raw. */
  const sourceOffsets = $derived.by(() => {
    let cursor = sourceOffset;
    return resolved.map((token) => {
      const start = cursor;
      if (cursor !== undefined) cursor += token.raw?.length ?? 0;
      return start;
    });
  });

  function openImage(src: string, alt: string) {
    window.dispatchEvent(new CustomEvent("ravenbot:image", { detail: { src, alt } }));
  }

  function childrenRaw(children: readonly Token[]): string {
    return children.map((child) => child.raw ?? "").join("");
  }

  function nestedSourceOffset(
    raw: string,
    children: readonly Token[],
    parentOffset: number | undefined,
  ): number | undefined {
    if (parentOffset === undefined) return undefined;
    const inner = childrenRaw(children);
    if (!inner) return parentOffset;
    const index = raw.indexOf(inner);
    return index < 0 ? undefined : parentOffset + index;
  }

  function endingAt(anchors: readonly CitationAnchor[], end: number | undefined): CitationAnchor[] {
    return end === undefined ? [] : anchors.filter((anchor) => anchor.end === end);
  }

  /**
   * Endpoints in a formatting suffix belong after the closing element, not in
   * its text. Endpoints inside the child text stay with the recursive renderer.
   */
  function splitContainerCitations(
    raw: string,
    children: readonly Token[],
    parentOffset: number | undefined,
    anchors: readonly CitationAnchor[],
  ): { childOffset?: number; inner: readonly CitationAnchor[]; deferred: CitationAnchor[] } {
    const childOffset = nestedSourceOffset(raw, children, parentOffset);
    if (childOffset === undefined) return { inner: anchors, deferred: [] };
    const childEnd = childOffset + childrenRaw(children).length;
    const parentEnd = parentOffset! + raw.length;
    const deferred = anchors.filter(
      (anchor) => anchor.end > childOffset && anchor.end >= childEnd && anchor.end <= parentEnd,
    );
    return {
      childOffset,
      inner: anchors.filter((anchor) => !deferred.includes(anchor)),
      deferred,
    };
  }

  /** Link labels render as one anchor, so their endpoints must follow it. */
  function linkCitations(
    link: Tokens.Link,
    parentOffset: number | undefined,
    anchors: readonly CitationAnchor[],
  ): CitationAnchor[] {
    const childOffset = nestedSourceOffset(link.raw, link.tokens ?? [], parentOffset);
    if (childOffset === undefined) return [];
    const parentEnd = parentOffset! + link.raw.length;
    return anchors.filter((anchor) => anchor.end > childOffset && anchor.end <= parentEnd);
  }

  interface TextSegment {
    text: string;
    after: number;
    anchors: CitationAnchor[];
  }

  /** Split only plain source-identical text; markup is never rewritten. */
  function splitCitationText(
    text: string,
    start: number,
    after: number,
    anchors: readonly CitationAnchor[],
  ): TextSegment[] {
    const end = start + text.length;
    const endings = new Map<number, CitationAnchor[]>();
    for (const anchor of anchors) {
      if (anchor.end <= start || anchor.end > end) continue;
      const at = endings.get(anchor.end) ?? [];
      at.push(anchor);
      endings.set(anchor.end, at);
    }

    const segments: TextSegment[] = [];
    let cursor = 0;
    for (const offset of [...endings.keys()].sort((a, b) => a - b)) {
      const relative = offset - start;
      if (relative <= cursor) continue;
      segments.push({
        text: text.slice(cursor, relative),
        after: after + text.length - relative,
        anchors: endings.get(offset) ?? [],
      });
      cursor = relative;
    }
    if (cursor < text.length || segments.length === 0) {
      segments.push({ text: text.slice(cursor), after, anchors: [] });
    }
    return segments;
  }

  //
  // A note on comments in this file, since the fix is not obvious. An HTML
  // comment in a Svelte template is a *node*. Inside a rendered branch that
  // makes the whitespace around it significant, so Svelte emits it as a real
  // space text node and the message gains a space between every inline element —
  // `**bold**` rendering as "bold ", and copied text carrying the extra space.
  // Svelte has no comment form that leaves nothing behind (`{/* */}` is a parse
  // error), so the explanations for the branches live here, in the script,
  // rather than in the markup.
  //
  // A link whose URL `safeHref` refuses is shown as text rather than dropped,
  // so the reader can still see and copy what the model wrote.
  //
  // Each trail chunk is a fresh element, so the CSS fade-in runs once per chunk
  // with no timer and no reactive clock. A step still fading when the next one
  // appears is a different element with its own animation, so it never jumps to
  // full opacity.
  //
  /** Wrap the tail of a text run in per-step fading spans. */
  function withTrail(text: string, offset: number) {
    const { prefix, chunks } = splitTrail(text, trail, offset);
    return { prefix, chunks };
  }
</script>

{#snippet markers(endpoints: readonly CitationAnchor[])}{#each endpoints as anchor (`${anchor.source_index}:${anchor.start}:${anchor.end}`)}{@const source = sources[anchor.source_index]}{#if source}<CitationMarker {source} sourceIndex={anchor.source_index} {onOpenSource} />{/if}{/each}{/snippet}

{#each resolved as token, i (i)}
  {@const tokenStart = sourceOffsets[i]}
  {@const tokenEnd = tokenStart === undefined ? undefined : tokenStart + (token.raw?.length ?? 0)}
  {@const offset = tailInside(token.raw, [], after) ?? after}
  {#if token.type === "text"}
    {@const t = token as Tokens.Text}
    {#if t.tokens}
      {@const children = t.tokens}
      {@const childOffset = nestedSourceOffset(t.raw, children, tokenStart)}
      <MarkdownInline tokens={children} sourceOffset={childOffset} after={offset} {trail} {streaming} {sources} {citation_anchors} {onOpenSource} {onOpenArtifact} />
    {:else if tokenStart !== undefined && t.raw.length === t.text.length}
      {@const segments = splitCitationText(t.text, tokenStart, offset, citation_anchors)}
      {#each segments as segment, si (si)}{@const parts = withTrail(segment.text, segment.after)}{#if parts.prefix}<span>{parts.prefix}</span>{/if}{#each parts.chunks as chunk, ci (ci)}<span class="md-fade">{chunk.text}</span>{/each}{@render markers(segment.anchors)}{/each}
    {:else}
      {@const parts = withTrail(t.text, offset)}{#if parts.prefix}<span>{parts.prefix}</span>{/if}{#each parts.chunks as chunk, ci (ci)}<span class="md-fade">{chunk.text}</span>{/each}{@render markers(endingAt(citation_anchors, tokenEnd))}
    {/if}
  {:else if token.type === "strong"}
    {@const strong = token as Tokens.Strong}
    {@const split = splitContainerCitations(strong.raw, strong.tokens, tokenStart, citation_anchors)}
    <strong><MarkdownInline tokens={strong.tokens} sourceOffset={split.childOffset} after={offset} {trail} {streaming} {sources} citation_anchors={split.inner} {onOpenSource} {onOpenArtifact} /></strong>{@render markers(split.deferred)}
  {:else if token.type === "em"}
    {@const em = token as Tokens.Em}
    {@const split = splitContainerCitations(em.raw, em.tokens, tokenStart, citation_anchors)}
    <em><MarkdownInline tokens={em.tokens} sourceOffset={split.childOffset} after={offset} {trail} {streaming} {sources} citation_anchors={split.inner} {onOpenSource} {onOpenArtifact} /></em>{@render markers(split.deferred)}
  {:else if token.type === "del"}
    {@const del = token as Tokens.Del}
    {@const split = splitContainerCitations(del.raw, del.tokens, tokenStart, citation_anchors)}
    <del><MarkdownInline tokens={del.tokens} sourceOffset={split.childOffset} after={offset} {trail} {streaming} {sources} citation_anchors={split.inner} {onOpenSource} {onOpenArtifact} /></del>{@render markers(split.deferred)}
  {:else if token.type === "codespan"}
    <code>{(token as Tokens.Codespan).text}</code>{@render markers(endingAt(citation_anchors, tokenEnd))}
  {:else if token.type === "link"}
    {@const link = token as Tokens.Link}
    {@const href = safeHref(link.href)}
    {@const deferred = linkCitations(link, tokenStart, citation_anchors)}
    {#if href}
      <a
        {href}
        title={link.title || undefined}
        rel={isExternal(href) ? "noopener noreferrer nofollow" : undefined}
        target={isExternal(href) ? "_blank" : undefined}
        onclick={(e) => {
          if (!isExternal(href)) return;
          e.preventDefault();
          openExternal(href);
        }}>{link.text}</a>
    {:else}
      <span class="md-link-refused" title="This link was not made clickable">{link.text}</span>
    {/if}{@render markers(deferred)}
  {:else if token.type === "image"}
    {@const img = token as Tokens.Image}
    {@const src = safeImageSrc(img.href)}
    {#if src}
      <!-- svelte-ignore a11y_no_noninteractive_element_to_interactive_role -->
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <img
        class="md-image md-image--zoom"
        {src}
        alt={img.text || ""}
        title={img.title || undefined}
        loading="lazy"
        role="button"
        tabindex="0"
        aria-label={img.text ? `Open image: ${img.text}` : "Open image"}
        onclick={(event) => {
          if ((event.currentTarget as HTMLElement).closest("a")) return;
          openImage(src, img.text || "");
        }}
        onkeydown={(event) => {
          if (event.key !== "Enter" && event.key !== " ") return;
          if ((event.currentTarget as HTMLElement).closest("a")) return;
          event.preventDefault();
          openImage(src, img.text || "");
        }}
      />
    {:else}
      <span class="md-link-refused">{img.text || img.href}</span>
    {/if}{@render markers(endingAt(citation_anchors, tokenEnd))}
  {:else if token.type === "br"}
    <br />{@render markers(endingAt(citation_anchors, tokenEnd))}
  {:else if token.type === "escape"}
    {(token as Tokens.Escape).text}{@render markers(endingAt(citation_anchors, tokenEnd))}
  {:else if token.type === "html"}
    <span class="md-raw-html">{(token as Tokens.HTML).raw}</span>{@render markers(endingAt(citation_anchors, tokenEnd))}
  {:else if token.type === "mathInline"}
    <MathBlock latex={(token as any).text} displayMode={false} />{@render markers(endingAt(citation_anchors, tokenEnd))}
  {:else}
    {token.raw}{@render markers(endingAt(citation_anchors, tokenEnd))}
  {/if}
{/each}
