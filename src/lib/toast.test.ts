import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { dismissToast, notify, subscribeToasts, type Toast } from "./toast";

const ids: number[] = [];
let latest: Toast[] = [];
let unsubscribe: (() => void) | null = null;

beforeEach(() => {
  unsubscribe = subscribeToasts((next) => (latest = next));
});

afterEach(() => {
  for (const id of ids.splice(0)) dismissToast(id);
  latest = [];
  unsubscribe?.();
  unsubscribe = null;
  vi.restoreAllMocks();
});

describe("toast actions", () => {
  it("keeps one optional action with the toast and dismisses it normally", () => {
    const run = vi.fn(() => true);
    const id = notify("Task started", "success", 0, { label: "Undo", run });
    ids.push(id);

    expect(latest).toHaveLength(1);
    expect(latest[0].action?.label).toBe("Undo");
    expect(latest[0].action?.run).toBe(run);
    dismissToast(id);
    expect(latest).toEqual([]);
  });

  it("does not add an undefined action to ordinary notifications", () => {
    ids.push(notify("Saved", "success", 0));
    expect(latest[0]).not.toHaveProperty("action");
  });
});
