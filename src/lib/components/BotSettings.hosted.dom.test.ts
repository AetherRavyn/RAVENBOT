// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (command: string) => {
    switch (command) {
      case "get_model_catalog":
        return [{
          id: "openrouter",
          name: "OpenRouter",
          icon: "openrouter",
          description: "Models",
          keyless: false,
          default_model: "openai/gpt-4o-mini",
          supports_tools: true,
          fallback_models: [],
        }];
      case "get_configured_providers":
        return ["openrouter"];
      case "fetch_provider_models":
      case "list_all_skills":
        return [];
      case "get_default_model":
        return { provider: "openrouter", model: "openai/gpt-4o-mini" };
      case "default_workspace_for":
        return "/tmp/work";
      default:
        return null;
    }
  }),
}));

const { default: BotSettings } = await import("./BotSettings.svelte");
const { setLocale } = await import("$lib/i18n");
const { sessionRole } = await import("$lib/sessionRole.svelte");

afterEach(() => {
  cleanup();
  sessionRole.role = "owner";
});

it("hydrates and toggles the explicit OpenRouter hosted-search default", async () => {
  setLocale("en");
  const onUpdated = vi.fn();
  render(BotSettings, {
    props: {
      bot: {
        id: "bot-1",
        name: "Raven",
        config: {
          model_provider: "openrouter",
          model_id: "openai/gpt-4o-mini",
          hosted_web_search: true,
          temperature: 0.7,
          max_tokens: 4096,
        },
      },
      open: true,
      onClose: vi.fn(),
      onUpdated,
    },
  });
  const checkbox = await screen.findByLabelText(/Allow OpenRouter to search/i) as HTMLInputElement;
  expect(checkbox.disabled).toBe(false);
  expect(checkbox.checked).toBe(true);
  await fireEvent.click(checkbox);
  expect(checkbox.checked).toBe(false);
});

it("disables hosted search for OpenRouter models with always-on search", async () => {
  setLocale("en");
  render(BotSettings, {
    props: {
      bot: {
        id: "bot-2",
        name: "Sonar",
        config: {
          model_provider: "openrouter",
          model_id: "perplexity/sonar-pro",
          hosted_web_search: true,
          temperature: 0.7,
          max_tokens: 4096,
        },
      },
      open: true,
      onClose: vi.fn(),
      onUpdated: vi.fn(),
    },
  });
  const checkbox = await screen.findByLabelText(/Allow OpenRouter to search/i) as HTMLInputElement;
  expect(checkbox.disabled).toBe(true);
  expect(checkbox.checked).toBe(false);
  expect(screen.getByText(/cannot guarantee search is off/i)).toBeTruthy();
});

it("keeps the shared default owner-only in the settings UI", async () => {
  setLocale("en");
  sessionRole.role = "operator";
  render(BotSettings, {
    props: {
      bot: {
        id: "bot-3",
        name: "Raven",
        config: {
          model_provider: "openrouter",
          model_id: "openai/gpt-4.1",
          hosted_web_search: true,
          temperature: 0.7,
          max_tokens: 4096,
        },
      },
      open: true,
      onClose: vi.fn(),
      onUpdated: vi.fn(),
    },
  });
  const checkbox = await screen.findByLabelText(/Allow OpenRouter to search/i) as HTMLInputElement;
  expect(checkbox.disabled).toBe(true);
});
