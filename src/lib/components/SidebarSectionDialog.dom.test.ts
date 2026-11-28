// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import SidebarSectionDialog from "./SidebarSectionDialog.svelte";
import { setLocale } from "$lib/i18n";

beforeEach(() => setLocale("en"));
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("SidebarSectionDialog", () => {
  it("creates a named section through the callback", async () => {
    const onSave = vi.fn(async () => {});
    render(SidebarSectionDialog, { props: { section: null, onSave, onClose: vi.fn() } });
    await fireEvent.input(screen.getByLabelText("Section name"), { target: { value: "  Research   Lab  " } });
    await fireEvent.click(screen.getByRole("button", { name: "Create section" }));
    await waitFor(() => expect(onSave).toHaveBeenCalledWith("Research Lab"));
  });

  it("validates blank and overlong names before invoking the backend", async () => {
    const onSave = vi.fn(async () => {});
    render(SidebarSectionDialog, { props: { section: null, onSave, onClose: vi.fn() } });
    await fireEvent.click(screen.getByRole("button", { name: "Create section" }));
    expect((await screen.findByRole("alert")).textContent).toContain("A section needs a name.");
    await fireEvent.input(screen.getByLabelText("Section name"), { target: { value: "x".repeat(41) } });
    await fireEvent.click(screen.getByRole("button", { name: "Create section" }));
    expect((await screen.findByRole("alert")).textContent).toContain("40 characters");
    expect(onSave).not.toHaveBeenCalled();
  });

  it("starts rename mode with the existing name", () => {
    render(SidebarSectionDialog, {
      props: {
        section: { id: "section-1", name: "Research", position: 0, collapsed: false },
        onSave: vi.fn(async () => {}),
        onClose: vi.fn(),
      },
    });
    expect((screen.getByLabelText("Section name") as HTMLInputElement).value).toBe("Research");
    expect(screen.getByRole("button", { name: "Save section" })).toBeTruthy();
  });
});
