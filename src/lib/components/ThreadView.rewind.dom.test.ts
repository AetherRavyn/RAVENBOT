// @vitest-environment jsdom
/**
 * Thread rewind: the per-message "Rewind to here" action opens a confirm
 * dialog (file revert OFF by default), confirm calls `rewind_thread`, the
 * transcript reloads through `loadMessages`, and the toast reports the
 * backend's own counts. A failed rewind shows an error and keeps the dialog.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";

const calls: { cmd: string; args: any }[] = [];
let failRewind = false;

const IDS = [
  "11111111-1111-4111-8111-111111111111",
  "22222222-2222-4222-8222-222222222222",
  "33333333-3333-4333-8333-333333333333",
  "44444444-4444-4444-8444-444444444444",
];

function seedMessages() {
  const at = (n: number) => `2026-01-01T00:00:0${n}Z`;
  return [
    { id: IDS[0], thread_id: "t1", role: "user", content: "First ask", created_at: at(1) },
    { id: IDS[1], thread_id: "t1", role: "assistant", content: "Second reply", created_at: at(2) },
    { id: IDS[2], thread_id: "t1", role: "user", content: "Third ask", created_at: at(3) },
    { id: IDS[3], thread_id: "t1", role: "assistant", content: "Fourth reply", created_at: at(4) },
  ];
}

let serverMessages: any[] = [];

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (cmd: string, args?: any) => {
    calls.push({ cmd, args });
    switch (cmd) {
      case "get_session_usage":
        return { tokens: 0, cost: 0 };
      case "list_threads":
        return [
          {
            id: "t1",
            bot_id: "bot-1",
            title: "Rewind chat",
            created_at: "2026-01-01T00:00:00Z",
            updated_at: "2026-01-01T00:00:00Z",
          },
        ];
      case "list_messages_page":
      case "list_messages":
        return cmd === "list_messages"
          ? serverMessages
          : { messages: serverMessages, has_more: false };
      case "rewind_thread": {
        if (failRewind) throw new Error("backend says no");
        const index = serverMessages.findIndex((m) => m.id === args.upToMessageId);
        const removed = serverMessages.length - (index + 1);
        serverMessages = serverMessages.slice(0, index + 1);
        return {
          messages_removed: removed,
          files_reverted_runs: args.revertFiles ? 1 : 0,
        };
      }
      case "get_thread_goal":
      case "get_thread_worktree":
        return null;
      case "list_pending_approvals_for_bot":
      case "list_pending_questions_for_bot":
      case "list_channels":
      case "list_all_skills":
      case "list_file_changes":
      case "list_recent_file_changes":
      case "get_configured_providers":
      case "fetch_provider_models":
      case "get_model_catalog":
        return [];
      case "get_default_model":
        return { provider: "ollama", model: "llama3.1:8b" };
      case "probe_ollama":
        return true;
      default:
        return null;
    }
  }),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
}));

vi.mock("$lib/toast", () => ({ notify: vi.fn() }));

const { default: ThreadView } = await import("./ThreadView.svelte");
const { setLocale } = await import("$lib/i18n");
const { notify } = await import("$lib/toast");

const BOT = {
  id: "bot-1",
  name: "Raven",
  status: "idle",
  avatar_url: null,
  avatar_style: null,
  is_orchestrator: false,
  config: { model_provider: "ollama", model_id: "llama3.1:8b" },
};

beforeEach(() => {
  cleanup();
  calls.length = 0;
  failRewind = false;
  serverMessages = seedMessages();
  vi.mocked(notify).mockClear();
  setLocale("en");
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
  window.matchMedia = ((query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addEventListener: () => {},
    removeEventListener: () => {},
    dispatchEvent: () => false,
  })) as unknown as typeof window.matchMedia;
  Element.prototype.animate = vi.fn(() => ({
    cancel: () => {},
    finished: Promise.resolve(),
  })) as unknown as typeof Element.prototype.animate;
});

afterEach(cleanup);

async function renderThread() {
  render(ThreadView, { props: { bot: BOT } });
  await screen.findByText("Fourth reply", {}, { timeout: 4000 });
}

describe("thread rewind", () => {
  it("rewinds to the chosen message, defaulting file revert off, and reloads", async () => {
    await renderThread();

    const rewindButtons = screen.getAllByLabelText("Rewind to here");
    expect(rewindButtons.length).toBeGreaterThanOrEqual(4);
    await fireEvent.click(rewindButtons[1]); // m2, the assistant reply

    const dialog = screen.getByRole("dialog");
    expect(dialog.textContent).toContain("Every later message will be removed");

    const revert = screen.getByLabelText(/Also revert files changed/i) as HTMLInputElement;
    expect(revert.checked).toBe(false);

    await fireEvent.click(screen.getByRole("button", { name: "Rewind" }));

    await waitFor(
      () => {
        const call = calls.find((c) => c.cmd === "rewind_thread");
        expect(call).toBeTruthy();
        expect(call!.args).toEqual({ threadId: "t1", upToMessageId: IDS[1], revertFiles: false });
      },
      { timeout: 4000 },
    );
    await waitFor(() => {
      expect(screen.queryByText("Fourth reply")).toBeNull();
      expect(screen.queryByRole("dialog")).toBeNull();
    });
    expect(screen.getByText("Second reply")).toBeTruthy();
    expect(notify).toHaveBeenCalledWith("Removed 2 later messages.", "success");
  });

  it("includes file runs in the report only when revert was requested", async () => {
    await renderThread();

    const rewindButtons = screen.getAllByLabelText("Rewind to here");
    await fireEvent.click(rewindButtons[1]);

    const revert = screen.getByLabelText(/Also revert files changed/i) as HTMLInputElement;
    await fireEvent.click(revert);
    expect(revert.checked).toBe(true);

    await fireEvent.click(screen.getByRole("button", { name: "Rewind" }));

    await waitFor(
      () => {
        expect(notify).toHaveBeenCalledWith(
          "Removed 2 later messages. Reverted 1 file-change run.",
          "success",
        );
      },
      { timeout: 4000 },
    );
    const call = calls.find((c) => c.cmd === "rewind_thread");
    expect(call!.args.revertFiles).toBe(true);
  });

  it("reports failure honestly and keeps the dialog and messages", async () => {
    failRewind = true;
    await renderThread();

    const rewindButtons = screen.getAllByLabelText("Rewind to here");
    await fireEvent.click(rewindButtons[1]);
    await fireEvent.click(screen.getByRole("button", { name: "Rewind" }));

    await waitFor(
      () => {
        expect(notify).toHaveBeenCalledWith(
          expect.stringContaining("Rewind failed"),
          "error",
        );
      },
      { timeout: 4000 },
    );
    // No fake success: later messages are still there and the dialog stays up.
    expect(screen.getByText("Fourth reply")).toBeTruthy();
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(screen.queryByText(/Removed \d+ later messages/)).toBeNull();
  });
});
