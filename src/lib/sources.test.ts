import { describe, expect, it } from "vitest";
import { normalizeSources, sourceKey, validatedSourceUrl } from "./sources";

describe("source normalization", () => {
  it("keeps bounded web sources in first-seen order and dedupes fragments", () => {
    const sources = normalizeSources([
      { url: " https://example.com/a#one ", title: " Example ", snippet: " proof " },
      { url: "https://example.com/a#two", title: "Duplicate" },
      { url: "https://docs.example.org/b" },
    ]);
    expect(sources).toEqual([
      { url: "https://example.com/a#one", title: "Example", snippet: "proof" },
      { url: "https://docs.example.org/b", title: "https://docs.example.org/b" },
    ]);
    expect(sourceKey("https://example.com/a#one")).toBe("https://example.com/a");
  });

  it("rejects unsafe, malformed and non-object citations", () => {
    expect(normalizeSources([
      { url: "javascript:alert(1)" },
      { url: "file:///tmp/secret" },
      { url: "https://example.com/a b" },
      { url: "http:///path" },
      { url: "https://user:pass@example.com/" },
      { url: "http://169.254.169.254/latest/meta-data" },
      { url: "http://metadata.google.internal/computeMetadata/v1" },
      { url: "http://metadata.google.internal./computeMetadata/v1" },
      { url: "http://[fd00:ec2::254]/" },
      { url: "http://[::ffff:169.254.169.254]/" },
      { url: "http://[::169.254.169.254]/" },
      { url: "http://[::255.255.255.255]/" },
      { url: "http://[fe90::1]/" },
      { url: "not a url" },
      { title: "missing url" },
      null,
      "https://example.com",
    ])).toEqual([]);
    expect(normalizeSources(null)).toEqual([]);
    expect(normalizeSources([{ url: "http://[fd00::1]/" }])).toHaveLength(1);
  });

  it("canonicalizes scheme, host and default port before deduplication", () => {
    expect(normalizeSources([
      { url: "HTTPS://EXAMPLE.COM:443/a/../b#one" },
      { url: "https://example.com/b#two" },
    ])).toEqual([{ url: "https://example.com/b#one", title: "https://example.com/b#one" }]);
  });

  it("preserves provider provenance and enriches duplicate metadata", () => {
    const sources = normalizeSources([
      { url: "https://example.com/doc#one" },
      { url: "https://example.com/doc#two", title: "Docs", snippet: "Proof", provider: "openai" },
    ]);
    expect(sources).toEqual([{
      url: "https://example.com/doc#one",
      title: "Docs",
      snippet: "Proof",
      provider: "openai",
    }]);
  });

  it("revalidates URLs at the opener boundary", () => {
    expect(validatedSourceUrl("HTTPS://EXAMPLE.COM:443/a")).toBe("https://example.com/a");
    expect(validatedSourceUrl("javascript:alert(1)")).toBeNull();
    expect(validatedSourceUrl(null)).toBeNull();
  });

  it("caps title, snippet and source count", () => {
    const sources = normalizeSources([
      { url: "https://example.com", title: "t".repeat(400), snippet: "s".repeat(1_200) },
      ...Array.from({ length: 20 }, (_, index) => ({ url: `https://example.com/${index}` })),
    ]);
    expect(sources).toHaveLength(10);
    expect(Array.from(sources[0].title).length).toBe(301);
    expect(Array.from(sources[0].snippet!).length).toBe(1_001);
  });
});
