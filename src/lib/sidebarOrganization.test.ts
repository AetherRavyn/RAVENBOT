import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { sidebarOrganization } from "./sidebarOrganization.svelte";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

const invokeMock = vi.mocked(invoke);

beforeEach(() => {
  sidebarOrganization.contacts = {};
  sidebarOrganization.sections = [];
  sidebarOrganization.unread = {};
  sidebarOrganization.showHidden = false;
  invokeMock.mockReset();
});

afterEach(() => {
  sidebarOrganization.contacts = {};
  sidebarOrganization.sections = [];
  sidebarOrganization.unread = {};
  vi.restoreAllMocks();
});

describe("sidebar organization store", () => {
  it("refreshes contacts, custom sections and unread counts", async () => {
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "list_bot_contacts") return [
        { bot_id: "a", pinned: false, hidden: false, section_id: "research", section_sort_order: 3 },
      ];
      if (command === "list_sidebar_sections") return [
        { id: "research", name: "Research", position: 0, collapsed: true },
      ];
      if (command === "get_unread_counts") return { a: 2 };
      return null;
    });
    await sidebarOrganization.refresh();
    expect(sidebarOrganization.contacts.a).toEqual({
      pinned: false,
      hidden: false,
      sectionId: "research",
      sectionOrder: 3,
    });
    expect(sidebarOrganization.sections[0].collapsed).toBe(true);
    expect(sidebarOrganization.unread.a).toBe(2);
  });

  it("does not let an older refresh overwrite a newer mutation", async () => {
    let resolveContacts!: (value: unknown[]) => void;
    let contactReads = 0;
    invokeMock.mockImplementation((command: string) => {
      if (command === "list_bot_contacts") {
        contactReads += 1;
        if (contactReads === 1) return new Promise((resolve) => (resolveContacts = resolve));
        return Promise.resolve([{ bot_id: "a", pinned: true, hidden: false, section_id: null, section_sort_order: 0 }]);
      }
      if (command === "list_sidebar_sections") return Promise.resolve([]);
      if (command === "get_unread_counts") return Promise.resolve({});
      return Promise.resolve(null);
    });
    const refreshing = sidebarOrganization.refresh();
    await Promise.resolve();
    await sidebarOrganization.setPinned("a", true);
    resolveContacts([{ bot_id: "a", pinned: false, hidden: false, section_id: null, section_sort_order: 0 }]);
    await refreshing;
    expect(sidebarOrganization.contacts.a.pinned).toBe(true);
  });

  it("rolls back an optimistic pin when IPC fails", async () => {
    sidebarOrganization.contacts.a = { pinned: false, hidden: false, sectionId: "research", sectionOrder: 1 };
    invokeMock.mockRejectedValueOnce(new Error("denied"));
    await expect(sidebarOrganization.setPinned("a", true)).rejects.toThrow("denied");
    expect(sidebarOrganization.contacts.a.pinned).toBe(false);
    expect(sidebarOrganization.contacts.a.sectionId).toBe("research");
  });

  it("moves with an anchor and keeps the underlying section when pinned", async () => {
    sidebarOrganization.contacts.a = { pinned: false, hidden: false, sectionId: "research", sectionOrder: 1 };
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "move_bot_in_sidebar") return null;
      if (command === "list_bot_contacts") return [
        { bot_id: "a", pinned: true, hidden: false, section_id: "research", section_sort_order: 1 },
      ];
      if (command === "list_sidebar_sections") return [];
      if (command === "get_unread_counts") return {};
      return null;
    });
    await sidebarOrganization.moveBot("a", "pinned", "b");
    expect(invokeMock).toHaveBeenCalledWith("move_bot_in_sidebar", {
      botId: "a",
      groupId: "pinned",
      beforeBotId: "b",
    });
    expect(sidebarOrganization.contacts.a.pinned).toBe(true);
    expect(sidebarOrganization.contacts.a.sectionId).toBe("research");
  });

  it("clears memberships on section delete and rolls them back on failure", async () => {
    sidebarOrganization.sections = [{ id: "research", name: "Research", position: 0, collapsed: false }];
    sidebarOrganization.contacts.a = { pinned: false, hidden: true, sectionId: "research", sectionOrder: 1 };
    invokeMock.mockRejectedValueOnce(new Error("database busy"));
    await expect(sidebarOrganization.deleteSection("research")).rejects.toThrow("database busy");
    expect(sidebarOrganization.sections).toHaveLength(1);
    expect(sidebarOrganization.contacts.a.sectionId).toBe("research");
    expect(sidebarOrganization.contacts.a.hidden).toBe(true);
  });
});
