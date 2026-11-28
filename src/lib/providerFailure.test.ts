import { describe, expect, it } from "vitest";
import { providerFailureKind, providerSettingsSection } from "./providerFailure";

describe("provider failure recovery", () => {
  it("recognizes authentication failures before generic provider errors", () => {
    expect(providerFailureKind("OpenAI returned 401 Unauthorized")).toBe("auth");
    expect(providerFailureKind("Invalid API key for anthropic")).toBe("auth");
    expect(providerFailureKind("403 for this endpoint")).toBe("auth");
  });

  it("separates credits, rate limits, network and protocol failures", () => {
    expect(providerFailureKind("Insufficient credits to make this request")).toBe("credits");
    expect(providerFailureKind("Free usage limit reached")).toBe("credits");
    expect(providerFailureKind("429 rate limited")).toBe("rate");
    expect(providerFailureKind("Connection refused while sending request")).toBe("network");
    expect(providerFailureKind("ModelProtocolUnsupported")).toBe("protocol");
    expect(providerFailureKind("something else")).toBe("other");
  });

  it("routes local providers to Local AI", () => {
    expect(providerSettingsSection("ollama")).toBe("local");
    expect(providerSettingsSection("local")).toBe("local");
    expect(providerSettingsSection("openai")).toBe("providers");
  });
});
