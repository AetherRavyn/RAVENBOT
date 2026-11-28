/**
 * Release notes for the in-app What's New sheet.
 *
 * The Markdown changelog is the source of truth. Vite imports it as raw text,
 * this parser takes only the current `##` section, and the UI renders plain
 * text — no remote release feed and no HTML injection.
 */
import changelog from "../../CHANGELOG.md?raw";

export interface ReleaseNoteSection {
  title: string;
  bullets: string[];
}

export interface ReleaseNotes {
  version: string;
  sections: ReleaseNoteSection[];
  fingerprint: string;
}

function plain(text: string): string {
  return text
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/__([^_]+)__/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .trim();
}

function fingerprint(text: string): string {
  let hash = 0x811c9dc5;
  for (let index = 0; index < text.length; index += 1) {
    hash ^= text.charCodeAt(index);
    hash = Math.imul(hash, 0x01000193);
  }
  return (hash >>> 0).toString(36);
}

/** Parse the first release section (`## Unreleased` or `## x.y.z`). */
export function parseReleaseNotes(markdown: string): ReleaseNotes {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  let version = "";
  let started = false;
  let title = "";
  let bullets: string[] = [];
  const sections: ReleaseNoteSection[] = [];

  const flush = () => {
    if (!title) return;
    sections.push({ title: plain(title), bullets: bullets.map(plain).filter(Boolean) });
    title = "";
    bullets = [];
  };

  for (const line of lines) {
    if (line.startsWith("## ")) {
      if (started) break;
      started = true;
      version = plain(line.slice(3));
      continue;
    }
    if (!started) continue;
    if (line.startsWith("### ")) {
      flush();
      title = line.slice(4);
    } else if (line.startsWith("- ")) {
      if (!title) title = version || "Release notes";
      bullets.push(line.slice(2));
    } else if (/^\s{2,}\S/.test(line) && bullets.length > 0) {
      // Markdown wraps a bullet across indented physical lines. Keep those
      // lines with the bullet instead of silently dropping half the note.
      bullets[bullets.length - 1] += ` ${line.trim()}`;
    }
  }
  flush();

  const source = `${version}\n${sections
    .map((section) => `${section.title}\n${section.bullets.join("\n")}`)
    .join("\n")}`;
  return { version: version || "Unreleased", sections, fingerprint: fingerprint(source) };
}

export const releaseNotes = parseReleaseNotes(changelog);
