// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import ProviderRecoveryCard from "./ProviderRecoveryCard.svelte";
import { setLocale } from "$lib/i18n";
import { a11yViolations } from "$lib/test/a11y";

afterEach(cleanup);

describe("ProviderRecoveryCard", () => {
  it("names the rejected provider and opens its exact settings row", async () => {
    setLocale("en");
    const onOpenSettings = vi.fn();
    const { container } = render(ProviderRecoveryCard, {
      props: {
        error: "⚠️ **Model Error:** OpenAI returned 401 Unauthorized",
        providerId: "openai",
        providerName: "OpenAI",
        onOpenSettings,
      },
    });
    expect(container.textContent).toContain("Provider authentication failed");
    expect(container.textContent).toContain("OpenAI rejected the saved key");
    expect(await a11yViolations(container)).toEqual([]);
    await fireEvent.click(screen.getByRole("button", { name: "Fix OpenAI" }));
    expect(onOpenSettings).toHaveBeenCalledWith("openai");
  });

  it("keeps non-auth failures on the general model-settings path", async () => {
    setLocale("en");
    const onOpenSettings = vi.fn();
    const { container } = render(ProviderRecoveryCard, {
      props: {
        error: "⚠️ **Model Error:** 429 rate limited",
        providerId: "openrouter",
        providerName: "OpenRouter",
        onOpenSettings,
      },
    });
    expect(container.textContent).toContain("Model configuration required");
    expect(container.textContent).not.toContain("Provider authentication failed");
    await fireEvent.click(screen.getByRole("button", { name: "Model & API key settings" }));
    expect(onOpenSettings).toHaveBeenCalledWith("openrouter");
  });
});
