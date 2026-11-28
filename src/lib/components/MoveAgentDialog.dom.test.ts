// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import MoveAgentDialog from "./MoveAgentDialog.svelte";
import { setLocale } from "$lib/i18n";

beforeEach(() => {
  setLocale("en");
  Object.defineProperty(Element.prototype, "hasPointerCapture", { configurable: true, value: () => false });
  Object.defineProperty(Element.prototype, "releasePointerCapture", { configurable: true, value: () => {} });
  Object.defineProperty(Element.prototype, "setPointerCapture", { configurable: true, value: () => {} });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

async function choose(label: string) {
  const trigger = document.querySelector('[data-slot="select-trigger"]') as HTMLElement;
  await fireEvent.pointerDown(trigger, { button: 0, pointerType: "mouse" });
  await fireEvent.pointerUp(trigger, { button: 0, pointerType: "mouse" });
  await fireEvent.click(trigger);
  await waitFor(() => expect(document.querySelector('[role="option"]')).toBeTruthy());
  const option = Array.from(document.querySelectorAll<HTMLElement>('[role="option"]'))
    .find((item) => item.textContent?.trim() === label);
  expect(option).toBeTruthy();
  await fireEvent.pointerDown(option!, { button: 0, pointerType: "mouse" });
  await fireEvent.pointerUp(option!, { button: 0, pointerType: "mouse" });
  await fireEvent.click(option!);
}

describe("MoveAgentDialog", () => {
  it("moves an agent to a custom section", async () => {
    const onMove = vi.fn(async () => {});
    render(MoveAgentDialog, {
      props: {
        botName: "Atlas",
        currentGroupId: "agents",
        sections: [{ id: "research", name: "Research", position: 0, collapsed: false }],
        awaiting: false,
        onMove,
        onClose: vi.fn(),
      },
    });
    await choose("Research");
    await fireEvent.click(screen.getByRole("button", { name: "Move agent" }));
    await waitFor(() => expect(onMove).toHaveBeenCalledWith("custom:research"));
  });

  it("disables Waiting for an agent that is not waiting on the user", async () => {
    render(MoveAgentDialog, {
      props: {
        botName: "Atlas",
        currentGroupId: "agents",
        sections: [],
        awaiting: false,
        onMove: vi.fn(async () => {}),
        onClose: vi.fn(),
      },
    });
    const trigger = document.querySelector('[data-slot="select-trigger"]') as HTMLElement;
    await fireEvent.pointerDown(trigger, { button: 0, pointerType: "mouse" });
    await fireEvent.pointerUp(trigger, { button: 0, pointerType: "mouse" });
    await fireEvent.click(trigger);
    await waitFor(() => expect(document.querySelector('[role="option"]')).toBeTruthy());
    const waiting = Array.from(document.querySelectorAll<HTMLElement>('[role="option"]'))
      .find((item) => item.textContent?.includes("Waiting on you"));
    expect(waiting?.hasAttribute("data-disabled")).toBe(true);
  });

  it("closes without a write when the group is unchanged", async () => {
    const onMove = vi.fn(async () => {});
    const onClose = vi.fn();
    render(MoveAgentDialog, {
      props: {
        botName: "Atlas",
        currentGroupId: "agents",
        sections: [],
        awaiting: false,
        onMove,
        onClose,
      },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Move agent" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onMove).not.toHaveBeenCalled();
  });
});
