/** Whether this provider/model can honor an explicit hosted-search off policy. */
export function supportsExplicitHostedSearch(provider?: string | null, model?: string | null): boolean {
  if (provider?.trim().toLowerCase() !== "openrouter") return false;
  const slug = (model ?? "").trim().toLowerCase();
  if (!slug) return false;
  if (slug.split(":").some((variant) => variant === "online")) return false;
  const [vendor, modelName] = slug.split("/");
  const name = modelName?.split(":")[0];
  return !(
    vendor === "perplexity"
    || (vendor === "openrouter" && name === "auto")
    || name?.includes("-search")
  );
}
