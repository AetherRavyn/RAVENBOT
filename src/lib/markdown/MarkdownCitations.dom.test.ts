// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render } from "@testing-library/svelte";
import MarkdownRenderer from "$lib/components/MarkdownRenderer.svelte";
import { setLocale } from "$lib/i18n";
import type { CitationAnchor } from "$lib/types";

const source = { url: "https://example.com/docs", title: "Docs" };

function range(content: string, text: string, sourceIndex = 0): CitationAnchor {
  const start = content.indexOf(text);
  return { source_index: sourceIndex, start, end: start + text.length };
}

beforeEach(() => {
  cleanup();
  setLocale("en");
});

afterEach(cleanup);

describe("inline citation endpoints", () => {
  it("renders after a paragraph span and opens only the validated source", async () => {
    const content = "A supported claim.";
    const onOpenSource = vi.fn();
    const { container, getByRole } = render(MarkdownRenderer, {
      props: {
        content,
        sources: [{ url: "HTTPS://EXAMPLE.COM:443/docs#one", title: "Docs" }],
        citation_anchors: [range(content, "supported")],
        onOpenSource,
      },
    });

    const marker = getByRole("button", { name: "Open source 1" });
    expect(marker.textContent).toBe("[1]");
    expect(marker.getAttribute("title")).toBe("Open source 1: Docs");
    expect(container.querySelector("p")?.textContent).toBe("A supported[1] claim.");
    expect(marker.nextElementSibling?.textContent).toBe(" claim.");

    await fireEvent.click(marker);
    expect(onOpenSource).toHaveBeenCalledWith("https://example.com/docs#one");
  });

  it("places an emphasis endpoint after the closing strong element", () => {
    const content = "A **bold claim** today.";
    const { container, getByRole } = render(MarkdownRenderer, {
      props: {
        content,
        sources: [source],
        citation_anchors: [range(content, "bold claim")],
      },
    });

    const marker = getByRole("button", { name: "Open source 1" });
    expect(container.querySelector("strong")?.nextElementSibling).toBe(marker);
    expect(container.querySelector("strong")?.contains(marker)).toBe(false);
  });

  it("places an endpoint inside emphasis when the cited span ends mid-format", () => {
    const content = "A **bold claim** today.";
    const { container, getByRole } = render(MarkdownRenderer, {
      props: {
        content,
        sources: [source],
        citation_anchors: [range(content, "bold")],
      },
    });

    const marker = getByRole("button", { name: "Open source 1" });
    expect(container.querySelector("strong")?.contains(marker)).toBe(true);
    expect(container.querySelector("strong")?.textContent).toBe("bold[1] claim");
  });

  it("keeps list citation endpoints inside the cited item", () => {
    const content = "- first\n- second **claim**";
    const { container, getByRole } = render(MarkdownRenderer, {
      props: {
        content,
        sources: [source],
        citation_anchors: [range(content, "claim")],
      },
    });

    const items = container.querySelectorAll("li");
    const marker = getByRole("button", { name: "Open source 1" });
    expect(items[0].querySelector(".md-citation")).toBeNull();
    expect(items[1].contains(marker)).toBe(true);
    expect(items[1].querySelector("strong")?.nextElementSibling).toBe(marker);
  });

  it("never nests a citation endpoint inside a link", async () => {
    const content = "Read [the docs](https://example.com) today.";
    const onOpenSource = vi.fn();
    const { container, getByRole } = render(MarkdownRenderer, {
      props: {
        content,
        sources: [source],
        citation_anchors: [range(content, "the docs")],
        onOpenSource,
      },
    });

    const marker = getByRole("button", { name: "Open source 1" });
    const link = container.querySelector("a");
    expect(link?.nextElementSibling).toBe(marker);
    expect(link?.contains(marker)).toBe(false);

    await fireEvent.click(marker);
    expect(onOpenSource).toHaveBeenCalledWith(source.url);
  });

  it("drops invalid and stale anchors while rendering both overlap endpoints", () => {
    const content = "abcdef";
    const { container } = render(MarkdownRenderer, {
      props: {
        content,
        sources: [source],
        citation_anchors: [
          { source_index: 0, start: 0, end: 3 },
          { source_index: 0, start: 1, end: 5 },
          { source_index: 0, start: 0, end: 3 },
          { source_index: 0, start: 4, end: 4 },
          { source_index: 0, start: 0, end: 99 },
          { source_index: 99, start: 0, end: 2 },
        ],
      },
    });

    const markers = container.querySelectorAll(".md-citation");
    expect(markers).toHaveLength(2);
    expect(container.querySelector("p")?.textContent).toBe("abc[1]de[1]f");
  });

  it("remaps a deduplicated source index before rendering and opening", async () => {
    const content = "Proof.";
    const onOpenSource = vi.fn();
    const { getByRole } = render(MarkdownRenderer, {
      props: {
        content,
        sources: [
          { url: "javascript:alert(1)", title: "Unsafe" },
          { url: "https://example.com/doc#one", title: "Docs" },
          { url: "https://example.com/doc#two", title: "Duplicate" },
        ],
        citation_anchors: [range(content, "Proof", 2)],
        onOpenSource,
      },
    });

    const marker = getByRole("button", { name: "Open source 1" });
    await fireEvent.click(marker);
    expect(onOpenSource).toHaveBeenCalledWith("https://example.com/doc#one");
  });

  it("keeps raw HTML inert and omits endpoints inside it", () => {
    const tag = '<img src=x onerror="window.__pwned = 1">';
    const content = `Before ${tag} after`;
    const tagStart = content.indexOf(tag);
    const { container, getByRole } = render(MarkdownRenderer, {
      props: {
        content,
        sources: [source],
        citation_anchors: [
          { source_index: 0, start: tagStart + 1, end: tagStart + 5 },
          { source_index: 0, start: content.indexOf("Before"), end: tagStart + tag.length },
        ],
      },
    });

    const raw = container.querySelector(".md-raw-html");
    const marker = getByRole("button", { name: "Open source 1" });
    expect(container.querySelector("img")).toBeNull();
    expect((window as any).__pwned).toBeUndefined();
    expect(raw?.textContent).toContain("<img");
    expect(raw?.contains(marker)).toBe(false);
    expect(raw?.nextElementSibling).toBe(marker);
  });

  it("does not put endpoints inside code spans or math", () => {
    const content = "Use `code` and $x+1$ now.";
    const { container } = render(MarkdownRenderer, {
      props: {
        content,
        sources: [source],
        citation_anchors: [
          range(content, "code"),
          range(content, "x+1"),
        ],
      },
    });

    expect(container.querySelector("code")).not.toBeNull();
    expect(container.querySelector(".md-citation")).toBeNull();
  });

  it("shifts later anchors and drops ranges crossing a removed think block", () => {
    const think = "<think>secret</think>";
    const content = `${think}Visible claim.`;
    const { getByRole } = render(MarkdownRenderer, {
      props: {
        content,
        sources: [source],
        citation_anchors: [
          { source_index: 0, start: 0, end: 5 },
          { source_index: 0, start: think.length, end: think.length + "Visible".length },
        ],
      },
    });

    const marker = getByRole("button", { name: "Open source 1" });
    expect(marker.previousElementSibling?.textContent).toBe("Visible");
  });
});
