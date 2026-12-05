// @vitest-environment jsdom
/**
 * Permission Rules editor in the agent builder.
 *
 * Covers the round-trip the editor exists for: rules stored in
 * `bot.config.permission_rules` hydrate into the editor, adding/removing
 * rows works, and Save writes trimmed rules back through the existing
 * `update_bot` full-bot flow — dropping any row whose tool is blank.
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

function renderSettings() {
  setLocale("en");
  return render(BotSettings, {
    props: {
      bot: {
        id: "bot-1",
        name: "Coder",
        config: {
          model_provider: "ollama",
          model_id: "llama3.1:8b",
          temperature: 0.7,
          max_tokens: 4096,
          permission_rules: [
            { tool: "shell_exec", pattern: "git push*", effect: "deny" },
            { tool: "*", pattern: "", effect: "allow" },
          ],
        },
      },
      open: true,
      onClose: vi.fn(),
      onUpdated: vi.fn(),
    },
  });
}

async function openIdentityTab() {
  await settle();
  const tab = screen.getByText(/Identity & Avatar/i);
  await fireEvent.click(tab);
  await settle();
}

afterEach(() => {
  cleanup();
  calls.length = 0;
});

it("hydrates stored permission rules into the editor", async () => {
  renderSettings();
  await openIdentityTab();

  expect(screen.getByText(/Permission Rules/i)).toBeTruthy();
  expect(screen.getByText(/Deny wins first/i)).toBeTruthy();

  const toolInputs = screen.getAllByPlaceholderText("shell_exec or *") as HTMLInputElement[];
  const patternInputs = screen.getAllByPlaceholderText(
    "prefix* or substring",
  ) as HTMLInputElement[];
  expect(toolInputs).toHaveLength(2);
  expect(patternInputs).toHaveLength(2);
  expect(toolInputs[0].value).toBe("shell_exec");
  expect(patternInputs[0].value).toBe("git push*");
  expect(toolInputs[1].value).toBe("*");
  // Effects hydrate too: the stored deny / allow show as the select values.
  expect(screen.getByText("Deny")).toBeTruthy();
  expect(screen.getAllByText("Allow").length).toBeGreaterThan(0);
});

it("adds and removes rules, and Save trims them and drops blank tools", async () => {
  renderSettings();
  await openIdentityTab();

  // Add a rule, fill it with padded values, then add another blank one.
  await fireEvent.click(screen.getByText(/Add rule/i));
  let toolInputs = screen.getAllByPlaceholderText("shell_exec or *") as HTMLInputElement[];
  expect(toolInputs).toHaveLength(3);
  await fireEvent.input(toolInputs[2], { target: { value: "  file_write  " } });
  const patternInputs = screen.getAllByPlaceholderText(
    "prefix* or substring",
  ) as HTMLInputElement[];
  await fireEvent.input(patternInputs[2], { target: { value: "  src/*  " } });

  await fireEvent.click(screen.getByText(/Add rule/i));
  toolInputs = screen.getAllByPlaceholderText("shell_exec or *") as HTMLInputElement[];
  expect(toolInputs).toHaveLength(4);

  // Remove the second stored rule ("*").
  const removeButtons = screen.getAllByLabelText(/Remove rule/i);
  expect(removeButtons).toHaveLength(4);
  await fireEvent.click(removeButtons[1]);
  toolInputs = screen.getAllByPlaceholderText("shell_exec or *") as HTMLInputElement[];
  expect(toolInputs).toHaveLength(3);

  await fireEvent.click(screen.getByText(/Save Changes/i));
  await settle();

  const save = calls.find((c) => c.cmd === "update_bot");
  expect(save, "update_bot was called on Save").toBeTruthy();
  expect(save!.args.bot.config.permission_rules).toEqual([
    { tool: "shell_exec", pattern: "git push*", effect: "deny" },
    { tool: "file_write", pattern: "src/*", effect: "allow" },
  ]);
});
