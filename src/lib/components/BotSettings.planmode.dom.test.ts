// @vitest-environment jsdom
/**
 * Plan Mode toggle in the agent builder (approval/security area).
 *
 * Round-trip: `bot.config.plan_mode` hydrates into the toggle, and Save
 * writes the toggled value back through `update_bot` as `config.plan_mode`.
 * Toggling must also make the dialog dirty (planMode is in the snapshot).
 */
import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";

const calls: { cmd: string; args: any }[] = [];

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (cmd: string, args?: any) => {
    calls.push({ cmd, args });
    switch (cmd) {
      case "get_model_catalog":
        return [
          {
            id: "ollama",
            name: "Ollama",
            icon: "🦙",
            description: "Local",
            keyless: true,
            default_model: "llama3.1:8b",
            supports_tools: true,
            fallback_models: [{ id: "llama3.1:8b", name: "Llama 3.1 8B" }],
          },
        ];
      case "list_all_skills":
      case "fetch_provider_models":
      case "get_configured_providers":
        return [];
      case "get_default_model":
        return { provider: "ollama", model: "llama3.1:8b" };
      case "default_workspace_for":
        return "/tmp/work";
      case "list_tts_voices":
        return { engine: "local", multi_voice: false, voices: [] };
      case "set_approval_mode":
        return "full";
      default:
        return null;
    }
  }),
}));

const { default: BotSettings } = await import("./BotSettings.svelte");
const { setLocale } = await import("$lib/i18n");

const settle = () => new Promise((r) => setTimeout(r, 120));

function renderSettings(planMode: boolean | undefined) {
  setLocale("en");
  const config: any = {
    model_provider: "ollama",
    model_id: "llama3.1:8b",
    temperature: 0.7,
    max_tokens: 4096,
  };
  if (planMode !== undefined) config.plan_mode = planMode;
  return render(BotSettings, {
    props: {
      bot: { id: "bot-1", name: "Coder", config },
      open: true,
      onClose: vi.fn(),
      onUpdated: vi.fn(),
    },
  });
}

async function openIdentityTab() {
  await settle();
  await fireEvent.click(screen.getByText(/Identity & Avatar/i));
  await settle();
}

afterEach(() => {
  cleanup();
  calls.length = 0;
});

it("hydrates a stored plan_mode=true and saves it back as false after toggling off", async () => {
  renderSettings(true);
  await openIdentityTab();

  expect(screen.getByText("Plan Mode")).toBeTruthy();
  expect(screen.getByText(/tools that would change files or state are refused/i)).toBeTruthy();

  const checkbox = screen.getByLabelText(/Plan only/i) as HTMLInputElement;
  expect(checkbox.checked).toBe(true);

  await fireEvent.click(checkbox);
  expect(checkbox.checked).toBe(false);

  await fireEvent.click(screen.getByText(/Save Changes/i));
  await settle();

  const save = calls.find((c) => c.cmd === "update_bot");
  expect(save, "update_bot was called on Save").toBeTruthy();
  expect(save!.args.bot.config.plan_mode).toBe(false);
});

it("defaults an absent plan_mode to off and saves it back as true after toggling on", async () => {
  renderSettings(undefined);
  await openIdentityTab();

  const checkbox = screen.getByLabelText(/Plan only/i) as HTMLInputElement;
  expect(checkbox.checked).toBe(false);

  await fireEvent.click(checkbox);
  expect(checkbox.checked).toBe(true);

  await fireEvent.click(screen.getByText(/Save Changes/i));
  await settle();

  const save = calls.find((c) => c.cmd === "update_bot");
  expect(save, "update_bot was called on Save").toBeTruthy();
  expect(save!.args.bot.config.plan_mode).toBe(true);
});
