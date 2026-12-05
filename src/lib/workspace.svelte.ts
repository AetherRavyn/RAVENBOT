// Selection-as-router workspace state (OpenBot pattern: "what's selected" IS
// the route). Every surface reads this module; components never own selection.
import { invoke } from "@tauri-apps/api/core";
import { announce } from "$lib/a11y";
import { t } from "$lib/i18n";
import { DEFAULT_AVATAR_STYLE } from "$lib/diceStyles";
import type { StatusInfo } from "$lib/types";

export type RailDest =
  | "home"
  | "inbox"
  | "tasks"
  | "agents"
  | "offices"
  | "projects"
  | "channels"
  | "connectors"
  | "routines"
  | "jobs";

// OpenBot layout-constants (WorkspaceShell / layout-constants.ts): the sidebar
// drags between 128–400px; below the 424px conversation minimum it auto-compact
// to an 88px icon strip.
/** Bounds of the sidebar drag. Exported so the frame's handle can declare the
 *  same value range it actually enforces, rather than a copy that drifts. */
export const SIDEBAR_MIN = 128;
export const SIDEBAR_MAX = 400;
const SIDEBAR_DEFAULT = 280;
const SIDEBAR_COMPACT = 88;
const CONVERSATION_MIN = 424;
export const RAIL_WIDTH = 64;
const SIDEBAR_STORE_KEY = "raven.sidebarWidth";

function loadStoredSidebarWidth(): number {
  if (typeof window === "undefined") return SIDEBAR_DEFAULT;
  const raw = Number(window.localStorage.getItem(SIDEBAR_STORE_KEY));
  return Number.isFinite(raw) && raw >= SIDEBAR_MIN && raw <= SIDEBAR_MAX ? raw : SIDEBAR_DEFAULT;
}

class Workspace {
  dest = $state<RailDest>("home");
  loading = $state(true);

  bots = $state<any[]>([]);
  chatrooms = $state<any[]>([]);
  selectedBotId = $state<string | null>(null);
  selectedRoomId = $state<string | null>(null);

  sidebarCollapsed = $state(false);
  /** User-dragged sidebar width (persisted); compact mode overrides it. */
  sidebarUserWidth = $state(loadStoredSidebarWidth());
  windowWidth = $state(typeof window !== "undefined" ? window.innerWidth : 1200);
  sidebarCompact = $derived(
    !this.sidebarCollapsed && this.windowWidth - RAIL_WIDTH - this.sidebarUserWidth < CONVERSATION_MIN,
  );
  sidebarWidth = $derived(this.sidebarCompact ? SIDEBAR_COMPACT : this.sidebarUserWidth);

  setSidebarWidth(px: number) {
    this.sidebarUserWidth = Math.min(SIDEBAR_MAX, Math.max(SIDEBAR_MIN, Math.round(px)));
  }

  commitSidebarWidth() {
    if (typeof window === "undefined") return;
    window.localStorage.setItem(SIDEBAR_STORE_KEY, String(this.sidebarUserWidth));
  }

  resetSidebarWidth() {
    this.setSidebarWidth(SIDEBAR_DEFAULT);
    this.commitSidebarWidth();
  }

  killSwitchActive = $state(false);
  showPalette = $state(false);
  showSettings = $state(false);
  settingsTab = $state("keys");
  settingsProvider = $state<string | null>(null);
  srMessage = $state("");
  private orderRevision = 0;

  selectedBot = $derived(this.bots.find((b: any) => b.id === this.selectedBotId));
  selectedRoom = $derived(this.chatrooms.find((r: any) => r.id === this.selectedRoomId));

  goto(dest: RailDest) {
    this.dest = dest;
  }

  selectBot(id: string) {
    this.selectedBotId = id;
    this.selectedRoomId = null;
    this.dest = "agents";
    announce(this.bots.find((b: any) => b.id === id)?.name || "");
  }

  selectRoom(id: string) {
    this.selectedRoomId = id;
    this.selectedBotId = null;
    this.dest = "offices";
    announce(this.chatrooms.find((r: any) => r.id === id)?.name || "");
  }

  newChat() {
    this.selectedBotId = null;
    this.selectedRoomId = null;
    this.dest = "home";
    announce("New Chat Home");
  }

  showAgents() {
    this.selectedBotId = null;
    this.selectedRoomId = null;
    this.dest = "agents";
    announce("Agents");
  }

  openSettings(tab = "keys", provider: string | null = null) {
    this.settingsTab = tab;
    this.settingsProvider = provider;
    this.showSettings = true;
  }

  togglePalette() {
    this.showPalette = !this.showPalette;
  }

  async createAndSend(text: string, botId?: string | null): Promise<boolean> {
    let target = this.bots.find((b: any) => b.id === botId) || this.bots[0];
    try {
      if (!target) {
        target = await invoke("create_bot", {
          name: "Raven Prime",
          description: "Primary Sovereign Fleet Assistant",
          avatarUrl: "/ravenicon.png",
          avatarStyle: DEFAULT_AVATAR_STYLE,
        });
        this.bots = [...this.bots, target];
      }
      const thread: any = await invoke("create_thread", {
        botId: target.id,
        title: text.slice(0, 35) + (text.length > 35 ? "..." : ""),
      });
      await invoke("send_message", { threadId: thread.id, content: text });
      this.selectBot(target.id);
      return true;
    } catch (e) {
      console.error("Home prompt dispatch error:", e);
      return false;
    }
  }

  /** Fork a thread (full thread when `upToMessageId` is null). Returns the new Thread. */
  async forkThread(threadId: string, upToMessageId: string | null = null) {
    return invoke<any>("fork_thread", { threadId, upToMessageId });
  }

  /** Export a thread as a JSON payload ({version, exported_at, thread, messages}). */
  async exportThread(threadId: string) {
    return invoke<any>("export_thread", { threadId });
  }

  async createAgent(name: string) {
    const bot = await invoke("create_bot", {
      name,
      description: "",
      avatarUrl: "/ravenicon.png",
      avatarStyle: DEFAULT_AVATAR_STYLE,
    });
    this.handleBotCreated(bot);
    return bot;
  }

  async init() {
    try {
      this.bots = await invoke("list_bots");
      try {
        this.chatrooms = await invoke("list_chatrooms");
      } catch {}
      const status = await invoke<StatusInfo>("get_status");
      this.killSwitchActive = status.kill_switch_active;
    } catch (e) {
      console.error("Failed to load data:", e);
      this.srMessage = t("sr.fleetLoadFailed");
    } finally {
      this.loading = false;
    }
  }

  async refreshBots() {
    try {
      this.bots = await invoke("list_bots");
    } catch (e) {
      console.error("Failed to reload bots:", e);
    }
  }

  async refreshChatrooms() {
    try {
      this.chatrooms = await invoke("list_chatrooms");
    } catch (e) {
      console.error("Failed to reload offices:", e);
    }
  }

  /** Apply a complete fleet order. `persist: false` is an optimistic preview
      for an atomic sidebar placement command; a newer move invalidates an older
      persistence failure so it cannot roll back the wrong order. */
  reorderBots(orderedIds: string[], persist = true) {
    const revision = ++this.orderRevision;
    const pos = new Map(orderedIds.map((id, i) => [id, i]));
    const order = (b: any) => pos.get(b.id) ?? Number.MAX_SAFE_INTEGER;
    const previous = this.bots;
    this.bots = [...this.bots].sort((a: any, b: any) => order(a) - order(b));
    if (!persist) return;
    invoke("reorder_bots", { orderedIds }).catch((e) => {
      console.error("Failed to reorder bots:", e);
      if (revision === this.orderRevision) this.bots = previous;
    });
  }

  handleBotCreated(bot: any) {
    this.bots = [...this.bots, bot];
    this.selectBot(bot.id);
    this.srMessage = t("sr.botCreated", { name: bot.name });
  }

  handleBotUpdated(updated: any) {
    this.bots = this.bots.map((b: any) => (b.id === updated.id ? updated : b));
    this.srMessage = t("sr.botUpdated", { name: updated.name });
  }

  handleBotDeleted(botId: string) {
    const bot = this.bots.find((b: any) => b.id === botId);
    this.bots = this.bots.filter((b: any) => b.id !== botId);
    if (this.selectedBotId === botId) {
      this.selectedBotId = this.bots.length > 0 ? this.bots[0].id : null;
    }
    this.srMessage = t("sr.botDeleted", { name: bot?.name || t("ui.fallbackAgent") });
  }

  handleRoomCreated(room: any) {
    this.chatrooms = [...this.chatrooms, room];
    this.selectRoom(room.id);
  }

  handleRoomUpdated(e: Event) {
    const updated = (e as CustomEvent).detail?.room;
    if (updated) {
      this.chatrooms = this.chatrooms.map((r: any) => (r.id === updated.id ? updated : r));
    }
  }

  handleRoomDeleted(e: Event) {
    const roomId = (e as CustomEvent).detail?.roomId;
    if (!roomId) return;
    this.chatrooms = this.chatrooms.filter((r: any) => r.id !== roomId);
    if (this.selectedRoomId === roomId) {
      if (this.chatrooms.length > 0) {
        this.selectRoom(this.chatrooms[0].id);
      } else {
        this.selectedRoomId = null;
        this.dest = "agents";
        if (this.bots.length > 0) this.selectedBotId = this.bots[0].id;
      }
    }
  }
}

export const workspace = new Workspace();
