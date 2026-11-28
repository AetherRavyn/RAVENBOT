/** Classify a model-provider failure for the recovery card. */
export type ProviderFailureKind =
  | "auth"
  | "credits"
  | "rate"
  | "network"
  | "protocol"
  | "other";

export function providerFailureKind(error: string): ProviderFailureKind {
  const text = error.toLowerCase();
  if (
    text.includes("api key") ||
    text.includes("unauthorized") ||
    text.includes("authentication") ||
    text.includes("invalid key") ||
    text.includes("401") ||
    text.includes("403")
  ) {
    return "auth";
  }
  if (
    text.includes("insufficient credit") ||
    text.includes("insufficient fund") ||
    text.includes("free usage limit") ||
    text.includes("subscribe to opencode")
  ) {
    return "credits";
  }
  if (text.includes("rate limit") || text.includes("429") || text.includes("quota")) {
    return "rate";
  }
  if (
    text.includes("timed out") ||
    text.includes("connection") ||
    text.includes("sending request") ||
    text.includes("network")
  ) {
    return "network";
  }
  if (
    text.includes("modelprotocolunsupported") ||
    text.includes("does not support this protocol") ||
    text.includes("missing session")
  ) {
    return "protocol";
  }
  return "other";
}

export function providerSettingsSection(provider: string): "providers" | "local" {
  return provider === "ollama" || provider === "local" ? "local" : "providers";
}
