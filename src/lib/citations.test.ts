import { describe, expect, it } from "vitest";
import { MAX_CITATION_ANCHORS, resolveCitationAnchors } from "./citations";
import { normalizeSourcesWithMap } from "./sources";

const identitySources = new Map([
  [0, 0],
  [1, 1],
]);

describe("resolveCitationAnchors", () => {
  it("validates integer bounds and source indexes without throwing", () => {
    const text = "abcdef";
    const anchors = resolveCitationAnchors([
      null,
      "anchor",
      { source_index: 0, start: -1, end: 2 },
      { source_index: 0, start: 0, end: 7 },
      { source_index: 0, start: 2, end: 2 },
      { source_index: 0, start: 4, end: 3 },
      { source_index: 0, start: 0.5, end: 2 },
      { source_index: 0, start: Number.NaN, end: 2 },
      { source_index: -1, start: 0, end: 2 },
      { source_index: 2, start: 0, end: 2 },
      { source_index: 0, start: 1, end: 3 },
    ], text, identitySources);

    expect(anchors).toEqual([{ source_index: 0, start: 1, end: 3 }]);
  });

  it("rejects UTF-16 offsets that split a surrogate pair", () => {
    const text = "A😀B";
    const anchors = resolveCitationAnchors([
      { source_index: 0, start: 0, end: 3 },
      { source_index: 0, start: 1, end: 2 },
      { source_index: 0, start: 2, end: 3 },
      { source_index: 0, start: 0, end: 2 },
    ], text, identitySources);

    expect(anchors).toEqual([{ source_index: 0, start: 0, end: 3 }]);
  });

  it("dedupes after source remapping and sorts by source position", () => {
    const normalized = normalizeSourcesWithMap([
      { url: "javascript:alert(1)" },
      { url: "https://example.com/doc#one", title: "Docs" },
      { url: "https://example.com/doc#two" },
      { url: "https://example.org/other" },
    ]);
    const anchors = resolveCitationAnchors([
      { source_index: 3, start: 4, end: 6 },
      { source_index: 2, start: 1, end: 3 },
      { source_index: 1, start: 1, end: 3 },
      { source_index: 0, start: 0, end: 2 },
    ], "abcdef", normalized.sourceIndexMap);

    expect(normalized.sources).toHaveLength(2);
    expect(anchors).toEqual([
      { source_index: 0, start: 1, end: 3 },
      { source_index: 1, start: 4, end: 6 },
    ]);
  });

  it("keeps overlapping ranges so each visible endpoint can be rendered", () => {
    const anchors = resolveCitationAnchors([
      { source_index: 1, start: 1, end: 5 },
      { source_index: 0, start: 0, end: 3 },
      { source_index: 0, start: 0, end: 3 },
    ], "abcdef", identitySources);

    expect(anchors).toEqual([
      { source_index: 0, start: 0, end: 3 },
      { source_index: 1, start: 1, end: 5 },
    ]);
  });

  it("caps resolved anchors at 64", () => {
    const anchors = Array.from({ length: 80 }, (_, index) => ({
      source_index: 0,
      start: index,
      end: index + 1,
    }));
    const resolved = resolveCitationAnchors(anchors, "x".repeat(80), identitySources);

    expect(resolved).toHaveLength(MAX_CITATION_ANCHORS);
    expect(resolved.at(-1)).toEqual({ source_index: 0, start: 63, end: 64 });
  });
});
