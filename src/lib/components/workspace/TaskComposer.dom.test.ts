// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import TaskComposer from "./TaskComposer.svelte";
import { workspace } from "$lib/workspace.svelte";
import { setLocale } from "$lib/i18n";
import { a11yViolations } from "$lib/test/a11y";
import type { AgentTask } from "$lib/agentTasks.svelte";

function createdTask(): AgentTask {
  return {
    id: "task-new",
    owner_bot_id: "bot-2",
    target_bot_id: "bot-2",
    owner_thread_id: null,
    owner_run_id: null,
    actor_id: "operator-1",
    actor_name: "Operator",
    actor_role: "operator",
    actor_workspace_id: "workspace-1",
    thread_id: "thread-new",
    run_id: null,
    office_id: null,
    title: "Review the migration",
    instruction: "Inspect the rollback path.",
    expected_result: "A verdict with evidence.",
    state: "queued",
    resources: [],
    depends_on: [],
    workspace: "/tmp/work",
    depth: 0,
    auto_allow: false,
    approval_policy: "review",
    hosted_web_search: null,
    result: null,
    error: null,
    created_at: "2026-11-28T10:00:00Z",
    started_at: null,
    completed_at: null,
    updated_at: "2026-11-28T10:00:00Z",
  };
}

describe("TaskComposer", () => {
  beforeEach(() => {
    setLocale("en");
    workspace.bots = [
      { id: "bot-1", name: "Atlas", config: { model_provider: "ollama", hosted_web_search: false } },
      { id: "bot-2", name: "Nova", config: { model_provider: "openrouter", model_id: "openai/gpt-4.1", hosted_web_search: true } },
    ];
  });

  afterEach(() => {
    cleanup();
    workspace.bots = [];
    vi.restoreAllMocks();
  });

  it("prefills an editable brief from a template", async () => {
    const onCreate = vi.fn(async () => createdTask());
    const { container } = render(TaskComposer, { props: { onCreate, onCreated: vi.fn(), onClose: vi.fn() } });

    await fireEvent.click(screen.getByRole("button", { name: /Code review/ }));
    expect((screen.getByLabelText("Title") as HTMLInputElement).value).toBe("Review a change");
    expect((screen.getByLabelText("Instruction") as HTMLTextAreaElement).value).toContain("Review");
    expect((screen.getByLabelText(/Expected result/) as HTMLTextAreaElement).value).not.toBe("");
    expect(await a11yViolations(container)).toEqual([]);
  });

  it("creates a real task with the selected agent and requested lock", async () => {
    const onCreate = vi.fn(async () => createdTask());
    const onCreated = vi.fn();
    render(TaskComposer, { props: { initialBotId: "bot-2", onCreate, onCreated, onClose: vi.fn() } });

    expect(screen.getByText("Nova")).not.toBeNull();
    await fireEvent.input(screen.getByLabelText("Title"), { target: { value: "Review the migration" } });
    await fireEvent.input(screen.getByLabelText("Instruction"), { target: { value: "Inspect the rollback path." } });
    await fireEvent.input(screen.getByLabelText(/Expected result/), { target: { value: "A verdict with evidence." } });
    await fireEvent.click(screen.getByLabelText(/shared browser/i));
    await fireEvent.click(screen.getByRole("button", { name: "Start task" }));

    await waitFor(() => expect(onCreate).toHaveBeenCalledTimes(1));
    expect(onCreate).toHaveBeenCalledWith({
      taskId: expect.any(String),
      targetBotId: "bot-2",
      title: "Review the migration",
      instruction: "Inspect the rollback path.",
      expectedResult: "A verdict with evidence.",
      resources: ["browser"],
      hostedWebSearch: true,
    });
    expect(onCreated).toHaveBeenCalledWith(createdTask());
  });

  it("disables hosted search for unsupported providers", async () => {
    render(TaskComposer, { props: { initialBotId: "bot-1", onCreate: vi.fn(), onCreated: vi.fn(), onClose: vi.fn() } });
    const checkbox = screen.getByLabelText(/Use hosted web search/i) as HTMLInputElement;
    expect(checkbox.disabled).toBe(true);
    expect(checkbox.checked).toBe(false);
    expect(screen.getByText(/only for OpenRouter/i)).not.toBeNull();
  });

  it("validates required fields before invoking the backend", async () => {
    const onCreate = vi.fn(async () => createdTask());
    render(TaskComposer, { props: { onCreate, onCreated: vi.fn(), onClose: vi.fn() } });

    await fireEvent.click(screen.getByRole("button", { name: "Start task" }));
    expect((await screen.findByRole("alert")).textContent).toContain("A task needs a title.");
    expect(onCreate).not.toHaveBeenCalled();
  });

  it("shows a backend failure without losing the editable brief", async () => {
    const onCreate = vi.fn(async () => { throw new Error("Kill switch active"); });
    render(TaskComposer, { props: { onCreate, onCreated: vi.fn(), onClose: vi.fn() } });

    await fireEvent.input(screen.getByLabelText("Title"), { target: { value: "Keep this draft" } });
    await fireEvent.input(screen.getByLabelText("Instruction"), { target: { value: "Keep working." } });
    await fireEvent.click(screen.getByRole("button", { name: "Start task" }));

    expect((await screen.findByRole("alert")).textContent).toContain("Kill switch active");
    expect((screen.getByLabelText("Title") as HTMLInputElement).value).toBe("Keep this draft");
  });

  it("keeps the same idempotency key when an uncertain create is retried", async () => {
    const onCreate = vi.fn()
      .mockRejectedValueOnce(new Error("ipc response lost"))
      .mockResolvedValueOnce(createdTask());
    const onCreated = vi.fn();
    render(TaskComposer, { props: { onCreate, onCreated, onClose: vi.fn() } });

    await fireEvent.input(screen.getByLabelText("Title"), { target: { value: "Retry safely" } });
    await fireEvent.input(screen.getByLabelText("Instruction"), { target: { value: "Do it once." } });
    await fireEvent.click(screen.getByRole("button", { name: "Start task" }));
    expect((await screen.findByRole("alert")).textContent).toContain("ipc response lost");
    await fireEvent.click(screen.getByRole("button", { name: "Start task" }));

    await waitFor(() => expect(onCreate).toHaveBeenCalledTimes(2));
    expect(onCreate.mock.calls[0][0].taskId).toBe(onCreate.mock.calls[1][0].taskId);
    expect(onCreated).toHaveBeenCalledTimes(1);
  });

  it("requires an explicit new id when a retry draft no longer matches", async () => {
    const onCreate = vi.fn()
      .mockRejectedValueOnce(new Error("That task id belongs to a different request."))
      .mockResolvedValueOnce(createdTask());
    render(TaskComposer, { props: { onCreate, onCreated: vi.fn(), onClose: vi.fn() } });

    await fireEvent.input(screen.getByLabelText("Title"), { target: { value: "Edited retry" } });
    await fireEvent.input(screen.getByLabelText("Instruction"), { target: { value: "Do it once." } });
    await fireEvent.click(screen.getByRole("button", { name: "Start task" }));
    expect((await screen.findByRole("alert")).textContent).toContain("already exists with different details");
    expect((screen.getByRole("button", { name: "Start task" }) as HTMLButtonElement).disabled).toBe(true);

    await fireEvent.click(screen.getByRole("button", { name: "Start as new task" }));
    await waitFor(() => expect(onCreate).toHaveBeenCalledTimes(2));
    expect(onCreate.mock.calls[0][0].taskId).not.toBe(onCreate.mock.calls[1][0].taskId);
  });

  it("keeps keyboard focus inside the modal while submission is pending", async () => {
    let resolveCreate!: (task: AgentTask) => void;
    const onCreate = vi.fn(() => new Promise<AgentTask>((resolve) => (resolveCreate = resolve)));
    render(TaskComposer, { props: { onCreate, onCreated: vi.fn(), onClose: vi.fn() } });
    await fireEvent.input(screen.getByLabelText("Title"), { target: { value: "Pending task" } });
    await fireEvent.input(screen.getByLabelText("Instruction"), { target: { value: "Wait for it." } });
    await fireEvent.click(screen.getByRole("button", { name: "Start task" }));
    await waitFor(() => expect((screen.getByRole("button", { name: "Start task" }) as HTMLButtonElement).disabled).toBe(true));
    const dialog = screen.getByRole("dialog", { name: "New task" });
    expect(document.activeElement).toBe(dialog);
    await fireEvent.keyDown(dialog, { key: "Tab" });
    expect(dialog.contains(document.activeElement)).toBe(true);
    expect((document.activeElement as HTMLButtonElement).disabled).toBe(false);
    resolveCreate(createdTask());
    await waitFor(() => expect((screen.getByRole("button", { name: "Start task" }) as HTMLButtonElement).disabled).toBe(false));
  });

  it("closes on Escape so keyboard users can abandon a draft", async () => {
    const onClose = vi.fn();
    render(TaskComposer, { props: { onCreate: vi.fn(), onCreated: vi.fn(), onClose } });
    await fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
