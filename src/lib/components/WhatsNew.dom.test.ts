// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import WhatsNew from "./WhatsNew.svelte";
import { releaseNotes } from "$lib/releaseNotes";
import { setLocale } from "$lib/i18n";
import { a11yViolations } from "$lib/test/a11y";

afterEach(cleanup);

describe("WhatsNew", () => {
  it("renders the current changelog section and passes axe", async () => {
    setLocale("en");
    const { container } = render(WhatsNew, { props: { open: true, onClose: vi.fn() } });
    expect(container.textContent).toContain("What's new");
    expect(container.textContent).toContain(releaseNotes.version);
    expect(container.textContent).toContain(releaseNotes.sections[0].title);
    expect(await a11yViolations(container)).toEqual([]);
  });

  it("closes from the footer and Escape", async () => {
    setLocale("en");
    const onClose = vi.fn();
    render(WhatsNew, { props: { open: true, onClose } });
    await fireEvent.click(screen.getAllByRole("button", { name: "Close" })[0]);
    expect(onClose).toHaveBeenCalledTimes(1);
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it("renders nothing while closed", () => {
    setLocale("en");
    const { container } = render(WhatsNew, { props: { open: false, onClose: vi.fn() } });
    expect(container.textContent).toBe("");
  });
});
