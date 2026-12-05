// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import ThreadHeader from "./ThreadHeader.svelte";
import { setLocale } from "$lib/i18n";

afterEach(cleanup);

function props(overrides: Record<string, unknown> = {}) {
  return {
    botName: "Raven",
    statusDot: "",
    modelLabel: "model",
    modelFacts: "",
    threadTitle: "Hello thread",
    threads: [{ id: "t1", title: "Hello thread" }],
    selectedThreadId: "t1",
    sessionCost: 0,
    switcherReasonFor: () => null,
    onToggleModelSwitcher: vi.fn(),
    onSelectSwitcherProvider: vi.fn(),
    onSelectSwitcherModel: vi.fn(),
    onApplySwitcherModel: vi.fn(),
    onToggleThreadDropdown: vi.fn(),
    onSelectThread: vi.fn(),
    onCreateThread: vi.fn(),
    onBeginRenameThread: vi.fn(),
    onDeleteThread: vi.fn(),
    onToggleWorktree: vi.fn(),
    onForkThread: vi.fn(),
    onExportThread: vi.fn(),
    onOpenSearch: vi.fn(),
    onCloseSearch: vi.fn(),
    onQueryChange: vi.fn(),
    onStepSearch: vi.fn(),
    onToggleTelemetry: vi.fn(),
    onOpenIntelligence: vi.fn(),
    onToggleThreadDrawer: vi.fn(),
    onOpenComputer: vi.fn(),
    onOpenBackdrop: vi.fn(),
    onChannelChange: vi.fn(),
    onOpenChannels: vi.fn(),
    onOpenTeamImport: vi.fn(),
    onOpenShare: vi.fn(),
    onOpenRoutines: vi.fn(),
    onOpenSync: vi.fn(),
    onOpenSettings: vi.fn(),
    onToggleMoreMenu: vi.fn(),
    onCloseMoreMenu: vi.fn(),
    onStopRun: vi.fn(),
    onTogglePause: vi.fn(),
    ...overrides,
  };
}

describe("ThreadHeader thread actions", () => {
  it("offers fork and export of the selected thread in the thread dropdown", async () => {
    setLocale("en");
    const onForkThread = vi.fn();
    const onExportThread = vi.fn();
    render(ThreadHeader, {
      props: props({ showThreadDropdown: true, onForkThread, onExportThread }),
    });

    await fireEvent.click(screen.getByRole("button", { name: "Fork thread" }));
    expect(onForkThread).toHaveBeenCalledTimes(1);

    await fireEvent.click(screen.getByRole("button", { name: "Export thread" }));
    expect(onExportThread).toHaveBeenCalledTimes(1);
  });

  it("mirrors fork and export in the More menu", async () => {
    setLocale("en");
    const onForkThread = vi.fn();
    const onExportThread = vi.fn();
    const onCloseMoreMenu = vi.fn();
    render(ThreadHeader, {
      props: props({ showMoreMenu: true, onForkThread, onExportThread, onCloseMoreMenu }),
    });

    await fireEvent.click(screen.getByRole("menuitem", { name: "Fork thread" }));
    expect(onCloseMoreMenu).toHaveBeenCalledTimes(1);
    expect(onForkThread).toHaveBeenCalledTimes(1);

    await fireEvent.click(screen.getByRole("menuitem", { name: "Export thread" }));
    expect(onExportThread).toHaveBeenCalledTimes(1);
  });

  it("disables fork and export when no thread is selected", () => {
    setLocale("en");
    render(ThreadHeader, {
      props: props({ showThreadDropdown: true, selectedThreadId: null, threads: [] }),
    });

    const fork = screen.getByRole("button", { name: "Fork thread" }) as HTMLButtonElement;
    const exp = screen.getByRole("button", { name: "Export thread" }) as HTMLButtonElement;
    expect(fork.disabled).toBe(true);
    expect(exp.disabled).toBe(true);
  });
});
