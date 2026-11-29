import { describe, expect, it } from "vitest";
import { supportsExplicitHostedSearch } from "./hostedSearch";

describe("explicit hosted-search model support", () => {
  it("supports ordinary OpenRouter models with pinned Exa search", () => {
    expect(supportsExplicitHostedSearch("openrouter", "openai/gpt-4.1")).toBe(true);
    expect(supportsExplicitHostedSearch("OpenRouter", "anthropic/claude-sonnet-4")).toBe(true);
  });

  it("rejects other providers and missing model ids", () => {
    expect(supportsExplicitHostedSearch("openai", "gpt-4.1")).toBe(false);
    expect(supportsExplicitHostedSearch("openrouter", "")).toBe(false);
  });

  it("rejects routes that cannot promise search is off", () => {
    for (const model of [
      "perplexity/sonar-pro",
      "openai/gpt-5-search-api",
      "openai/gpt-4o-mini-search-preview",
      "openai/gpt-4.1:online",
      "openai/gpt-oss-20b:free:online",
      "openrouter/auto",
      "openrouter/auto:free",
    ]) {
      expect(supportsExplicitHostedSearch("openrouter", model), model).toBe(false);
    }
  });
});
