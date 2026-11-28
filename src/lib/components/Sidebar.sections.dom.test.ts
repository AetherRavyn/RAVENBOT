// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { invoke, type InvokeArgs } from "@tauri-apps/api/core";
import Sidebar from "./Sidebar.svelte";
import { sidebarOrganization } from "$lib/sidebarOrganization.svelte";
import { sessionRole } from "$lib/sessionRole.svelte";
import { setLocale } from "$lib/i18n";
import { a11yViolations } from "$lib/test/a11y";
import type { SidebarSection } from "$lib/sidebarGroups";
import { attention, type AttentionItem } from "$lib/attention.svelte";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const invokeMock = vi.mocked(invoke);
const bots = [
  { id: "bot-1", name: "Alpha", status: "idle" },
  { id: "bot-2", name: "Bravo", status: "idle" },
  { id: "bot-3", name: "Charlie", status: "idle" },
  { id: "bot-4", name: "Delta", status: "idle" },
];
let sections: SidebarSection[];
let contactRows: any[];

function contact(bot_id: string, overrides: Record<string, unknown> = {}) {
  return { bot_id, pinned: false, hidden: false, section_id: null, section_sort_order: 0, ...overrides };
}

function renderSidebar(onReorder = vi.fn()) {
  return render(Sidebar, {
    props: {
      bots,
      selectedBotId: null,
      onSelectBot: vi.fn(),
      onBotCreated: vi.fn(),
      onBotUpdated: vi.fn(),
      onBotDeleted: vi.fn(),
      openSettings: vi.fn(),
      onReorder,
    },
  });
}

function dataTransfer() {
  return { effectAllowed: "", dropEffect: "", setData: vi.fn() } as unknown as DataTransfer;
}

beforeEach(() => {
  cleanup();
  setLocale("en");
  window.localStorage.clear();
  attention.items = [];
  sessionRole.role = "owner";
  sessionRole.loaded = true;
  sections = [
    { id: "research", name: "Research", position: 0, collapsed: false },
    { id: "launch", name: "Launch", position: 1, collapsed: false },
  ];
  contactRows = [
    contact("bot-1", { section_id: "research", section_sort_order: 1 }),
    contact("bot-2", { section_id: "research", section_sort_order: 0 }),
    contact("bot-3", { pinned: true, section_id: "research", section_sort_order: 2 }),
    contact("bot-4"),
  ];
  sidebarOrganization.contacts = {};
  sidebarOrganization.sections = [];
  sidebarOrganization.unread = {};
  sidebarOrganization.showHidden = false;
  invokeMock.mockReset();
  invokeMock.mockImplementation(async (command: string, args?: InvokeArgs) => {
    if (command === "list_sidebar_sections") return sections;
    if (command === "list_bot_contacts") return contactRows;
    if (command === "get_unread_counts") return {};
    if (command === "create_sidebar_section") {
      const created = { id: "created", name: String((args as any).name), position: sections.length, collapsed: false };
      sections = [...sections, created];
      return created;
    }
    if (command === "rename_sidebar_section") {
      sections = sections.map((section) => section.id === (args as any).sectionId ? { ...section, name: String((args as any).name) } : section);
      return sections.find((section) => section.id === (args as any).sectionId);
    }
    if (command === "delete_sidebar_section") {
      sections = sections.filter((section) => section.id !== (args as any).sectionId);
      return true;
    }
    if (command === "set_sidebar_section_collapsed") {
      sections = sections.map((section) => section.id === (args as any).sectionId ? { ...section, collapsed: Boolean((args as any).collapsed) } : section);
      return true;
    }
    if (command === "move_bot_in_sidebar") {
      const input = args as any;
      const sourceId = String(input.botId);
      const groupId = String(input.groupId);
      if (groupId.startsWith("custom:")) {
        const sectionId = groupId.slice("custom:".length);
        const members = contactRows
          .filter((row) => row.bot_id !== sourceId && row.section_id === sectionId)
          .sort((a, b) => a.section_sort_order - b.section_sort_order)
          .map((row) => row.bot_id);
        const anchor = input.beforeBotId ? members.indexOf(String(input.beforeBotId)) : -1;
        members.splice(anchor >= 0 ? anchor : members.length, 0, sourceId);
        contactRows = contactRows.map((row) => {
          if (row.bot_id === sourceId) return { ...row, pinned: false, hidden: false, section_id: sectionId };
          const index = members.indexOf(row.bot_id);
          return index >= 0 ? { ...row, section_sort_order: index } : row;
        });
      } else {
        contactRows = contactRows.map((row) => row.bot_id === sourceId
          ? { ...row, pinned: false, hidden: false, section_id: null, section_sort_order: 0 }
          : row);
      }
      return null;
    }
    return null;
  });
});

afterEach(() => {
  cleanup();
  sidebarOrganization.contacts = {};
  sidebarOrganization.sections = [];
  sidebarOrganization.unread = {};
  sidebarOrganization.showHidden = false;
  sessionRole.loaded = false;
  attention.items = [];
  window.localStorage.clear();
  vi.restoreAllMocks();
});

describe("Sidebar custom sections", () => {
  it("renders empty sections and orders custom members independently", async () => {
    const { container } = renderSidebar();
    await waitFor(() => expect(screen.getByRole("button", { name: /^Research · 2/ })).toBeTruthy());
    expect(screen.getByRole("button", { name: /^Launch · 0/ })).toBeTruthy();
    const rows = Array.from(container.querySelectorAll("[data-bot-id]")).map((row) => row.getAttribute("data-bot-id"));
    expect(rows[0]).toBe("bot-3");
    expect(rows.indexOf("bot-2")).toBeLessThan(rows.indexOf("bot-1"));
    expect(await a11yViolations(container)).toEqual([]);
  });

  it("creates a persistent named section", async () => {
    const { container } = renderSidebar();
    await waitFor(() => expect(container.textContent).toContain("Research"));
    await fireEvent.click(screen.getByRole("button", { name: "New section" }));
    await fireEvent.input(screen.getByLabelText("Section name"), { target: { value: "Operations" } });
    await fireEvent.click(screen.getByRole("button", { name: "Create section" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("create_sidebar_section", { name: "Operations" }));
    await waitFor(() => expect(screen.getByRole("button", { name: /^Operations · 0/ })).toBeTruthy());
  });

  it("renames and deletes a section through accessible controls", async () => {
    const { container } = renderSidebar();
    await waitFor(() => expect(container.textContent).toContain("Research"));
    await fireEvent.click(screen.getByRole("button", { name: "Research section options" }));
    await fireEvent.click(screen.getByRole("button", { name: "Rename section" }));
    await fireEvent.input(screen.getByLabelText("Section name"), { target: { value: "Research Lab" } });
    await fireEvent.click(screen.getByRole("button", { name: "Save section" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("rename_sidebar_section", { sectionId: "research", name: "Research Lab" }));

    await fireEvent.click(screen.getByRole("button", { name: "Research Lab section options" }));
    await fireEvent.click(screen.getByRole("button", { name: "Delete section" }));
    await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Delete section" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("delete_sidebar_section", { sectionId: "research" }));
  });

  it("persists custom collapse state", async () => {
    const { container } = renderSidebar();
    const heading = await waitFor(() => screen.getByRole("button", { name: /^Research · 2/ }));
    await fireEvent.click(heading);
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("set_sidebar_section_collapsed", { sectionId: "research", collapsed: true }));
    expect(container.textContent).not.toContain("Alpha");
    expect(container.textContent).not.toContain("Bravo");

    await fireEvent.input(screen.getByPlaceholderText("Filter fleet..."), { target: { value: "Alpha" } });
    await waitFor(() => expect(container.textContent).toContain("Alpha"));
    expect((container.querySelector("[data-bot-id='bot-1']") as HTMLElement).draggable).toBe(false);
  });

  it("moves a bot across groups with one atomic placement command", async () => {
    const onReorder = vi.fn();
    const { container } = renderSidebar(onReorder);
    await waitFor(() => expect(container.querySelector("[data-bot-id='bot-1']")).toBeTruthy());
    const transfer = dataTransfer();
    await fireEvent.dragStart(container.querySelector("[data-bot-id='bot-1']")!, { dataTransfer: transfer });
    await fireEvent.dragOver(container.querySelector("[data-bot-id='bot-4']")!, { dataTransfer: transfer, clientY: 100 });
    await fireEvent.drop(container.querySelector("[data-bot-id='bot-4']")!, { dataTransfer: transfer, clientY: 100 });
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("move_bot_in_sidebar", {
      botId: "bot-1",
      groupId: "agents",
      beforeBotId: null,
    }));
    expect(onReorder).toHaveBeenCalledWith(expect.any(Array), false);
  });

  it("rolls back the preview when an atomic move fails", async () => {
    const base = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((command: string, args?: InvokeArgs) =>
      command === "move_bot_in_sidebar"
        ? Promise.reject(new Error("database busy"))
        : base(command, args),
    );
    const onReorder = vi.fn();
    const { container } = renderSidebar(onReorder);
    await waitFor(() => expect(container.querySelector("[data-bot-id='bot-1']")).toBeTruthy());
    const transfer = dataTransfer();
    await fireEvent.dragStart(container.querySelector("[data-bot-id='bot-1']")!, { dataTransfer: transfer });
    await fireEvent.dragOver(container.querySelector("[data-bot-id='bot-4']")!, { dataTransfer: transfer, clientY: 100 });
    await fireEvent.drop(container.querySelector("[data-bot-id='bot-4']")!, { dataTransfer: transfer, clientY: 100 });
    await waitFor(() => expect(onReorder).toHaveBeenCalledTimes(2));
    expect(onReorder).toHaveBeenLastCalledWith(["bot-1", "bot-2", "bot-3", "bot-4"], false);
    expect(sidebarOrganization.contacts["bot-1"].sectionId).toBe("research");
  });

  it("accepts a drop on an empty custom heading", async () => {
    const { container } = renderSidebar();
    await waitFor(() => expect(container.querySelector("[data-bot-id='bot-4']")).toBeTruthy());
    const transfer = dataTransfer();
    await fireEvent.dragStart(container.querySelector("[data-bot-id='bot-4']")!, { dataTransfer: transfer });
    const heading = container.querySelector("[data-group-id='custom:launch']")!;
    await fireEvent.dragOver(heading, { dataTransfer: transfer });
    await fireEvent.drop(heading, { dataTransfer: transfer });
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("move_bot_in_sidebar", {
      botId: "bot-4",
      groupId: "custom:launch",
      beforeBotId: null,
    }));
  });

  it("keeps active attention in Waiting and rejects manual waiting moves", async () => {
    const waiting: AttentionItem = {
      id: "q1",
      kind: "question",
      bot_id: "bot-2",
      bot_name: "Bravo",
      thread_id: "thread-2",
      office_id: null,
      office_name: null,
      title: "Which branch?",
      detail: "Choose a branch",
      risk: null,
      state: "pending",
      question_kind: null,
      created_at: "2026-11-28T10:00:00Z",
    };
    attention.items = [waiting];
    const { container } = renderSidebar();
    await waitFor(() => expect(screen.getByRole("button", { name: /^Waiting on you · 1/ })).toBeTruthy());
    await waitFor(() => expect(screen.getByRole("button", { name: /^Research · 1/ })).toBeTruthy());
    const transfer = dataTransfer();
    await fireEvent.dragStart(container.querySelector("[data-bot-id='bot-4']")!, { dataTransfer: transfer });
    const waitingHeading = container.querySelector("[data-group-id='waiting']")!;
    await fireEvent.dragOver(waitingHeading, { dataTransfer: transfer });
    await fireEvent.drop(waitingHeading, { dataTransfer: transfer });
    expect(invokeMock).not.toHaveBeenCalledWith("move_bot_in_sidebar", expect.anything());

    await fireEvent.dragStart(container.querySelector("[data-bot-id='bot-2']")!, { dataTransfer: transfer });
    const researchHeading = container.querySelector("[data-group-id='custom:research']")!;
    await fireEvent.dragOver(researchHeading, { dataTransfer: transfer });
    await fireEvent.drop(researchHeading, { dataTransfer: transfer });
    expect(invokeMock).not.toHaveBeenCalledWith("move_bot_in_sidebar", expect.anything());
  });

  it("reorders within a custom section from the keyboard action menu", async () => {
    const { container } = renderSidebar();
    await waitFor(() => expect(container.querySelector("[data-bot-id='bot-2']")).toBeTruthy());
    const row = container.querySelector("[data-bot-id='bot-2']") as HTMLElement;
    await fireEvent.click(within(row).getByRole("button", { name: "Agent options" }));
    await fireEvent.click(screen.getByRole("button", { name: "Move later" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("move_bot_in_sidebar", {
      botId: "bot-2",
      groupId: "custom:research",
      beforeBotId: null,
    }));
    await waitFor(() => {
      const order = Array.from(container.querySelectorAll("[data-bot-id]")).map((row) => row.getAttribute("data-bot-id"));
      expect(order.indexOf("bot-1")).toBeLessThan(order.indexOf("bot-2"));
    });
  });

  it("lets a viewer locally expand a shared collapsed section", async () => {
    sessionRole.role = "viewer";
    sections = sections.map((section) => section.id === "research" ? { ...section, collapsed: true } : section);
    const { container } = renderSidebar();
    const heading = await waitFor(() => screen.getByRole("button", { name: /^Research · 2/ }));
    expect(heading.getAttribute("aria-expanded")).toBe("false");
    expect(container.textContent).not.toContain("Alpha");
    await fireEvent.click(heading);
    await waitFor(() => expect(container.textContent).toContain("Alpha"));
    expect(invokeMock).not.toHaveBeenCalledWith("set_sidebar_section_collapsed", expect.anything());
  });

  it("disables organization for viewers and until the role is loaded", async () => {
    sessionRole.role = "viewer";
    const { container } = renderSidebar();
    await waitFor(() => expect(container.textContent).toContain("Research"));
    expect((screen.getByRole("button", { name: "New section" }) as HTMLButtonElement).disabled).toBe(true);
    expect((container.querySelector("[data-bot-id='bot-1']") as HTMLElement).draggable).toBe(false);
    sessionRole.loaded = false;
    expect((screen.getByRole("button", { name: "New section" }) as HTMLButtonElement).disabled).toBe(true);
  });
});
