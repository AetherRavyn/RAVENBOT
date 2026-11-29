import type { CitationAnchor } from "$lib/types";

export const MAX_CITATION_ANCHORS = 64;

function integer(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value);
}

/** A UTF-16 offset must not split an astral character's surrogate pair. */
function surrogateBoundary(text: string, offset: number): boolean {
  const before = text.charCodeAt(offset - 1);
  const after = text.charCodeAt(offset);
  return !(before >= 0xd800 && before <= 0xdbff && after >= 0xdc00 && after <= 0xdfff);
}

/**
 * Validate persisted anchors and move their source indexes onto the final,
 * normalized source list. Exact duplicates collapse; the result is ordered by
 * source position so rendering never depends on backend array order.
 */
export function resolveCitationAnchors(
  value: unknown,
  text: string,
  sourceIndexMap: ReadonlyMap<number, number>,
): CitationAnchor[] {
  if (typeof text !== "string" || !Array.isArray(value)) return [];

  const out: CitationAnchor[] = [];
  const seen = new Set<string>();
  for (const raw of value) {
    if (out.length >= MAX_CITATION_ANCHORS) break;
    if (!raw || typeof raw !== "object" || Array.isArray(raw)) continue;
    const candidate = raw as Record<string, unknown>;
    const originalSourceIndex = candidate.source_index;
    const start = candidate.start;
    const end = candidate.end;
    if (!integer(originalSourceIndex) || !integer(start) || !integer(end)) continue;
    if (originalSourceIndex < 0 || start < 0 || end <= start || end > text.length) continue;

    const sourceIndex = sourceIndexMap.get(originalSourceIndex);
    if (!integer(sourceIndex) || sourceIndex < 0) continue;
    if (!surrogateBoundary(text, start) || !surrogateBoundary(text, end)) continue;

    const key = `${sourceIndex}:${start}:${end}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ source_index: sourceIndex, start, end });
  }

  out.sort((a, b) => a.start - b.start || a.end - b.end || a.source_index - b.source_index);
  return out;
}
