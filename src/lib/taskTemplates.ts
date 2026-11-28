/**
 * Reusable briefs for the Tasks composer.
 *
 * A template is data, not a hidden task: selecting one prefills fields that the
 * person can still edit. Nothing is queued until the form is submitted, and the
 * backend applies the same validation to template and blank tasks.
 */
import type { TranslationKey } from "$lib/i18n";

export type TaskTemplateId = "review" | "research" | "release" | "support";
export type TaskTemplateIcon = "review" | "research" | "release" | "support";

export interface TaskTemplate {
  id: TaskTemplateId;
  icon: TaskTemplateIcon;
  nameKey: TranslationKey;
  descriptionKey: TranslationKey;
  titleKey: TranslationKey;
  instructionKey: TranslationKey;
  expectedResultKey: TranslationKey;
  /** Templates may request the shared browser lock; workspace locking is automatic. */
  browser: boolean;
}

export const TASK_TEMPLATES: readonly TaskTemplate[] = Object.freeze([
  {
    id: "review",
    icon: "review",
    nameKey: "tasks.templates.reviewName",
    descriptionKey: "tasks.templates.reviewDesc",
    titleKey: "tasks.templates.reviewTitle",
    instructionKey: "tasks.templates.reviewInstruction",
    expectedResultKey: "tasks.templates.reviewExpected",
    browser: false,
  },
  {
    id: "research",
    icon: "research",
    nameKey: "tasks.templates.researchName",
    descriptionKey: "tasks.templates.researchDesc",
    titleKey: "tasks.templates.researchTitle",
    instructionKey: "tasks.templates.researchInstruction",
    expectedResultKey: "tasks.templates.researchExpected",
    browser: true,
  },
  {
    id: "release",
    icon: "release",
    nameKey: "tasks.templates.releaseName",
    descriptionKey: "tasks.templates.releaseDesc",
    titleKey: "tasks.templates.releaseTitle",
    instructionKey: "tasks.templates.releaseInstruction",
    expectedResultKey: "tasks.templates.releaseExpected",
    browser: false,
  },
  {
    id: "support",
    icon: "support",
    nameKey: "tasks.templates.supportName",
    descriptionKey: "tasks.templates.supportDesc",
    titleKey: "tasks.templates.supportTitle",
    instructionKey: "tasks.templates.supportInstruction",
    expectedResultKey: "tasks.templates.supportExpected",
    browser: false,
  },
]);

export function taskTemplate(id: string | null | undefined): TaskTemplate | null {
  if (!id) return null;
  return TASK_TEMPLATES.find((template) => template.id === id) ?? null;
}
