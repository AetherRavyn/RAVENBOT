import { describe, expect, it } from "vitest";
import { hasUsableModelProvider, needsDefaultAgentSetup } from "./setup";

describe("needsDefaultAgentSetup", () => {
  it("requires a provider and The Raven", () => {
    expect(needsDefaultAgentSetup([], null)).toBe(true);
    expect(needsDefaultAgentSetup(["openai"], null)).toBe(true);
    expect(needsDefaultAgentSetup([], { id: "raven" })).toBe(true);
    expect(needsDefaultAgentSetup(null, { id: "raven" })).toBe(true);
  });

  it("is complete only when both exist", () => {
    expect(needsDefaultAgentSetup(["openai"], { id: "raven" })).toBe(false);
  });
});

describe("hasUsableModelProvider", () => {
  it("accepts either path before an agent exists", () => {
    expect(hasUsableModelProvider(null, ["openai"], 0)).toBe(true);
    expect(hasUsableModelProvider(null, [], 1)).toBe(true);
    expect(hasUsableModelProvider(null, [], 0)).toBe(false);
  });

  it("does not let an unrelated provider rescue a configured agent", () => {
    const cloud = { config: { model_provider: "openai" } };
    expect(hasUsableModelProvider(cloud, [], 1)).toBe(false);
    expect(hasUsableModelProvider(cloud, ["openai"], 0)).toBe(true);

    const local = { config: { model_provider: "ollama" } };
    expect(hasUsableModelProvider(local, ["openai"], 0)).toBe(false);
    expect(hasUsableModelProvider(local, [], 1)).toBe(true);
  });
});
