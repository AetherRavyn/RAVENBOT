/** Pure grouping and ordering rules shared by sidebar drag and keyboard moves. */
export const BUILT_IN_SIDEBAR_GROUPS = ["pinned", "waiting", "hidden", "agents"] as const;
export type BuiltInSidebarGroupId = (typeof BUILT_IN_SIDEBAR_GROUPS)[number];
export type SidebarGroupId = BuiltInSidebarGroupId | `custom:${string}`;
export type DropPosition = "before" | "after" | "end";

export interface SidebarContact {
  pinned: boolean;
  hidden: boolean;
  sectionId: string | null;
  sectionOrder: number;
}

export interface SidebarSection {
  id: string;
  name: string;
  position: number;
  collapsed: boolean;
}

export function customGroupId(sectionId: string): SidebarGroupId {
  return `custom:${sectionId}`;
}

export function sectionIdFromGroup(groupId: SidebarGroupId): string | null {
  return groupId.startsWith("custom:") ? groupId.slice("custom:".length) : null;
}

/**
 * Built-in priority stays intact: Hidden > Pinned > Waiting > custom section
 * > Agents. Custom membership is remembered while a bot is pinned/waiting and
 * becomes its visible home again when that built-in state clears.
 */
export function sidebarGroupForBot(
  contact: SidebarContact | undefined,
  awaiting: boolean,
  validSectionIds?: ReadonlySet<string>,
): SidebarGroupId {
  if (contact?.hidden) return "hidden";
  if (contact?.pinned) return "pinned";
  if (awaiting) return "waiting";
  if (contact?.sectionId && (!validSectionIds || validSectionIds.has(contact.sectionId))) {
    return customGroupId(contact.sectionId);
  }
  return "agents";
}

export function membershipForBots(
  botIds: readonly string[],
  contacts: Readonly<Record<string, SidebarContact>>,
  awaitingIds: ReadonlySet<string>,
  validSectionIds?: ReadonlySet<string>,
): Record<string, SidebarGroupId> {
  return Object.fromEntries(
    botIds.map((id) => [
      id,
      sidebarGroupForBot(contacts[id], awaitingIds.has(id), validSectionIds),
    ]),
  );
}

export function canDropInGroup(
  groupId: SidebarGroupId,
  sourceGroupId: SidebarGroupId,
  sourceAwaiting: boolean,
): boolean {
  if (groupId === "waiting") return false;
  if (sourceGroupId === "waiting" && sourceAwaiting && (groupId === "agents" || groupId.startsWith("custom:"))) {
    return false;
  }
  return true;
}

/**
 * Reorder the complete fleet, not only search-visible rows. Dropping on a row
 * inserts before/after it; dropping on a heading appends to that group. The
 * caller persists membership separately, then sends this order to `reorder_bots`.
 */
export function orderForSidebarDrop(
  orderedIds: readonly string[],
  sourceId: string,
  targetGroupId: SidebarGroupId,
  targetBotId: string | null,
  position: DropPosition,
  membership: Readonly<Record<string, SidebarGroupId>>,
): string[] {
  const from = orderedIds.indexOf(sourceId);
  if (from < 0) return [...orderedIds];
  const next = orderedIds.filter((id) => id !== sourceId);
  if (targetBotId && targetBotId !== sourceId) {
    const target = next.indexOf(targetBotId);
    if (target >= 0) {
      next.splice(target + (position === "after" ? 1 : 0), 0, sourceId);
      return next;
    }
  }
  const members = next.filter((id) => membership[id] === targetGroupId);
  if (members.length > 0) {
    const last = next.indexOf(members[members.length - 1]);
    next.splice(last + 1, 0, sourceId);
  } else {
    next.push(sourceId);
  }
  return next;
}

/** Exact client preview of the backend's before-anchor/append placement. */
export function orderForSidebarPlacement(
  orderedIds: readonly string[],
  sourceId: string,
  beforeBotId: string | null,
): string[] {
  if (!orderedIds.includes(sourceId)) return [...orderedIds];
  const next = orderedIds.filter((id) => id !== sourceId);
  if (beforeBotId) {
    const anchor = next.indexOf(beforeBotId);
    if (anchor >= 0) {
      next.splice(anchor, 0, sourceId);
      return next;
    }
  }
  next.push(sourceId);
  return next;
}
