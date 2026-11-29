// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import ThreadComposer from "./ThreadComposer.svelte";
import { setLocale } from "$lib/i18n";

afterEach(cleanup);

function props(overrides: Record<string, unknown> = {}) {
  return {
    botName: "Raven",
    modelLabel: "model",
    onInput: vi.fn(),
    onPaste: vi.fn(),
    onDrop: vi.fn(),
    onKeydown: vi.fn(),
    onSend: vi.fn(),
    onCancelReply: vi.fn(),
    onRemoveAttachment: vi.fn(),
    onMentionPick: vi.fn(),
    onCancelEdit: vi.fn(),
    onToggleDeepSearch: vi.fn(),
    onToggleHostedSearch: vi.fn(),
    onToggleThink: vi.fn(),
    onOpenGoal: vi.fn(),
    onAttachFile: vi.fn(),
    onToggleVoice: vi.fn(),
    onToggleVoiceMode: vi.fn(),
    onToggleAutoRead: vi.fn(),
    onToggleTemp: vi.fn(),
    ...overrides,
  };
}

describe("ThreadComposer hosted search", () => {
  it("shows an explicit per-run toggle only for supported providers", async () => {
    setLocale("en");
    const onToggleHostedSearch = vi.fn();
    const { rerender } = render(ThreadComposer, {
      props: props({ hostedSearchAvailable: true, hostedSearchActive: false, onToggleHostedSearch }),
    });
    const button = screen.getByRole("button", { name: "Hosted search" });
    expect(button.getAttribute("aria-pressed")).toBe("false");
    await fireEvent.click(button);
    expect(onToggleHostedSearch).toHaveBeenCalledTimes(1);

    await rerender(props({ hostedSearchAvailable: false }));
    expect(screen.queryByRole("button", { name: "Hosted search" })).toBeNull();
  });
});
