import { describe, expect, it } from "vitest";
import {
  canDropInGroup,
  customGroupId,
  membershipForBots,
  orderForSidebarDrop,
  orderForSidebarPlacement,
  sidebarGroupForBot,
  type SidebarContact,
} from "./sidebarGroups";

const contact = (overrides: Partial<SidebarContact> = {}): SidebarContact => ({
  pinned: false,
  hidden: false,
  sectionId: null,
  sectionOrder: 0,
  ...overrides,
});

describe("sidebar grouping", () => {
  it("keeps built-in and custom groups disjoint with deterministic precedence", () => {
    const sections = new Set(["research"]);
    expect(sidebarGroupForBot(contact({ hidden: true, pinned: true, sectionId: "research" }), true, sections)).toBe("hidden");
    expect(sidebarGroupForBot(contact({ pinned: true, sectionId: "research" }), true, sections)).toBe("pinned");
    expect(sidebarGroupForBot(contact({ sectionId: "research" }), true, sections)).toBe("waiting");
    expect(sidebarGroupForBot(contact({ sectionId: "research" }), false, sections)).toBe(customGroupId("research"));
    expect(sidebarGroupForBot(contact(), true, sections)).toBe("waiting");
    expect(sidebarGroupForBot(contact(), false, sections)).toBe("agents");
  });

  it("ignores membership in a section that no longer exists", () => {
    expect(sidebarGroupForBot(contact({ sectionId: "deleted" }), false, new Set())).toBe("agents");
  });

  it("treats Waiting as derived and keeps active attention out of manual homes", () => {
    expect(canDropInGroup("waiting", "waiting", true)).toBe(false);
    expect(canDropInGroup("waiting", "agents", false)).toBe(false);
    expect(canDropInGroup("custom:research", "agents", false)).toBe(true);
    expect(canDropInGroup("custom:research", "waiting", true)).toBe(false);
    expect(canDropInGroup("agents", "waiting", true)).toBe(false);
    expect(canDropInGroup("pinned", "waiting", true)).toBe(true);
    expect(canDropInGroup("hidden", "waiting", true)).toBe(true);
  });

  it("builds a complete membership map for cross-group ordering", () => {
    const ids = ["a", "b", "c", "d"];
    const contacts = {
      a: contact({ pinned: true }),
      b: contact({ sectionId: "research" }),
      c: contact(),
      d: contact({ hidden: true }),
    };
    expect(membershipForBots(ids, contacts, new Set(["c"]), new Set(["research"]))).toEqual({
      a: "pinned",
      b: "custom:research",
      c: "waiting",
      d: "hidden",
    });
  });
});

describe("cross-group ordering", () => {
  const ids = ["a", "b", "c", "d", "e"];
  const membership = {
    a: "agents",
    b: "custom:research",
    c: "agents",
    d: "custom:research",
    e: "pinned",
  } as const;

  it("moves before a target row without duplicating the source", () => {
    expect(orderForSidebarDrop(ids, "a", "custom:research", "d", "before", membership)).toEqual([
      "b", "c", "a", "d", "e",
    ]);
  });

  it("moves after a target row across groups", () => {
    expect(orderForSidebarDrop(ids, "e", "agents", "c", "after", membership)).toEqual([
      "a", "b", "c", "e", "d",
    ]);
  });

  it("appends after the last member when dropped on a group heading", () => {
    expect(orderForSidebarDrop(ids, "a", "custom:research", null, "end", membership)).toEqual([
      "b", "c", "d", "a", "e",
    ]);
  });

  it("previews the backend's exact before-anchor and append placement", () => {
    expect(orderForSidebarPlacement(ids, "a", "c")).toEqual(["b", "a", "c", "d", "e"]);
    expect(orderForSidebarPlacement(ids, "a", null)).toEqual(["b", "c", "d", "e", "a"]);
    expect(orderForSidebarPlacement(ids, "missing", "c")).toEqual(ids);
  });

  it("puts a bot into an empty group and ignores an unknown source", () => {
    expect(orderForSidebarDrop(ids, "a", "custom:empty", null, "end", membership)).toEqual([
      "b", "c", "d", "e", "a",
    ]);
    expect(orderForSidebarDrop(ids, "missing", "agents", null, "end", membership)).toEqual(ids);
  });
});
