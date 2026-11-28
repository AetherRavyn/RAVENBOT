import { describe, expect, it } from "vitest";
import { parseReleaseNotes, releaseNotes } from "./releaseNotes";

describe("release notes", () => {
  it("parses the first release section and its feature bullets", () => {
    const notes = parseReleaseNotes(`# Changelog

## Unreleased

### One

- **Alpha** ships \`today\`.
  It stays local.
- [Beta](https://example.test) is next.

### Two

- Gamma stays local.

## 1.0.0

- Old release.
`);
    expect(notes.version).toBe("Unreleased");
    expect(notes.sections).toEqual([
      { title: "One", bullets: ["Alpha ships today. It stays local.", "Beta is next."] },
      { title: "Two", bullets: ["Gamma stays local."] },
    ]);
    expect(notes.fingerprint).toMatch(/^[0-9a-z]+$/);
  });

  it("changes the fingerprint when the current section changes", () => {
    const first = parseReleaseNotes("## Unreleased\n\n### A\n- one\n");
    const second = parseReleaseNotes("## Unreleased\n\n### A\n- two\n");
    expect(first.fingerprint).not.toBe(second.fingerprint);
  });

  it("loads the repository changelog without HTML", () => {
    expect(releaseNotes.sections.length).toBeGreaterThan(0);
    expect(releaseNotes.sections.some((section) => section.bullets.length > 0)).toBe(true);
    expect(JSON.stringify(releaseNotes)).not.toContain("<script");
  });
});
