import { describe, expect, it } from "vitest";
import { setLocale, t } from "$lib/i18n";
import { TASK_TEMPLATES, taskTemplate } from "./taskTemplates";

describe("task templates", () => {
  it("ships four distinct, reusable briefs", () => {
    expect(TASK_TEMPLATES.map((template) => template.id)).toEqual([
      "review",
      "research",
      "release",
      "support",
    ]);
    expect(new Set(TASK_TEMPLATES.map((template) => template.id)).size).toBe(4);
  });

  it("resolves every visible template string in every locale", () => {
    for (const locale of ["en", "es", "fr", "de", "pt", "it", "ru", "hi", "tr", "ja", "ko", "zh"] as const) {
      setLocale(locale);
      for (const template of TASK_TEMPLATES) {
        for (const key of [
          template.nameKey,
          template.descriptionKey,
          template.titleKey,
          template.instructionKey,
          template.expectedResultKey,
        ]) {
          expect(key.startsWith("tasks.templates.")).toBe(true);
          expect(t(key).trim()).not.toBe("");
          expect(t(key)).not.toBe(key);
          if (key === template.titleKey) expect(Array.from(t(key)).length).toBeLessThanOrEqual(120);
          if (key === template.instructionKey) expect(Array.from(t(key)).length).toBeLessThanOrEqual(8_000);
          if (key === template.expectedResultKey) expect(Array.from(t(key)).length).toBeLessThanOrEqual(2_000);
        }
      }
    }
    setLocale("en");
  });

  it("only requests known resource locks", () => {
    for (const template of TASK_TEMPLATES) {
      expect(typeof template.browser).toBe("boolean");
    }
    expect(TASK_TEMPLATES.find((template) => template.id === "research")?.browser).toBe(true);
  });

  it("looks up templates without turning unknown ids into data", () => {
    expect(taskTemplate("review")?.id).toBe("review");
    expect(taskTemplate("missing")).toBeNull();
    expect(taskTemplate(null)).toBeNull();
    expect(taskTemplate(undefined)).toBeNull();
  });
});
