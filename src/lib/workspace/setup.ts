/** Whether first-run setup must be shown after login. */
export function needsDefaultAgentSetup(
  providers: readonly string[] | null | undefined,
  agent: unknown,
): boolean {
  return !Array.isArray(providers) || providers.length === 0 || !agent;
}

/**
 * Whether the selected agent has a provider it can actually use.
 *
 * A local model does not rescue an agent configured for a missing cloud key,
 * and a cloud key does not rescue an agent pointed at a stopped Ollama. With
 * no agent yet, either path is enough to continue setup.
 */
export function hasUsableModelProvider(
  agent: { config?: { model_provider?: string | null } | null } | null | undefined,
  providers: readonly string[] | null | undefined,
  localModelCount: number,
): boolean {
  const configured = Array.isArray(providers) ? providers : [];
  const provider = agent?.config?.model_provider ?? "";
  if (provider === "ollama" || provider === "local") return localModelCount > 0;
  if (provider) return configured.includes(provider);
  return configured.length > 0 || localModelCount > 0;
}
