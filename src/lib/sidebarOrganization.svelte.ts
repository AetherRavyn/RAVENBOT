/** Workspace-shared sidebar organization: contacts, custom sections and unread. */
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  sectionIdFromGroup,
  sidebarGroupForBot,
  type SidebarContact,
  type SidebarGroupId,
  type SidebarSection,
} from "$lib/sidebarGroups";

interface ContactRow {
  bot_id: string;
  pinned: boolean;
  hidden: boolean;
  section_id: string | null;
  section_sort_order: number;
  last_read_at?: string | null;
}

class SidebarOrganization {
  contacts = $state<Record<string, SidebarContact>>({});
  sections = $state<SidebarSection[]>([]);
  unread = $state<Record<string, number>>({});
  showHidden = $state(false);

  private refs = 0;
  private unlisten: UnlistenFn | null = null;
  private listening = false;
  private refreshSeq = 0;
  private refreshTimer: ReturnType<typeof setTimeout> | null = null;

  async refresh(): Promise<void> {
    const request = ++this.refreshSeq;
    const [contacts, sections, unread] = await Promise.allSettled([
      invoke<ContactRow[]>("list_bot_contacts"),
      invoke<SidebarSection[]>("list_sidebar_sections"),
      invoke<Record<string, number>>("get_unread_counts"),
    ]);
    if (request !== this.refreshSeq) return;
    if (contacts.status === "fulfilled" && Array.isArray(contacts.value)) {
      this.contacts = Object.fromEntries(contacts.value.map((row) => [
        row.bot_id,
        {
          pinned: Boolean(row.pinned),
          hidden: Boolean(row.hidden),
          sectionId: row.section_id ?? null,
          sectionOrder: Number(row.section_sort_order) || 0,
        },
      ]));
    }
    if (sections.status === "fulfilled" && Array.isArray(sections.value)) {
      this.sections = [...sections.value].sort((a, b) => a.position - b.position);
    }
    if (unread.status === "fulfilled" && unread.value && typeof unread.value === "object") {
      this.unread = unread.value;
    }
  }

  async start(): Promise<void> {
    this.refs += 1;
    if (this.refs === 1) {
      window.addEventListener("bots-changed", this.onBotsChanged);
      if (!this.unlisten && !this.listening) {
        this.listening = true;
        try {
          const unlisten = await listen("agent-stream", (event) => {
            const payload = event.payload as { kind?: string; state?: string } | null;
            if (payload?.kind === "status" && payload.state === "done") this.scheduleRefresh();
          });
          if (Number(this.refs) === 0) {
            unlisten();
            return;
          }
          this.unlisten = unlisten;
        } catch {
          // Explicit refresh and the legacy window event still work in tests
          // and hosts where the Tauri event bridge is unavailable.
        } finally {
          this.listening = false;
        }
      }
      await this.refresh();
    }
  }

  stop(): void {
    this.refs = Math.max(0, this.refs - 1);
    if (this.refs > 0) return;
    window.removeEventListener("bots-changed", this.onBotsChanged);
    this.unlisten?.();
    this.unlisten = null;
    if (this.refreshTimer) clearTimeout(this.refreshTimer);
    this.refreshTimer = null;
  }

  private onBotsChanged = () => void this.refresh();

  private scheduleRefresh(): void {
    if (this.refreshTimer) clearTimeout(this.refreshTimer);
    this.refreshTimer = setTimeout(() => {
      this.refreshTimer = null;
      void this.refresh();
    }, 250);
  }

  async setPinned(botId: string, pinned: boolean): Promise<void> {
    this.refreshSeq += 1;
    const previous = this.contacts[botId];
    this.contacts = {
      ...this.contacts,
      [botId]: {
        pinned,
        hidden: previous?.hidden ?? false,
        sectionId: previous?.sectionId ?? null,
        sectionOrder: previous?.sectionOrder ?? 0,
      },
    };
    try {
      await invoke("set_bot_pinned", { botId, pinned });
      void this.refresh();
    } catch (error) {
      this.restoreContact(botId, previous);
      throw error;
    }
  }

  async setHidden(botId: string, hidden: boolean): Promise<void> {
    this.refreshSeq += 1;
    const previous = this.contacts[botId];
    this.contacts = {
      ...this.contacts,
      [botId]: {
        pinned: previous?.pinned ?? false,
        hidden,
        sectionId: previous?.sectionId ?? null,
        sectionOrder: previous?.sectionOrder ?? 0,
      },
    };
    try {
      await invoke("set_bot_hidden", { botId, hidden });
      void this.refresh();
    } catch (error) {
      this.restoreContact(botId, previous);
      throw error;
    }
  }

  async markRead(botId: string): Promise<void> {
    this.refreshSeq += 1;
    const previous = this.unread[botId];
    this.unread = { ...this.unread, [botId]: 0 };
    try {
      await invoke("mark_bot_read", { botId });
      void this.refresh();
    } catch (error) {
      this.unread = { ...this.unread, [botId]: previous ?? 0 };
      throw error;
    }
  }

  async createSection(name: string): Promise<SidebarSection> {
    this.refreshSeq += 1;
    const section = await invoke<SidebarSection>("create_sidebar_section", { name });
    this.sections = [...this.sections, section].sort((a, b) => a.position - b.position);
    void this.refresh();
    return section;
  }

  async renameSection(sectionId: string, name: string): Promise<void> {
    this.refreshSeq += 1;
    const previous = this.sections;
    this.sections = this.sections.map((section) =>
      section.id === sectionId ? { ...section, name } : section,
    );
    try {
      const renamed = await invoke<SidebarSection>("rename_sidebar_section", { sectionId, name });
      this.sections = this.sections.map((section) => section.id === sectionId ? renamed : section);
      void this.refresh();
    } catch (error) {
      this.sections = previous;
      throw error;
    }
  }

  async deleteSection(sectionId: string): Promise<void> {
    this.refreshSeq += 1;
    const previousSections = this.sections;
    const previousContacts = this.contacts;
    this.sections = this.sections.filter((section) => section.id !== sectionId);
    this.contacts = Object.fromEntries(Object.entries(this.contacts).map(([id, contact]) => [
      id,
      contact.sectionId === sectionId ? { ...contact, sectionId: null, sectionOrder: 0 } : contact,
    ]));
    try {
      await invoke("delete_sidebar_section", { sectionId });
      void this.refresh();
    } catch (error) {
      this.sections = previousSections;
      this.contacts = previousContacts;
      throw error;
    }
  }

  async setSectionCollapsed(sectionId: string, collapsed: boolean): Promise<void> {
    this.refreshSeq += 1;
    const previous = this.sections;
    this.sections = this.sections.map((section) =>
      section.id === sectionId ? { ...section, collapsed } : section,
    );
    try {
      const ok = await invoke<boolean>("set_sidebar_section_collapsed", { sectionId, collapsed });
      if (!ok) throw new Error("The sidebar section no longer exists.");
      void this.refresh();
    } catch (error) {
      this.sections = previous;
      throw error;
    }
  }

  async moveBot(botId: string, groupId: SidebarGroupId, beforeBotId: string | null): Promise<void> {
    this.refreshSeq += 1;
    const previous = this.contacts[botId];
    const sectionId = sectionIdFromGroup(groupId);
    const next: SidebarContact = groupId === "hidden"
      ? { ...(previous ?? { pinned: false, sectionId: null, sectionOrder: 0 }), hidden: true }
      : groupId === "pinned"
        ? { ...(previous ?? { sectionId: null, sectionOrder: 0 }), pinned: true, hidden: false }
        : groupId === "agents"
          ? { pinned: false, hidden: false, sectionId: null, sectionOrder: 0 }
          : { pinned: false, hidden: false, sectionId, sectionOrder: previous?.sectionOrder ?? 0 };
    this.contacts = { ...this.contacts, [botId]: next };
    try {
      await invoke("move_bot_in_sidebar", { botId, groupId, beforeBotId });
      void this.refresh();
    } catch (error) {
      this.restoreContact(botId, previous);
      throw error;
    }
  }

  visibleBots<T extends { id: string }>(bots: T[]): T[] {
    return bots.filter((bot) => this.showHidden || !this.contacts[bot.id]?.hidden);
  }

  groupFor(botId: string, awaiting: ReadonlySet<string>): SidebarGroupId {
    const valid = new Set(this.sections.map((section) => section.id));
    // Imported lazily through the pure helper's precedence rules.
    return sidebarGroupForBot(this.contacts[botId], awaiting.has(botId), valid);
  }

  private restoreContact(botId: string, previous: SidebarContact | undefined): void {
    if (!previous) {
      const next = { ...this.contacts };
      delete next[botId];
      this.contacts = next;
      return;
    }
    this.contacts = { ...this.contacts, [botId]: previous };
  }
}

export const sidebarOrganization = new SidebarOrganization();
