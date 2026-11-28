<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { getDiceBearUrl, DEFAULT_AVATAR_STYLE } from "$lib/utils";
  import { openBotColourForName, openBotUrl, parseOpenBotStyle } from "$lib/openBotAvatar";
  import { notify } from "$lib/toast";
  import { fleetActivity } from "$lib/fleetActivity.svelte";
  import { sessionRole } from "$lib/sessionRole.svelte";
  import { sidebarOrganization } from "$lib/sidebarOrganization.svelte";
  import {
    canDropInGroup,
    customGroupId,
    orderForSidebarPlacement,
    sectionIdFromGroup,
    type BuiltInSidebarGroupId,
    type DropPosition,
    type SidebarGroupId,
    type SidebarSection,
  } from "$lib/sidebarGroups";
  import { attention, awaitingBots, awaitingCount } from "$lib/attention.svelte";
  import { t, type TranslationKey } from "$lib/i18n";
  import { cn } from "$lib/utils.js";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { Badge } from "$lib/components/ui/badge";
  import * as Dialog from "$lib/components/ui/dialog";
  import * as Avatar from "$lib/components/ui/avatar";
  import * as Tabs from "$lib/components/ui/tabs";
  import { Label } from "$lib/components/ui/label";
  import { Textarea } from "$lib/components/ui/textarea";
  import AvatarPicker from "$lib/components/AvatarPicker.svelte";
  import RavenAvatar from "$lib/components/RavenAvatar.svelte";
  import AgentTemplatePicker from "$lib/components/AgentTemplatePicker.svelte";
  import SidebarSectionDialog from "$lib/components/SidebarSectionDialog.svelte";
  import MoveAgentDialog from "$lib/components/MoveAgentDialog.svelte";
  import { agentTemplate, type AgentTemplate, type AgentTemplateId } from "$lib/agentTemplates";
  import { drafts, threadDraftKey } from "$lib/chat/drafts";
  import {
    Bot,
    Plus,
    Settings as SettingsIcon,
    Search,
    Clock,
    AlertCircle,
    Crown,
    Server,
    Pause,
    MoreVertical,
    Wrench,
    Trash2,
    Sliders,
    Sparkles,
    Check,
    Circle,
    Palette,
    UserCheck,
    Layers,
    Pin,
    MailOpen,
    Copy,
    Eye,
    EyeOff,
    TriangleAlert,
    ChevronDown,
    ChevronRight,
    FolderPlus,
    MoreHorizontal,
    ArrowUp,
    ArrowDown,
  } from "@lucide/svelte";

  interface Props {
    bots: any[];
    selectedBotId: string | null;
    onSelectBot: (id: string) => void;
    onBotCreated: (bot: any) => void;
    onBotUpdated: (bot: any) => void;
    onBotDeleted: (botId: string) => void;
    openSettings: () => void;
    onNewChat?: () => void;
    onReorder?: (orderedIds: string[], persist?: boolean) => void;
    onOpenSearch?: () => void;
  }

  let {
    bots = [],
    selectedBotId,
    onSelectBot,
    onBotCreated,
    onBotUpdated,
    onBotDeleted,
    openSettings,
    onNewChat,
    onReorder,
    onOpenSearch,
  }: Props = $props();

  let showCreateModal = $state(false);
  let createModalTab = $state("profile");
  let newBotName = $state("");
  let newBotDescription = $state("");
  let newBotAvatarUrl = $state<string | null>(null);
  // A new bot starts on the default face rather than a still one: the default
  // is the animated style, and an agent that has never done anything is still
  // an agent you should be able to tell apart at a glance.
  let newBotAvatarStyle = $state(DEFAULT_AVATAR_STYLE);
  let selectedTemplateId = $state<AgentTemplateId | null>(null);

  let searchQuery = $state("");
  let showOnlyWaiting = $state(false);
  let selectedBotForSettings = $state<any>(null);
  let showBotSettings = $state(false);
  let selectedBotForSkills = $state<any>(null);
  let showSkillManager = $state(false);
  let isCreating = $state(false);
  let activeActionMenuBotId = $state<string | null>(null);

  // ── Organization state: pinned / hidden / sections / unread ───────────
  const contacts = $derived(sidebarOrganization.contacts);
  const unread = $derived(sidebarOrganization.unread);
  const sections = $derived(sidebarOrganization.sections);
  const canOrganize = $derived(
    sessionRole.loaded && (sessionRole.role === "owner" || sessionRole.role === "operator"),
  );

  type SidebarGroup = {
    id: SidebarGroupId;
    label: TranslationKey | string;
    icon: any;
    bots: any[];
    collapsed: boolean;
    customId?: string;
  };
  type SidebarListItem =
    | { kind: "group"; group: SidebarGroup }
    | { kind: "bot"; bot: any; groupId: SidebarGroupId };

  const GROUP_STORE_KEY = "raven.sidebar.collapsedGroups";
  const EMPTY_GROUPS: Record<BuiltInSidebarGroupId, boolean> = {
    pinned: false,
    waiting: false,
    hidden: false,
    agents: false,
  };

  function loadCollapsedGroups(): Record<BuiltInSidebarGroupId, boolean> {
    if (typeof window === "undefined") return { ...EMPTY_GROUPS };
    try {
      const raw = JSON.parse(window.localStorage.getItem(GROUP_STORE_KEY) || "{}");
      return {
        pinned: Boolean(raw.pinned),
        waiting: Boolean(raw.waiting),
        hidden: Boolean(raw.hidden),
        agents: Boolean(raw.agents),
      };
    } catch {
      return { ...EMPTY_GROUPS };
    }
  }

  let collapsedGroups = $state<Record<BuiltInSidebarGroupId, boolean>>(loadCollapsedGroups());
  let sectionDialogOpen = $state(false);
  let editingSection = $state<SidebarSection | null>(null);
  let deletingSection = $state<SidebarSection | null>(null);
  let movingBot = $state<any>(null);
  let sectionActionId = $state<string | null>(null);
  let viewerExpandedGroups = $state<Set<SidebarGroupId>>(new Set());

  function groupLabel(group: SidebarGroup): string {
    return group.customId ? group.label : t(group.label as TranslationKey);
  }

  function toggleGroup(id: SidebarGroupId) {
    const sectionId = sectionIdFromGroup(id);
    if (sectionId) {
      const section = sections.find((item) => item.id === sectionId);
      if (!canOrganize) {
        const next = new Set(viewerExpandedGroups);
        if (next.has(id)) next.delete(id);
        else next.add(id);
        viewerExpandedGroups = next;
        return;
      }
      if (section) {
        void sidebarOrganization.setSectionCollapsed(sectionId, !section.collapsed).catch((error) => {
          notify(t("sidebar.sectionUpdateFailed", { error: String(error) }), "error");
        });
      }
      return;
    }
    const builtIn = id as BuiltInSidebarGroupId;
    const previous = collapsedGroups;
    collapsedGroups = { ...collapsedGroups, [builtIn]: !collapsedGroups[builtIn] };
    try {
      if (typeof window !== "undefined") {
        window.localStorage.setItem(GROUP_STORE_KEY, JSON.stringify(collapsedGroups));
      }
    } catch (error) {
      collapsedGroups = previous;
      notify(t("sidebar.collapseFailed", { error: String(error) }), "error");
    }
  }

  onMount(() => {
    void sidebarOrganization.start();
    return () => sidebarOrganization.stop();
  });

  async function togglePinned(botId: string) {
    if (!canOrganize) return;
    const next = !contacts[botId]?.pinned;
    try {
      await sidebarOrganization.setPinned(botId, next);
    } catch (error) {
      notify(t("sidebar.organizationFailed", { error: String(error) }), "error");
    }
  }

  async function toggleHidden(botId: string) {
    if (!canOrganize) return;
    const next = !contacts[botId]?.hidden;
    try {
      await sidebarOrganization.setHidden(botId, next);
    } catch (error) {
      notify(t("sidebar.organizationFailed", { error: String(error) }), "error");
    }
  }

  async function markRead(botId: string) {
    try {
      await sidebarOrganization.markRead(botId);
    } catch (error) {
      console.error("Failed to mark read:", error);
    }
  }

  async function duplicateBot(botId: string) {
    try {
      const copy = await invoke<any>("duplicate_bot", { botId });
      onBotCreated(copy);
      notify(t("sidebar.duplicated", { name: copy.name }), "success");
      await sidebarOrganization.refresh();
    } catch (e) {
      console.error("Failed to duplicate bot:", e);
    }
  }

  function selectBot(botId: string) {
    onSelectBot(botId);
    if (unread[botId] && canOrganize) markRead(botId);
  }

  // ── Cross-group drag ───────────────────────────────────────────────────
  let dragId = $state<string | null>(null);
  let dragOverId = $state<string | null>(null);
  let dragOverGroupId = $state<SidebarGroupId | null>(null);
  let dropPosition = $state<DropPosition>("end");
  let movingBotId = $state<string | null>(null);
  const canDrag = $derived(canOrganize && !searchQuery.trim() && !showOnlyWaiting);

  function endDrag() {
    dragId = null;
    dragOverId = null;
    dragOverGroupId = null;
    dropPosition = "end";
  }

  function dropAllowed(groupId: SidebarGroupId): boolean {
    if (!dragId) return false;
    const sourceGroup = sidebarOrganization.groupFor(dragId, awaitingIds);
    return canDropInGroup(groupId, sourceGroup, awaitingIds.has(dragId));
  }

  async function placeBot(
    botId: string,
    targetGroupId: SidebarGroupId,
    targetBotId: string | null,
    position: DropPosition,
  ) {
    if (!canOrganize || movingBotId) return;
    const sourceGroupId = sidebarOrganization.groupFor(botId, awaitingIds);
    if (botId === targetBotId || !canDropInGroup(targetGroupId, sourceGroupId, awaitingIds.has(botId))) {
      if (!canDropInGroup(targetGroupId, sourceGroupId, awaitingIds.has(botId))) {
        notify(t("sidebar.waitingMoveHint"), "info");
      }
      return;
    }
    const targetGroup = groupedFleet.find((group) => group.id === targetGroupId);
    const members = (targetGroup?.bots.map((bot) => bot.id as string) ?? [])
      .filter((id) => id !== botId);
    let beforeBotId: string | null = null;
    if (targetBotId) {
      const index = members.indexOf(targetBotId);
      if (index >= 0) {
        beforeBotId = position === "before" ? targetBotId : (members[index + 1] ?? null);
      }
    }
    const allIds = bots.map((bot) => bot.id as string);
    const customTarget = targetGroupId.startsWith("custom:");
    const ordered = customTarget
      ? null
      : orderForSidebarPlacement(allIds, botId, beforeBotId);
    movingBotId = botId;
    if (ordered) onReorder?.(ordered, false);
    try {
      await sidebarOrganization.moveBot(botId, targetGroupId, beforeBotId);
    } catch (error) {
      if (ordered) onReorder?.(allIds, false);
      notify(t("sidebar.moveFailed", { error: String(error) }), "error");
    } finally {
      movingBotId = null;
      endDrag();
    }
  }

  function commitDrop(targetGroupId: SidebarGroupId, targetBotId: string | null, position: DropPosition) {
    if (!dragId) return;
    void placeBot(dragId, targetGroupId, targetBotId, position);
  }

  async function moveFromDialog(groupId: SidebarGroupId) {
    if (!movingBot) return;
    const botId = movingBot.id as string;
    movingBot = null;
    await placeBot(botId, groupId, null, "end");
  }

  function groupPosition(botId: string): { groupId: SidebarGroupId; index: number; count: number } {
    const groupId = sidebarOrganization.groupFor(botId, awaitingIds);
    const members = groupedFleet.find((group) => group.id === groupId)?.bots ?? [];
    return { groupId, index: members.findIndex((bot) => bot.id === botId), count: members.length };
  }

  function canReorderBot(botId: string, direction: -1 | 1): boolean {
    if (!canDrag) return false;
    const { groupId, index, count } = groupPosition(botId);
    return groupId !== "waiting" && index >= 0 && index + direction >= 0 && index + direction < count;
  }

  function moveBotBy(botId: string, direction: -1 | 1) {
    if (!canReorderBot(botId, direction)) return;
    const { groupId, index } = groupPosition(botId);
    const members = groupedFleet.find((group) => group.id === groupId)?.bots ?? [];
    const target = members[index + direction];
    if (!target) return;
    void placeBot(botId, groupId, target.id, direction === -1 ? "before" : "after");
  }

  let awaitingIds = $derived(awaitingBots(attention.items));
  let awaitingTotal = $derived(awaitingCount(attention.items));

  // When the last parked gate is answered, the toggle disappears. Leaving the
  // filter armed would show an empty fleet with no visible way to turn it off.
  $effect(() => {
    if (awaitingTotal === 0 && showOnlyWaiting) showOnlyWaiting = false;
  });

  let filteredBots = $derived.by(() => {
    const query = searchQuery.trim().toLowerCase();
    return bots.filter((bot) => {
      const matchesSearch = !query ||
        bot.name.toLowerCase().includes(query) ||
        (bot.description && bot.description.toLowerCase().includes(query));
      // The filter must use the live attention store, not the persisted
      // bot.status column: after a reload a parked run can be `idle` in the
      // database while its approval card is still open.
      const matchesFilter = !showOnlyWaiting || awaitingIds.has(bot.id);
      const matchesHidden = sidebarOrganization.showHidden || !contacts[bot.id]?.hidden;
      return matchesSearch && matchesFilter && matchesHidden;
    });
  });

  /**
   * Groups stay disjoint: Hidden > Pinned > Waiting > custom > Agents. Custom
   * membership is remembered under pin/wait overlays. Empty custom sections
   * remain visible, and built-in drop targets appear while dragging.
   */
  let groupedFleet = $derived.by<SidebarGroup[]>(() => {
    const buckets: Record<string, any[]> = {};
    for (const bot of filteredBots) {
      const groupId = sidebarOrganization.groupFor(bot.id, awaitingIds);
      (buckets[groupId] ??= []).push(bot);
    }
    for (const section of sections) {
      const id = customGroupId(section.id);
      buckets[id] ??= [];
      buckets[id].sort((a, b) =>
        (contacts[a.id]?.sectionOrder ?? 0) - (contacts[b.id]?.sectionOrder ?? 0),
      );
    }
    const definitions: Array<{
      id: SidebarGroupId;
      label: TranslationKey | string;
      icon: any;
      customId?: string;
      collapsed: boolean;
    }> = [
      { id: "pinned", label: "sidebar.groupPinned", icon: Pin, collapsed: collapsedGroups.pinned },
      { id: "waiting", label: "sidebar.groupWaiting", icon: AlertCircle, collapsed: collapsedGroups.waiting },
      ...sections.map((section) => ({
        id: customGroupId(section.id),
        label: section.name,
        icon: Layers,
        customId: section.id,
        collapsed: section.collapsed,
      })),
      { id: "hidden", label: "sidebar.groupHidden", icon: EyeOff, collapsed: collapsedGroups.hidden },
      { id: "agents", label: "sidebar.groupAgents", icon: Bot, collapsed: collapsedGroups.agents },
    ];
    return definitions
      .filter((definition) =>
        Boolean(definition.customId) || (buckets[definition.id]?.length ?? 0) > 0 || Boolean(dragId),
      )
      .map((definition) => ({
        ...definition,
        bots: buckets[definition.id] ?? [],
        collapsed:
          definition.collapsed &&
          !searchQuery.trim() &&
          !(!canOrganize && viewerExpandedGroups.has(definition.id)),
      }));
  });

  let sidebarItems = $derived.by<SidebarListItem[]>(() =>
    groupedFleet.flatMap((group) => [
      { kind: "group" as const, group },
      ...(group.collapsed
        ? []
        : group.bots.map((bot) => ({ kind: "bot" as const, bot, groupId: group.id }))),
    ]),
  );

  function applyAgentTemplate(template: AgentTemplate) {
    selectedTemplateId = template.id;
    newBotName = t(template.nameKey);
    newBotDescription = t(template.descriptionKey);
  }

  let effectiveAvatarUrl = $derived(
    newBotAvatarUrl ||
      (parseOpenBotStyle(newBotAvatarStyle)
        ? openBotUrl(parseOpenBotStyle(newBotAvatarStyle)!, openBotColourForName(newBotName || "Agent"))
        : getDiceBearUrl(newBotName || "Agent", newBotAvatarStyle))
  );

  async function createBot() {
    if (!newBotName.trim()) return;
    isCreating = true;
    try {
      const template = agentTemplate(selectedTemplateId);
      const bot = await invoke<any>("create_bot", {
        name: newBotName,
        description: newBotDescription,
        avatarUrl: newBotAvatarUrl || effectiveAvatarUrl,
        avatarStyle: newBotAvatarStyle,
        specialty: template ? t(template.nameKey) : undefined,
        prompt: template?.prompt,
        skills: template ? [...template.skills] : undefined,
      });
      if (template) {
        // The task thread is opened on the new agent; the draft makes the first
        // prompt visible for review instead of sending it automatically.
        drafts.saveNow(threadDraftKey(bot.id, null), t(template.firstPromptKey));
      }
      onBotCreated(bot);
      void sidebarOrganization.refresh();
      showCreateModal = false;
      newBotName = "";
      newBotDescription = "";
      newBotAvatarUrl = null;
      newBotAvatarStyle = DEFAULT_AVATAR_STYLE;
      selectedTemplateId = null;
      createModalTab = "profile";
    } catch (e) {
      console.error("Failed to create bot:", e);
    } finally {
      isCreating = false;
    }
  }

  async function saveSection(name: string) {
    try {
      if (editingSection) {
        await sidebarOrganization.renameSection(editingSection.id, name);
        notify(t("sidebar.sectionRenamed"), "success");
      } else {
        await sidebarOrganization.createSection(name);
        notify(t("sidebar.sectionCreated"), "success");
      }
      sectionDialogOpen = false;
      editingSection = null;
    } catch (error) {
      notify(t("sidebar.sectionUpdateFailed", { error: String(error) }), "error");
      throw error;
    }
  }

  async function confirmDeleteSection() {
    if (!deletingSection) return;
    const name = deletingSection.name;
    try {
      await sidebarOrganization.deleteSection(deletingSection.id);
      deletingSection = null;
      notify(t("sidebar.sectionDeleted", { name }), "success");
    } catch (error) {
      notify(t("sidebar.sectionUpdateFailed", { error: String(error) }), "error");
    }
  }

  function getStatusTheme(status: string) {
    switch (status) {
      case "idle":
        return { bg: "bg-[var(--status-idle)]", text: "text-[var(--text-muted)]", label: t("sidebar.idle") };
      case "thinking":
        return { bg: "bg-[var(--status-thinking)]", text: "text-[var(--status-thinking)]", label: t("sidebar.thinking") };
      case "running_tool":
        return { bg: "bg-[var(--status-running)]", text: "text-[var(--status-running)]", label: t("sidebar.runningTool") };
      case "waiting_on_user":
        return { bg: "bg-[var(--status-waiting)]", text: "text-[var(--status-waiting)]", label: t("sidebar.waitingOnYou") };
      case "paused":
        return { bg: "bg-[var(--status-paused)]", text: "text-[var(--status-paused)]", label: t("sidebar.paused") };
      default:
        return { bg: "bg-[var(--status-idle)]", text: "text-[var(--text-muted)]", label: status };
    }
  }
</script>

<svelte:window onclick={() => { activeActionMenuBotId = null; sectionActionId = null; }} />

<div class="flex flex-col h-full overflow-hidden select-none">
  <!-- New Chat Action Button (Grok Signature) -->
  <div class="p-3 pb-1.5">
    <button
      type="button"
      class="btn-brand w-full flex items-center justify-between px-3.5 py-2.5 text-xs group"
      onclick={() => {
        if (onNewChat) onNewChat();
        else onSelectBot("");
      }}
    >
      <div class="flex items-center gap-2">
        <Plus class="size-4 group-hover:rotate-90 transition-transform duration-300" />
        <span>{t("sidebar.newChat")}</span>
      </div>
      <span class="text-[11px] font-mono text-[var(--text-on-light)]/60 bg-[var(--text-on-light)]/10 px-1.5 py-0.5 rounded">⌘N</span>
    </button>
  </div>

  <!-- Section Header: FLEET AGENTS + Actions -->
  <div class="px-3 pt-2 pb-1.5 flex items-center justify-between">
    <div class="flex items-center gap-2">
      <span class="font-semibold text-[11px] tracking-wider uppercase text-[var(--text-muted)] font-mono">{t("sidebar.fleetAgents")}</span>
      <span class="bg-[var(--surface-2)] text-[var(--text-muted)] text-[11px] font-mono font-medium px-1.5 py-0.5 rounded border border-[var(--hairline)]">
        {bots.length}
      </span>
    </div>

    <div class="flex items-center gap-1">
      <button
        type="button"
        class="icon-btn size-7 border border-[var(--hairline)] bg-[var(--surface-2)]"
        aria-label={t("sidebar.createTip")}
        onclick={() => {
          showCreateModal = true;
          createModalTab = "profile";
          selectedTemplateId = null;
        }}
        title={t("sidebar.createTip")}
      >
        <Plus class="size-3.5" />
      </button>
      <button
        type="button"
        class="icon-btn size-7 border border-[var(--hairline)] bg-[var(--surface-2)]"
        aria-label={t("sidebar.newSection")}
        title={sections.length >= 20 ? t("sidebar.sectionLimit", { max: "20" }) : t("sidebar.newSection")}
        disabled={!canOrganize || sections.length >= 20}
        onclick={() => {
          editingSection = null;
          sectionDialogOpen = true;
        }}
      >
        <FolderPlus class="size-3.5" />
      </button>
      <button
        type="button"
        class="icon-btn size-7 border border-[var(--hairline)] bg-[var(--surface-2)] {sidebarOrganization.showHidden ? 'text-[var(--brand-text)] border-[var(--brand)]' : ''}"
        aria-label={sidebarOrganization.showHidden ? t("sidebar.hideHiddenTip") : t("sidebar.showHiddenTip")}
        aria-pressed={sidebarOrganization.showHidden}
        onclick={() => (sidebarOrganization.showHidden = !sidebarOrganization.showHidden)}
        title={sidebarOrganization.showHidden ? t("sidebar.hideHiddenTip") : t("sidebar.showHiddenTip")}
      >
        {#if sidebarOrganization.showHidden}<Eye class="size-3.5" />{:else}<EyeOff class="size-3.5" />{/if}
      </button>
      <button
        type="button"
        class="icon-btn size-7 border border-[var(--hairline)] bg-[var(--surface-2)]"
        aria-label={t("sidebar.settings")}
        onclick={openSettings}
        title={t("sidebar.settings")}
      >
        <SettingsIcon class="size-3.5" />
      </button>
    </div>
  </div>

  <!-- Search & Filter Controls -->
  <div class="px-3 py-1 space-y-1.5">
    <div class="flex items-center gap-1.5">
      <div class="relative min-w-0 flex-1 group/search">
        <Search class="size-3.5 absolute left-3 top-1/2 -translate-y-1/2 text-[var(--text-muted)] pointer-events-none transition-colors group-focus-within/search:text-[var(--text-secondary)]" />
        <input
          type="text"
          placeholder={t("sidebar.search")}
          aria-label={t("sidebar.search")}
          bind:value={searchQuery}
          class="w-full h-8 pl-8 pr-3 bg-[var(--surface-2)] border border-[var(--hairline)] rounded-md text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none focus:border-[var(--brand)] focus:ring-2 focus:ring-[var(--brand)]/25 transition-all font-sans"
        />
      </div>
      {#if onOpenSearch}
        <button
          type="button"
          class="icon-btn size-8 shrink-0 border border-[var(--hairline)] bg-[var(--surface-2)]"
          aria-label={`${t("palette.searchAll")} (⌘K)`}
          title={`${t("palette.searchAll")} (⌘K)`}
          onclick={onOpenSearch}
        >
          <Search class="size-3.5" />
        </button>
      {/if}
    </div>

    <!-- Waiting on me filter toggle -->
    {#if awaitingTotal > 0}
      <button
        type="button"
        class="flex items-center gap-2 text-xs text-[var(--text-tertiary)] hover:text-[var(--text-primary)] px-1 py-1 transition-colors cursor-pointer"
        aria-pressed={showOnlyWaiting}
        onclick={() => (showOnlyWaiting = !showOnlyWaiting)}
      >
        <div class="size-3.5 rounded-full border border-[var(--hairline-strong)] flex items-center justify-center {showOnlyWaiting ? 'border-danger bg-danger/20' : ''}">
          {#if showOnlyWaiting}
            <div class="size-1.5 rounded-full bg-danger"></div>
          {/if}
        </div>
        <span class="text-[11px] font-medium {showOnlyWaiting ? 'text-danger' : 'text-[var(--text-muted)]'}">
          {t("sidebar.filterWaiting")}
        </span>
        <span class="rounded-full border border-[var(--hairline)] bg-[var(--surface-2)] px-1.5 py-px font-mono text-[11px] text-[var(--text-tertiary)]">
          {awaitingTotal}
        </span>
      </button>
    {/if}
  </div>

  <!-- Agent Card List -->
  <div class="flex-1 overflow-y-auto px-3 py-1.5 space-y-1.5">
    {#each sidebarItems as item (item.kind === "group" ? `group:${item.group.id}` : item.bot.id)}
      {#if item.kind === "group"}
        {@const group = item.group}
        {@const GroupIcon = group.icon}
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div
          class="group/heading relative mt-2 flex items-center rounded-md first:mt-0 {dragOverGroupId === group.id && !dragOverId ? 'bg-[var(--brand-soft)] ring-1 ring-[var(--brand)]/40' : ''}"
          data-group-id={group.id}
          ondragover={(event) => {
            if (!canDrag || !dropAllowed(group.id)) return;
            event.preventDefault();
            if (event.dataTransfer) event.dataTransfer.dropEffect = "move";
            dragOverGroupId = group.id;
            dragOverId = null;
            dropPosition = "end";
          }}
          ondragleave={(event) => {
            if (!(event.currentTarget as HTMLElement).contains(event.relatedTarget as Node)) {
              if (dragOverGroupId === group.id) dragOverGroupId = null;
            }
          }}
          ondrop={(event) => {
            event.preventDefault();
            commitDrop(group.id, null, "end");
            endDrag();
          }}
        >
          <button
            type="button"
            class="flex min-w-0 flex-1 items-center gap-1.5 rounded-md px-1 py-1 text-left text-[var(--text-muted)] hover:bg-[var(--surface-1)] hover:text-[var(--text-secondary)] cursor-pointer"
            aria-expanded={!group.collapsed}
            aria-label={`${groupLabel(group)} · ${group.bots.length}`}
            onclick={() => toggleGroup(group.id)}
          >
            {#if group.collapsed}
              <ChevronRight class="size-3 shrink-0" />
            {:else}
              <ChevronDown class="size-3 shrink-0" />
            {/if}
            <GroupIcon class="size-3 shrink-0" />
            <span class="truncate text-[11px] font-bold uppercase tracking-wider">{groupLabel(group)}</span>
            <span class="ml-auto rounded-full border border-[var(--hairline)] bg-[var(--surface-2)] px-1.5 py-px font-mono text-[11px]">
              {group.bots.length}
            </span>
          </button>
          {#if group.customId && canOrganize}
            <button
              type="button"
              class="flex size-6 shrink-0 items-center justify-center rounded-md text-[var(--text-muted)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] cursor-pointer"
              aria-label={t("sidebar.sectionOptions", { name: groupLabel(group) })}
              aria-haspopup="true"
              aria-expanded={sectionActionId === group.customId}
              onclick={(event) => {
                event.stopPropagation();
                sectionActionId = sectionActionId === group.customId ? null : group.customId!;
              }}
            >
              <MoreHorizontal class="size-3.5" />
            </button>
          {/if}
          {#if group.customId && sectionActionId === group.customId}
            <div class="absolute right-0 top-7 z-40 w-40 rounded-xl border border-[var(--hairline-strong)] bg-[var(--surface-1)] p-1 shadow-xl">
              <button type="button" class="w-full rounded-md px-2.5 py-1.5 text-left text-xs text-[var(--text-secondary)] hover:bg-[var(--surface-3)] cursor-pointer" onclick={() => { editingSection = sections.find((section) => section.id === group.customId) ?? null; sectionDialogOpen = true; sectionActionId = null; }}>
                {t("sidebar.renameSection")}
              </button>
              <button type="button" class="w-full rounded-md px-2.5 py-1.5 text-left text-xs text-[var(--danger-text)] hover:bg-[var(--danger-soft)] cursor-pointer" onclick={() => { deletingSection = sections.find((section) => section.id === group.customId) ?? null; sectionActionId = null; }}>
                {t("sidebar.deleteSection")}
              </button>
            </div>
          {/if}
          {#if dragOverGroupId === group.id && !dragOverId}
            <span class="pointer-events-none absolute -bottom-1 left-1 right-1 h-0.5 rounded-full bg-[var(--brand)]"></span>
            <span class="pointer-events-none absolute right-1 top-1 text-[11px] font-semibold text-[var(--brand-text)]">{t("sidebar.dropHere")}</span>
          {/if}
        </div>
      {:else}
      {@const bot = item.bot}
      {@const isSelected = selectedBotId === bot.id}
      {@const statusTheme = getStatusTheme(bot.status)}
      {@const awaiting = awaitingIds.has(bot.id)}
      {@const activity = awaiting ? "attention" : fleetActivity.get(bot.id)}
      <!-- Pointer drag is mirrored by the keyboard-accessible Move to section dialog. -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="relative group/item"
        data-bot-id={bot.id}
        draggable={canDrag && movingBotId !== bot.id}
        ondragstart={(e) => {
          if (!canDrag) {
            e.preventDefault();
            return;
          }
          dragId = bot.id;
          if (e.dataTransfer) {
            e.dataTransfer.effectAllowed = "move";
            e.dataTransfer.setData("text/plain", bot.id);
          }
        }}
        ondragover={(e) => {
          if (!canDrag || !dropAllowed(item.groupId)) return;
          e.preventDefault();
          if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
          const bounds = e.currentTarget.getBoundingClientRect();
          dropPosition = e.clientY < bounds.top + bounds.height / 2 ? "before" : "after";
          dragOverGroupId = item.groupId;
          if (dragId !== bot.id) dragOverId = bot.id;
        }}
        ondragleave={() => {
          if (dragOverId === bot.id) dragOverId = null;
        }}
        ondrop={(e) => {
          e.preventDefault();
          commitDrop(item.groupId, bot.id, dropPosition);
          endDrag();
        }}
        ondragend={endDrag}
        class:opacity-40={dragId === bot.id}
      >
        {#if dragOverId === bot.id && dragId !== bot.id}
          <span class="absolute {dropPosition === 'after' ? '-bottom-1' : '-top-1'} left-2 right-2 h-0.5 rounded-full bg-[var(--brand)] z-10" aria-hidden="true"></span>
        {/if}
        {#if isSelected}
          <span class="absolute left-0 top-1/2 -translate-y-1/2 h-6 w-[3px] rounded-full bg-[var(--rail-selected)] z-10"></span>
        {/if}
        <button
          type="button"
          class={cn(
            "w-full text-left px-2.5 py-2 min-h-[54px] rounded-xl flex items-center gap-3 cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--brand)]/60",
            isSelected
              ? "bg-[var(--surface-1)] text-[var(--text-primary)]"
              : "bg-transparent hover:bg-[var(--surface-1)] text-[var(--text-secondary)]"
          )}
          style="transition-duration: var(--duration-hover)"
          aria-current={isSelected ? "true" : undefined}
          onclick={() => selectBot(bot.id)}
        >
          <!-- Avatar: a generated face that changes with what the agent is doing -->
          <div class="relative size-9 shrink-0">
            <RavenAvatar
              name={bot.name}
              mood={fleetActivity.mood(bot.id)}
              imageUrl={bot.avatar_url}
               style={bot.avatar_style}
              decorative
              class="size-9 rounded-lg"
            />

            <!-- Status Badge — live fleet activity overrides stored status -->
            {#if activity === "working"}
              <div
                class="absolute -bottom-1.5 -right-1.5 flex items-center justify-center h-3.5 px-1 rounded-full bg-[var(--surface-3)] ring-2 ring-[var(--surface-1)] text-[var(--brand)]"
                aria-hidden="true"
              >
                <span class="typing-dot"></span><span class="typing-dot"></span><span class="typing-dot"></span>
              </div>
            {:else if activity === "attention"}
              <div
                class="absolute -bottom-1.5 -right-1.5 size-4 rounded-full flex items-center justify-center bg-[var(--surface-3)] ring-2 ring-[var(--surface-1)] animate-pulse"
                aria-hidden="true"
              >
                <TriangleAlert class="size-[9px] text-[var(--warning-text)]" strokeWidth={2.5} />
              </div>
            {:else}
              <div
                class={cn(
                  "absolute -bottom-0.5 -right-0.5 size-2.5 rounded-full ring-2 ring-[var(--surface-1)]",
                  activity === "responded"
                    ? "bg-[var(--success-text)]"
                    : statusTheme.bg
                )}
              ></div>
            {/if}
          </div>

          <!-- Name & Status -->
          <div class="flex-1 min-w-0">
            <div class="flex items-center justify-between gap-1.5">
              <span class="flex items-center gap-1.5 min-w-0">
                <span class="font-semibold text-[13px] text-[var(--text-primary)] truncate">{bot.name}</span>
                {#if bot.specialty}
                  <span class="text-[11px] px-1.5 py-px rounded shrink-0 bg-[var(--surface-3)] text-[var(--text-muted)] truncate max-w-[96px]">{bot.specialty}</span>
                {/if}
              </span>
              <span class="flex items-center gap-1 shrink-0">
                {#if contacts[bot.id]?.pinned}
                  <Pin class="size-3 text-[var(--brand-text)]" />
                {/if}
                {#if bot.is_orchestrator}
                  <Crown class="size-3 text-warning" />
                {/if}
                {#if (unread[bot.id] ?? 0) > 0}
                  <span
                    class="min-w-4 h-4 px-1 rounded-full bg-[var(--brand)] text-[var(--text-on-light)] text-[11px] font-semibold flex items-center justify-center"
                    title={t("sidebar.unread", { n: unread[bot.id] })}
                  >
                    {(unread[bot.id] ?? 0) > 99 ? "99+" : unread[bot.id]}
                  </span>
                {/if}
              </span>
            </div>
            <span class="text-[13px] truncate block mt-px {activity === 'attention' ? 'text-[var(--warning-text)]' : activity === 'working' ? 'text-[var(--brand-text)]' : 'text-[var(--text-muted)]'}">
              {activity === "working"
                ? t("fleet.working")
                : activity === "attention"
                  ? t("fleet.attention")
                  : activity === "responded"
                    ? t("fleet.replied")
                    : statusTheme.label}
            </span>
          </div>
        </button>

        <!-- Quick Action Menu Trigger -->
        <button
          type="button"
          class="absolute right-2 top-2 size-6 rounded-md bg-[var(--surface-2)] text-[var(--text-tertiary)] hover:text-[var(--text-primary)] opacity-0 group-hover/item:opacity-100 transition-opacity flex items-center justify-center border border-[var(--hairline)] cursor-pointer"
          aria-label={t("sidebar.agentOptions")}
          aria-haspopup="true"
          aria-expanded={activeActionMenuBotId === bot.id}
          onclick={(e) => {
            e.stopPropagation();
            activeActionMenuBotId = activeActionMenuBotId === bot.id ? null : bot.id;
          }}
          title={t("sidebar.agentOptions")}
        >
          <MoreVertical class="size-3.5" />
        </button>

        <!-- Popover Action Menu -->
        {#if activeActionMenuBotId === bot.id}
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            class="absolute right-2 top-8 z-40 w-40 bg-[var(--surface-1)] border border-[var(--hairline-strong)] rounded-xl shadow-xl p-1 space-y-0.5 animate-in fade-in zoom-in-95 text-xs"
            onclick={(e) => e.stopPropagation()}
          >
            <button
              type="button"
              class="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[var(--text-secondary)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] text-left transition-colors cursor-pointer"
              onclick={() => {
                selectedBotForSettings = bot;
                showBotSettings = true;
                activeActionMenuBotId = null;
              }}
            >
              <Sliders class="size-3.5 text-[var(--text-tertiary)]" />
              {t("sidebar.settings")}
            </button>
            <button
              type="button"
              class="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[var(--text-secondary)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] text-left transition-colors cursor-pointer"
              onclick={() => {
                selectedBotForSkills = bot;
                showSkillManager = true;
                activeActionMenuBotId = null;
              }}
            >
              <Wrench class="size-3.5 text-[var(--text-tertiary)]" />
              {t("sidebar.skills")}
            </button>
            <button
              type="button"
              class="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[var(--brand-text)] hover:bg-[var(--brand-soft)] text-left transition-colors cursor-pointer"
              onclick={() => {
                onSelectBot(bot.id);
                window.dispatchEvent(new CustomEvent("open-connectors"));
                activeActionMenuBotId = null;
              }}
            >
              <Layers class="size-3.5 text-[var(--brand-text)]" />
              {t("sidebar.connectorsHub")}
            </button>
            <button
              type="button"
              class="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[var(--brand-text)] hover:bg-[var(--brand-soft)] text-left transition-colors cursor-pointer"
              onclick={() => {
                onSelectBot(bot.id);
                window.dispatchEvent(new CustomEvent("open-connectors", { detail: { botId: bot.id } }));
                activeActionMenuBotId = null;
              }}
            >
              <Server class="size-3.5 text-[var(--brand-text)]" />
              {t("sidebar.mcpTools")}
            </button>
            <button
              type="button"
              class="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[var(--text-secondary)] hover:bg-[var(--surface-3)] text-left transition-colors cursor-pointer disabled:opacity-50"
              disabled={!canReorderBot(bot.id, -1)}
              onclick={() => {
                moveBotBy(bot.id, -1);
                activeActionMenuBotId = null;
              }}
            >
              <ArrowUp class="size-3.5 text-[var(--text-tertiary)]" />
              {t("sidebar.moveEarlier")}
            </button>
            <button
              type="button"
              class="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[var(--text-secondary)] hover:bg-[var(--surface-3)] text-left transition-colors cursor-pointer disabled:opacity-50"
              disabled={!canReorderBot(bot.id, 1)}
              onclick={() => {
                moveBotBy(bot.id, 1);
                activeActionMenuBotId = null;
              }}
            >
              <ArrowDown class="size-3.5 text-[var(--text-tertiary)]" />
              {t("sidebar.moveLater")}
            </button>
            <button
              type="button"
              class="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[var(--brand-text)] hover:bg-[var(--brand-soft)] text-left transition-colors cursor-pointer disabled:opacity-50"
              disabled={!canOrganize}
              onclick={() => {
                movingBot = bot;
                activeActionMenuBotId = null;
              }}
            >
              <FolderPlus class="size-3.5 text-[var(--brand-text)]" />
              {t("sidebar.moveToSection")}
            </button>
            <button
              type="button"
              class="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[var(--text-secondary)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] text-left transition-colors cursor-pointer disabled:opacity-50"
              disabled={!canOrganize}
              onclick={() => {
                togglePinned(bot.id);
                activeActionMenuBotId = null;
              }}
            >
              <Pin class="size-3.5 text-[var(--brand-text)]" />
              {contacts[bot.id]?.pinned ? t("sidebar.unpin") : t("sidebar.pin")}
            </button>
            <button
              type="button"
              class="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[var(--text-secondary)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] text-left transition-colors cursor-pointer disabled:opacity-50"
              disabled={!canOrganize}
              onclick={() => {
                markRead(bot.id);
                activeActionMenuBotId = null;
              }}
            >
              <MailOpen class="size-3.5 text-[var(--text-tertiary)]" />
              {t("sidebar.markRead")}
            </button>
            <button
              type="button"
              class="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[var(--text-secondary)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] text-left transition-colors cursor-pointer"
              onclick={() => {
                duplicateBot(bot.id);
                activeActionMenuBotId = null;
              }}
            >
              <Copy class="size-3.5 text-[var(--text-tertiary)]" />
              {t("sidebar.duplicate")}
            </button>
            <button
              type="button"
              class="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[var(--text-secondary)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)] text-left transition-colors cursor-pointer disabled:opacity-50"
              disabled={!canOrganize}
              onclick={() => {
                toggleHidden(bot.id);
                activeActionMenuBotId = null;
              }}
            >
              {#if contacts[bot.id]?.hidden}
                <Eye class="size-3.5 text-[var(--text-tertiary)]" />
                {t("sidebar.unhide")}
              {:else}
                <EyeOff class="size-3.5 text-[var(--text-tertiary)]" />
                {t("sidebar.hide")}
              {/if}
            </button>
            <button
              type="button"
              class="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-xl text-danger hover:bg-danger/10 text-left transition-colors cursor-pointer"
              onclick={() => {
                activeActionMenuBotId = null;
                selectedBotForSettings = bot;
                showBotSettings = true;
              }}
            >
              <Trash2 class="size-3.5" />
              {t("sidebar.remove")}
            </button>
          </div>
        {/if}
      </div>
      {/if}
    {:else}
      <div class="py-12 px-3 text-center text-[var(--text-muted)]">
        <Bot class="size-8 mx-auto mb-2 opacity-30 text-[var(--text-tertiary)]" />
        <p class="text-xs">{t("sidebar.noBots")}</p>
      </div>
    {/each}
  </div>

  <!-- Bottom Pause Fleet Bar -->
  <div class="p-3 border-t border-[var(--hairline)] bg-[var(--surface-0)]">
    <button
      type="button"
      class="w-full bg-[var(--surface-2)] border border-[var(--hairline)] hover:border-[var(--hairline-strong)] hover:bg-[var(--surface-3)] rounded-md py-2 px-3 flex items-center justify-between text-xs text-[var(--text-secondary)] transition-colors font-medium cursor-pointer"
      onclick={() => invoke("pause_all")}
    >
      <div class="flex items-center gap-2">
        <Pause class="size-3.5 fill-current text-[var(--text-tertiary)]" />
        <span>{t("sidebar.pauseAll")}</span>
      </div>
      <!--
        A keyboard-shortcut chip, not a badge.

        It sat on `--surface-3`, which is the *hover* surface, and at 10px
        `--text-muted` on it measured 3.89:1 — under the 4.5:1 WCAG AA asks of
        text this size. Moving it to `--surface-2` (OpenBot's raised/selected
        row) and stepping the text up to tertiary fixes it without making the
        ramp brighter everywhere.
      -->
      <span class="font-mono text-[11px] text-[var(--text-tertiary)] bg-[var(--surface-2)] px-1.5 py-0.5 rounded">⌘P</span>
    </button>
  </div>
</div>

<!-- Create Bot Dialog (Clean, Responsive 2-Tab Design with Fixed Footer) -->
<Dialog.Root open={showCreateModal} onOpenChange={(o) => (!o && (showCreateModal = false))}>
  <Dialog.Content class="sm:max-w-xl max-h-[85vh] flex flex-col bg-[var(--surface-1)] border border-[var(--hairline-strong)] shadow-[var(--shadow-xl)] rounded-xl p-0 overflow-hidden">
    <!-- Fixed Dialog Header -->
    <div class="px-6 pt-5 pb-3 border-b border-[var(--hairline)] shrink-0">
      <Dialog.Header class="gap-1">
        <Dialog.Title class="text-base font-semibold flex items-center gap-2 text-[var(--text-primary)]">
          <Bot class="size-5 text-[var(--brand-text)]" />
          {t("sidebar.createBot")}
        </Dialog.Title>
        <Dialog.Description class="text-xs text-[var(--text-muted)]">
          {t("sidebar.provisionDesc")}
        </Dialog.Description>
      </Dialog.Header>

      <!-- Sub-tabs: Profile vs Avatar Picker -->
      <div class="grid grid-cols-2 bg-[var(--surface-2)] border border-[var(--hairline)] p-1 rounded-xl mt-3">
        <button
          type="button"
          class="flex items-center justify-center gap-1.5 py-1 px-3 rounded-lg text-xs font-medium transition-all cursor-pointer {createModalTab === 'profile'
            ? 'bg-[var(--surface-3)] text-[var(--text-primary)] font-semibold shadow-sm'
            : 'text-[var(--text-tertiary)] hover:text-[var(--text-primary)]'}"
          onclick={() => (createModalTab = "profile")}
        >
          <UserCheck class="size-3.5" />
          <span>{t("sidebar.agentDetails")}</span>
        </button>

        <button
          type="button"
          class="flex items-center justify-center gap-1.5 py-1 px-3 rounded-lg text-xs font-medium transition-all cursor-pointer {createModalTab === 'avatar'
            ? 'bg-[var(--surface-3)] text-[var(--text-primary)] font-semibold shadow-sm'
            : 'text-[var(--text-tertiary)] hover:text-[var(--text-primary)]'}"
          onclick={() => (createModalTab = "avatar")}
        >
          <Palette class="size-3.5" />
          <span>{t("sidebar.chooseAvatar", { style: newBotAvatarStyle })}</span>
        </button>
      </div>
    </div>

    <!-- Scrollable Dialog Body (Guarantees no modal overflow) -->
    <form onsubmit={(e) => { e.preventDefault(); createBot(); }} class="flex-1 flex flex-col overflow-hidden">
      <div class="flex-1 overflow-y-auto px-6 py-4 space-y-4">
        {#if createModalTab === "profile"}
          <AgentTemplatePicker selectedId={selectedTemplateId} onSelect={applyAgentTemplate} />
          <!-- Live Avatar Preview Card -->
          <div class="p-3.5 rounded-xl bg-[var(--surface-2)] border border-[var(--hairline)] flex items-center justify-between">
            <div class="flex items-center gap-3.5">
              <div class="size-14 rounded-xl overflow-hidden bg-[var(--surface-3)] border-2 border-[var(--brand)]/60 p-0.5 shrink-0">
                <RavenAvatar
                  name={newBotName || "Agent"}
                  style={newBotAvatarStyle}
                  imageUrl={newBotAvatarUrl}
                  decorative
                  class="size-full rounded-xl"
                />
              </div>
              <div class="flex flex-col">
                <span class="text-sm font-medium text-[var(--text-primary)]">
                  {newBotName || t("sidebar.newAgent")}
                </span>
                <span class="text-xs text-[var(--brand-text)] capitalize font-mono mt-0.5">
                  {t("sidebar.styleLabel", { style: newBotAvatarStyle })}
                </span>
              </div>
            </div>

            <Button
              type="button"
              variant="outline"
              size="sm"
              class="h-8 gap-1.5 text-xs bg-[var(--surface-2)] border-[var(--hairline)] text-[var(--text-secondary)] hover:bg-[var(--surface-3)] hover:text-[var(--text-primary)]"
              onclick={() => (createModalTab = "avatar")}
            >
              <Palette class="size-3.5 text-[var(--brand-text)]" />
              {t("sidebar.customize")}
            </Button>
          </div>

          <div class="space-y-1.5">
            <Label for="new-bot-name" class="text-xs font-semibold uppercase tracking-wider text-[var(--text-muted)]">
              {t("sidebar.agentName")}
            </Label>
            <Input
              id="new-bot-name"
              type="text"
              bind:value={newBotName}
              placeholder={t("sidebar.agentNamePh")}
              class="h-9 text-xs bg-[var(--surface-2)] border-[var(--hairline)] text-[var(--text-primary)]"
              required
            />
          </div>

          <div class="space-y-1.5">
            <Label for="new-bot-desc" class="text-xs font-semibold uppercase tracking-wider text-[var(--text-muted)]">
              {t("sidebar.mission")}
            </Label>
            <Textarea
              id="new-bot-desc"
              bind:value={newBotDescription}
              placeholder={t("sidebar.missionPh")}
              rows={3}
              class="text-xs bg-[var(--surface-2)] border-[var(--hairline)] text-[var(--text-secondary)] resize-none"
            />
          </div>
        {:else}
          <!-- Avatar Picker View inside tab -->
          <div class="space-y-2">
            <AvatarPicker
              seed={newBotName || "Agent"}
              style={newBotAvatarStyle}
              customUrl={newBotAvatarUrl}
              onSelect={(url, style) => {
                newBotAvatarUrl = url;
                newBotAvatarStyle = style;
                createModalTab = "profile";
              }}
            />
          </div>
        {/if}
      </div>

      <!-- Always Fixed Pinned Footer (Never gets pushed out of view) -->
      <div class="px-6 py-3.5 border-t border-[var(--hairline)] bg-[var(--surface-1)] flex items-center justify-end gap-2 shrink-0">
        <Button variant="outline" size="sm" type="button" onclick={() => (showCreateModal = false)}>
          {t("ui.cancel")}
        </Button>
        <Button
          size="sm"
          type="submit"
          class="gap-1.5 font-medium"
          disabled={!newBotName.trim() || isCreating}
        >
          <Plus class="size-3.5" />
          {isCreating ? t("sidebar.creating") : t("sidebar.createAgent")}
        </Button>
      </div>
    </form>
  </Dialog.Content>
</Dialog.Root>

<!-- Bot Settings Modal -->
{#if showBotSettings && selectedBotForSettings}
  {#await import("$lib/components/BotSettings.svelte") then BotSettings}
    <BotSettings.default
      bot={selectedBotForSettings}
      open={showBotSettings}
      onClose={() => { showBotSettings = false; selectedBotForSettings = null; }}
      onUpdated={(updatedBot) => {
        if (updatedBot === null) {
          onBotDeleted(selectedBotForSettings.id);
        } else {
          onBotUpdated(updatedBot);
        }
        showBotSettings = false;
        selectedBotForSettings = null;
      }}
    />
  {/await}
{/if}

<!-- Skill Manager Modal -->
{#if showSkillManager && selectedBotForSkills}
  {#await import("$lib/components/SkillManager.svelte") then SkillManager}
    <SkillManager.default
      bot={selectedBotForSkills}
      open={showSkillManager}
      onClose={() => { showSkillManager = false; selectedBotForSkills = null; }}
      onUpdated={(updatedBot) => {
        if (updatedBot) {
          onBotUpdated(updatedBot);
        }
        showSkillManager = false;
        selectedBotForSkills = null;
      }}
    />
  {/await}
{/if}

{#if sectionDialogOpen}
  <SidebarSectionDialog
    section={editingSection}
    onClose={() => { sectionDialogOpen = false; editingSection = null; }}
    onSave={saveSection}
  />
{/if}

{#if movingBot}
  <MoveAgentDialog
    botName={movingBot.name}
    currentGroupId={sidebarOrganization.groupFor(movingBot.id, awaitingIds)}
    {sections}
    awaiting={awaitingIds.has(movingBot.id)}
    onClose={() => (movingBot = null)}
    onMove={moveFromDialog}
  />
{/if}

{#if deletingSection}
  <Dialog.Root open onOpenChange={(open) => !open && (deletingSection = null)}>
    <Dialog.Content class="sm:max-w-md bg-[var(--surface-1)] border-[var(--hairline-strong)] shadow-[var(--shadow-xl)]">
      <Dialog.Header>
        <Dialog.Title class="text-sm font-bold text-[var(--text-primary)]">{t("sidebar.deleteSection")}</Dialog.Title>
        <Dialog.Description class="text-xs leading-5 text-[var(--text-tertiary)]">
          {t("sidebar.deleteSectionConfirm", { name: deletingSection.name })}
        </Dialog.Description>
      </Dialog.Header>
      <Dialog.Footer class="mx-0 mb-0 rounded-none border-t-0 bg-transparent p-0">
        <button type="button" class="inline-flex h-8 items-center rounded-lg border border-[var(--hairline)] bg-[var(--surface-2)] px-3 text-xs font-semibold text-[var(--text-secondary)] hover:text-[var(--text-primary)] cursor-pointer" onclick={() => (deletingSection = null)}>
          {t("ui.cancel")}
        </button>
        <button type="button" class="inline-flex h-8 items-center rounded-lg bg-[var(--danger-text)] px-3 text-xs font-semibold text-[var(--text-on-light)] hover:opacity-90 cursor-pointer" onclick={() => void confirmDeleteSection()}>
          {t("sidebar.deleteSection")}
        </button>
      </Dialog.Footer>
    </Dialog.Content>
  </Dialog.Root>
{/if}
