// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { invoke } from "@tauri-apps/api/core";
import Onboarding from "./Onboarding.svelte";
import { setLocale } from "$lib/i18n";
import { a11yViolations } from "$lib/test/a11y";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const invokeMock = vi.mocked(invoke);
let providers: string[] = [];
let agent: any = null;
let local = true;

function props(overrides: Record<string, unknown> = {}) {
  return {
    open: true,
    onOpenSettings: vi.fn(),
    onSkip: vi.fn(),
    bots: [],
    officeCount: 0,
    onOfficeCreated: vi.fn(),
    ...overrides,
  };
}

describe("Onboarding", () => {
  beforeEach(() => {
    cleanup();
    setLocale("en");
    localStorage.clear();
    providers = [];
    agent = null;
    local = true;
    invokeMock.mockReset();
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "get_configured_providers") return providers;
      if (command === "get_default_agent") return agent;
      if (command === "probe_ollama") {
        return local
          ? {
              base_url: "http://127.0.0.1:11434",
              count: 2,
              models: [
                { id: "llama3.1:8b", name: "Llama 3.1 8B", supports_tools: true },
                { id: "vision:latest", name: "Vision", supports_tools: false },
              ],
            }
          : { models: [] };
      }
      if (command === "get_default_model") {
        return providers[0]
          ? { provider: providers[0], model: "gpt-4o-mini" }
          : { provider: "ollama", model: "llama3.1:8b" };
      }
      if (command === "fetch_provider_models") {
        return [{ id: "gpt-4o-mini", name: "GPT-4o mini" }];
      }
      if (command === "create_default_agent") {
        agent = { id: "bot-1", name: "The Raven", config: { model_provider: "ollama" } };
        return agent;
      }
      throw new Error(`unexpected command ${command}`);
    });
  });

  afterEach(() => {
    cleanup();
    localStorage.clear();
  });

  it("walks language → local model → agent → first office without auto-sending", async () => {
    const onSkip = vi.fn();
    const { container } = render(Onboarding, { props: props({ onSkip }) });

    await waitFor(() => expect(screen.getByText("Choose your language")).toBeTruthy());
    expect(await a11yViolations(container)).toEqual([]);
    await fireEvent.click(screen.getByRole("button", { name: /English/ }));
    await fireEvent.click(screen.getByRole("button", { name: "Continue" }));

    await waitFor(() => expect(screen.getByText("Local Ollama detected")).toBeTruthy());
    await fireEvent.click(screen.getByRole("button", { name: /Llama 3.1 8B/ }));
    await waitFor(() => expect(screen.getByText("ollama/llama3.1:8b")).toBeTruthy());
    await fireEvent.click(screen.getByRole("button", { name: "Create The Raven" }));

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("create_default_agent", {
        name: "The Raven",
        provider: "ollama",
        model: "llama3.1:8b",
      }),
    );
    expect(onSkip).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.getByText("Create your first office")).toBeTruthy());
    await fireEvent.click(screen.getByRole("button", { name: "Create First Office" }));
    await waitFor(() => expect(screen.getByRole("dialog", { name: "New Office" })).toBeTruthy());
  });

  it("opens provider settings when no model path exists", async () => {
    local = false;
    localStorage.setItem("raven.onboarding.language", "1");
    const onOpenSettings = vi.fn();
    render(Onboarding, { props: props({ onOpenSettings }) });
    await waitFor(() => expect(screen.getByText(/No provider is connected yet/)).toBeTruthy());
    await fireEvent.click(screen.getByRole("button", { name: "Open Settings" }));
    expect(onOpenSettings).toHaveBeenCalledTimes(1);
  });

  it("skips completed language/provider/agent steps and shows the office finish", async () => {
    local = false;
    providers = ["openai"];
    agent = { id: "bot-1", name: "The Raven", config: { model_provider: "openai" } };
    localStorage.setItem("raven.onboarding.language", "1");
    const onSkip = vi.fn();
    render(Onboarding, { props: props({ onSkip, officeCount: 1 }) });
    await waitFor(() => expect(screen.getByText("Office ready")).toBeTruthy());
    await fireEvent.click(screen.getByRole("button", { name: "Start working" }));
    expect(onSkip).toHaveBeenCalledTimes(1);
  });
});
