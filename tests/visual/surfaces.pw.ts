import { expect, test, type Page } from "@playwright/test";
import { installVisualMocks } from "./fixtures";

async function settle(page: Page): Promise<void> {
  await page.addStyleTag({
    content: `
      *, *::before, *::after {
        animation: none !important;
        transition: none !important;
        scroll-behavior: auto !important;
        caret-color: transparent !important;
      }
    `,
  });
  await page.evaluate(async () => {
    await document.fonts.ready;
    (document.activeElement as HTMLElement | null)?.blur();
  });
  await page.waitForTimeout(250);
}

async function openSettings(page: Page): Promise<void> {
  await page.getByRole("button", { name: "Settings", exact: true }).first().click();
  await expect(page.getByRole("dialog", { name: "Settings" })).toBeVisible();
}

test("sidebar sections", async ({ page }) => {
  await installVisualMocks(page);
  await page.goto("/");
  const sidebar = page.getByRole("complementary", { name: "Fleet navigator" });
  await expect(sidebar.getByRole("button", { name: /^Research · 1/ })).toBeVisible({ timeout: 15_000 });
  await settle(page);
  await expect(sidebar).toHaveScreenshot("sidebar.png");
});

test("theme palette", async ({ page }) => {
  await installVisualMocks(page);
  await page.goto("/");
  await openSettings(page);
  await page.getByRole("button", { name: "Themes", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await expect(dialog.getByText("Paper Light", { exact: true })).toBeVisible();
  await settle(page);
  await expect(dialog).toHaveScreenshot("palette.png");
});

test("provider settings", async ({ page }) => {
  await installVisualMocks(page);
  await page.goto("/");
  await openSettings(page);
  const dialog = page.getByRole("dialog", { name: "Settings" });
  await expect(dialog.getByText("OpenAI", { exact: true })).toBeVisible();
  await settle(page);
  await expect(dialog).toHaveScreenshot("settings.png");
});

test("agent chat", async ({ page }) => {
  await installVisualMocks(page);
  await page.goto("/");
  await page.getByRole("button", { name: /Raven/ }).first().click();
  await page.getByRole("button", { name: "Authentication audit", exact: true }).click();
  const main = page.locator("#workspace-main");
  await expect(main.getByText("Authentication audit", { exact: true }).first()).toBeVisible();
  await expect(main.getByText("Findings", { exact: true })).toBeVisible();
  await expect(main.getByText("Sources (3)", { exact: true })).toBeVisible();
  await expect(main.getByRole("button", { name: "Open source 1", exact: true })).toBeVisible();
  await settle(page);
  const switcher = page.locator('button[title="Switch thread"]');
  if ((await switcher.getAttribute("aria-expanded")) === "true") await switcher.click();
  await expect(switcher).toHaveAttribute("aria-expanded", "false");
  await page.mouse.move(0, 0);
  await page.waitForTimeout(1000);
  await expect(switcher).toHaveAttribute("aria-expanded", "false");
  await expect(main).toHaveScreenshot("chat.png");
});

test("critical approval card", async ({ page }) => {
  await installVisualMocks(page, {
    list_pending_approvals_for_bot: [
      {
        id: "approval-critical",
        bot_id: "bot-1",
        thread_id: "thread-1",
        run_id: "run-critical",
        tool_name: "shell_exec",
        tool_label: "run a command",
        arguments: { command: "rm -rf src" },
        risk: "critical",
        status: "pending",
        created_at: "2026-11-29T12:00:00Z",
      },
    ],
  });
  await page.goto("/");
  await page.getByRole("button", { name: /Raven/ }).first().click();
  await page.getByRole("button", { name: "Authentication audit", exact: true }).click();
  const card = page.locator('article[data-risk="critical"]');
  await expect(card.getByText("Critical", { exact: true })).toBeVisible();
  await settle(page);
  await expect(card).toHaveScreenshot("critical-approval.png");
});

test("critical attention item", async ({ page }) => {
  await installVisualMocks(page, {
    list_attention_items: [
      {
        id: "approval-critical",
        kind: "approval",
        bot_id: "bot-1",
        bot_name: "Raven",
        thread_id: "thread-1",
        office_id: "room-1",
        office_name: "Ops",
        title: "Delete production data",
        detail: "shell_exec — psql -c 'DROP DATABASE app'",
        risk: "critical",
        state: "pending",
        question_kind: null,
        created_at: "2026-11-29T12:00:00Z",
      },
    ],
  });
  await page.goto("/");
  await page.getByRole("button", { name: /^Inbox/ }).click();
  const main = page.locator("#workspace-main");
  await expect(main.getByText("Delete production data", { exact: true })).toBeVisible();
  await settle(page);
  await expect(main).toHaveScreenshot("critical-attention.png");
});

test("office workspace", async ({ page }) => {
  await installVisualMocks(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Offices", exact: true }).click();
  await page.getByRole("button", { name: /Ops/ }).first().click();
  const main = page.locator("#workspace-main");
  await expect(main.getByText("Release readiness", { exact: true })).toBeVisible();
  await expect(main.getByText("Sources (2)", { exact: true })).toBeVisible();
  await expect(main.getByRole("button", { name: "Open source 1", exact: true })).toBeVisible();
  await settle(page);
  await expect(main).toHaveScreenshot("office.png");
});

test("task composer", async ({ page }) => {
  await installVisualMocks(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Tasks", exact: true }).click();
  await page.getByRole("button", { name: "New task", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "New task" });
  await expect(dialog.getByText("Task templates", { exact: true })).toBeVisible();
  await settle(page);
  await expect(dialog).toHaveScreenshot("task-composer.png");
});
