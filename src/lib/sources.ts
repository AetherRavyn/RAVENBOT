/** Defensive display-layer normalization for persisted and live citation data. */
export interface WebSource {
  url: string;
  title: string;
  snippet?: string;
  provider?: string;
}

const MAX_SOURCES = 10;
const MAX_CANDIDATES = 100;
const MAX_URL_CHARS = 2_000;
const MAX_TITLE_CHARS = 300;
const MAX_SNIPPET_CHARS = 1_000;
const MAX_PROVIDER_CHARS = 40;

function clip(text: string, max: number): string {
  const chars = Array.from(text);
  return chars.length <= max ? text : `${chars.slice(0, max).join("")}…`;
}

function blockedIpv4(a: number, b: number, c: number, d: number): boolean {
  if (a === 169 && b === 254) return true;
  if (a === 0 && b === 0 && c === 0 && d === 0) return true;
  if (a === 255 && b === 255 && c === 255 && d === 255) return true;
  return (
    (a === 192 && b === 0 && c === 2) ||
    (a === 198 && b === 51 && c === 100) ||
    (a === 203 && b === 0 && c === 113)
  );
}

function embeddedIpv4(host: string): [number, number, number, number] | null {
  const decodePair = (tail: string): [number, number, number, number] | null => {
    const parts = tail.split(":");
    if (
      parts.length !== 2 ||
      !/^[0-9a-f]{1,4}$/i.test(parts[0]) ||
      !/^[0-9a-f]{1,4}$/i.test(parts[1])
    ) {
      return null;
    }
    const high = Number.parseInt(parts[0], 16);
    const low = Number.parseInt(parts[1], 16);
    return [high >> 8, high & 0xff, low >> 8, low & 0xff];
  };
  if (host.startsWith("::ffff:")) {
    const mapped = decodePair(host.slice(7));
    if (mapped) return mapped;
  }
  return host.startsWith("::") ? decodePair(host.slice(2)) : null;
}

function parseWebUrl(raw: string): URL | null {
  const url = raw.trim();
  if (!url || Array.from(url).length > MAX_URL_CHARS || /[\s\u0000-\u001f\u007f]/.test(url)) {
    return null;
  }
  const lower = url.toLowerCase();
  const authority = (lower.startsWith("https://") ? lower.slice(8) : lower.startsWith("http://") ? lower.slice(7) : "")
    .split(/[/?#]/, 1)[0];
  if (!authority || url.includes("\\")) return null;
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return null;
    if (parsed.username || parsed.password) return null;
    const host = parsed.hostname.toLowerCase().replace(/^\[|\]$/g, "").replace(/\.$/, "");
    if (
      [
        "metadata.google.internal",
        "metadata",
        "instance-data",
        "instance-data.ec2.internal",
      ].includes(host)
    ) {
      return null;
    }
    if (/^\d+\.\d+\.\d+\.\d+$/.test(host)) {
      const [a, b, c, d] = host.split(".").map(Number);
      if (blockedIpv4(a, b, c, d)) return null;
    }
    if (host.includes(":")) {
      const first = Number.parseInt(host.split(":")[0] || "0", 16);
      const embedded = embeddedIpv4(host);
      if (
        host === "::" ||
        host === "fd00:ec2::254" ||
        (first >= 0xfe80 && first <= 0xfebf) ||
        host.startsWith("2001:db8:") ||
        (embedded && blockedIpv4(...embedded))
      ) {
        return null;
      }
    }
    if (Array.from(parsed.href).length > MAX_URL_CHARS) return null;
    return parsed;
  } catch {
    return null;
  }
}

/** Validate and canonicalize a URL immediately before it reaches the opener. */
export function validatedSourceUrl(raw: unknown): string | null {
  return typeof raw === "string" ? (parseWebUrl(raw)?.href ?? null) : null;
}

export type OpenSourceHandler = (url: string) => void | Promise<void>;

/**
 * The single opener boundary for source chips and inline citation endpoints.
 *
 * A caller may supply the view's opener, but it only ever receives a validated,
 * canonical HTTP(S) URL. The platform opener remains the safe default.
 */
export async function openSource(rawUrl: unknown, onOpen?: OpenSourceHandler): Promise<boolean> {
  const url = validatedSourceUrl(rawUrl);
  if (!url) return false;
  try {
    if (onOpen) await onOpen(url);
    else {
      const { openUrl } = await import("@tauri-apps/plugin-opener");
      await openUrl(url);
    }
    return true;
  } catch (error) {
    console.error("Failed to open source:", error);
    return false;
  }
}

export function sourceKey(url: string): string {
  const parsed = parseWebUrl(url);
  if (!parsed) return url;
  parsed.hash = "";
  return parsed.href;
}

export interface NormalizedSources {
  sources: WebSource[];
  /** Original candidate index → final deduplicated source index. */
  sourceIndexMap: Map<number, number>;
}

/**
 * Accept only bounded HTTP(S) objects, deduplicated in first-seen order.
 *
 * The index map is kept alongside the display list so persisted citation
 * anchors can follow sources that were dropped or merged during normalization.
 */
export function normalizeSourcesWithMap(value: unknown): NormalizedSources {
  const out: WebSource[] = [];
  const sourceIndexMap = new Map<number, number>();
  if (!Array.isArray(value)) return { sources: out, sourceIndexMap };

  const positions = new Map<string, number>();
  const candidates = value.slice(0, MAX_CANDIDATES);
  for (let originalIndex = 0; originalIndex < candidates.length; originalIndex += 1) {
    const raw = candidates[originalIndex];
    if (!raw || typeof raw !== "object") continue;
    const candidate = raw as Record<string, unknown>;
    if (typeof candidate.url !== "string") continue;
    const parsed = parseWebUrl(candidate.url);
    if (!parsed) continue;
    const url = parsed.href;
    const key = sourceKey(url);
    const title =
      typeof candidate.title === "string" && candidate.title.trim()
        ? candidate.title.trim()
        : url;
    const snippet =
      typeof candidate.snippet === "string" && candidate.snippet.trim()
        ? clip(candidate.snippet.trim(), MAX_SNIPPET_CHARS)
        : undefined;
    const provider =
      typeof candidate.provider === "string" && candidate.provider.trim()
        ? clip(candidate.provider.trim(), MAX_PROVIDER_CHARS)
        : undefined;
    const existingIndex = positions.get(key);
    if (existingIndex !== undefined) {
      sourceIndexMap.set(originalIndex, existingIndex);
      const existing = out[existingIndex];
      if (existing.title === existing.url && title !== url) existing.title = clip(title, MAX_TITLE_CHARS);
      if (!existing.snippet && snippet) existing.snippet = snippet;
      if (!existing.provider && provider) existing.provider = provider;
      continue;
    }
    if (out.length >= MAX_SOURCES) continue;
    positions.set(key, out.length);
    sourceIndexMap.set(originalIndex, out.length);
    out.push({
      url,
      title: clip(title, MAX_TITLE_CHARS),
      ...(snippet ? { snippet } : {}),
      ...(provider ? { provider } : {}),
    });
  }
  return { sources: out, sourceIndexMap };
}

/** Accept only bounded HTTP(S) objects, deduplicated in first-seen order. */
export function normalizeSources(value: unknown): WebSource[] {
  return normalizeSourcesWithMap(value).sources;
}
