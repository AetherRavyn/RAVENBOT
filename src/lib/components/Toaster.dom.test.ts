// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import Toaster from "./Toaster.svelte";
import { dismissToast, notify } from "$lib/toast";
import { setLocale } from "$lib/i18n";

const ids: number[] = [];

afterEach(() => {
  cleanup();
  for (const id of ids.splice(0)) dismissToast(id);
  setLocale("en");
  vi.restoreAllMocks();
});

describe("Toaster actions", () => {
  it("runs an action once and dismisses the toast when it succeeds", async () => {
    setLocale("en");
    const run = vi.fn(async () => true);
    ids.push(notify("Task started", "success", 0, { label: "Undo", run }));
    render(Toaster);

    const button = screen.getByRole("button", { name: "Undo" });
    await fireEvent.click(button);
    await waitFor(() => expect(run).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.queryByText("Task started")).toBeNull());
  });

  it("keeps the toast when an action reports that it could not finish", async () => {
    setLocale("en");
    const run = vi.fn(async () => false);
    ids.push(notify("Task started", "success", 0, { label: "Undo", run }));
    render(Toaster);

    await fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(run).toHaveBeenCalledTimes(1));
    expect(screen.getByText("Task started")).not.toBeNull();
    expect((screen.getByRole("button", { name: "Undo" }) as HTMLButtonElement).disabled).toBe(false);
  });
});
