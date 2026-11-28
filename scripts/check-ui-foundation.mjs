#!/usr/bin/env node
/**
 * UI foundation gate.
 *
 * The design system is enforced, not suggested. Three rules are hard zeros:
 * no raw hex colors in Svelte styles/inline styles, no !important, and no
 * off-scale text. Native <select> use outside components/ui is allowed only at
 * the counts recorded in the baseline, so existing debt cannot grow.
 *
 * Raw colour literals (hex, Tailwind palette utilities, CSS named colours and
 * numeric rgb/hsl) are also baselined per file and literal. Existing debt is
 * visible, but a component cannot add a new raw colour or increase one without
 * replacing it with a semantic token.
 *
 * Run: node scripts/check-ui-foundation.mjs
 * Update the native-select and raw-colour baselines: --update
 */
import { existsSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const ROOT = process.cwd();
const UI_DIR = "src/lib/components/ui/";
const BASELINE_PATH = "scripts/ui-foundation-baseline.json";
const SCALE = new Set(["11", "12", "13", "14", "16", "18", "20", "24"]);
const RAW_COLOUR_NAMES = "red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose|slate|gray|zinc|neutral|stone";
const RAW_TAILWIND_COLOUR = new RegExp(
  `(?:bg|text|border|ring|fill|stroke|from|to|via|shadow|outline|decoration|accent|caret)-(?:black|white|(?:${RAW_COLOUR_NAMES})-(?:950|[1-9]00|50))(?:\\/\\d+)?`,
  "g",
);
const RAW_CSS_COLOUR = new RegExp(
  `(?:color|background(?:-color)?|border(?:-color)?|fill|stroke|outline-color|caret-color)\\s*:\\s*(?:black|white|${RAW_COLOUR_NAMES})(?=[;\\s}])`,
  "g",
);
const RAW_FUNCTION_COLOUR = /\b(?:rgb|rgba|hsl|hsla)\(\s*\d/g;

function walk(dir, out = []) {
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) walk(full, out);
    else if (entry.endsWith(".svelte")) out.push(full);
  }
  return out;
}

const files = walk("src");
const rawHex = [];
const important = [];
const offScaleText = [];
const nativeSelect = {};
const rawColors = {};

function bumpColour(file, literal) {
  rawColors[file] ??= {};
  rawColors[file][literal] = (rawColors[file][literal] ?? 0) + 1;
}

for (const file of files) {
  const src = readFileSync(file, "utf8");
  const styleBlocks = [...src.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)]
    .map((match) => match[1])
    .join("\n");
  const inlineStyles = [...src.matchAll(/\bstyle=(?:"([^"]*)"|\{([^}]*)\})/g)]
    .map((match) => match[1] || match[2])
    .join("\n");
  const styled = `${styleBlocks}\n${inlineStyles}`;

  for (const match of src.matchAll(/#(?:[0-9a-fA-F]{3,4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})\b/g)) {
    bumpColour(file, match[0].toLowerCase());
  }
  RAW_TAILWIND_COLOUR.lastIndex = 0;
  for (const match of src.matchAll(RAW_TAILWIND_COLOUR)) {
    bumpColour(file, match[0]);
  }
  RAW_CSS_COLOUR.lastIndex = 0;
  for (const match of styled.matchAll(RAW_CSS_COLOUR)) {
    bumpColour(file, match[0].replace(/\s+/g, " "));
  }
  RAW_FUNCTION_COLOUR.lastIndex = 0;
  for (const match of styled.matchAll(RAW_FUNCTION_COLOUR)) {
    bumpColour(file, match[0]);
  }

  for (const match of styled.matchAll(/#(?:[0-9a-fA-F]{3,4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})\b/g)) {
    rawHex.push(`${file}: ${match[0]}`);
  }
  if (/!important\b/.test(src)) important.push(file);
  for (const match of src.matchAll(/text-\[(\d+(?:\.\d+)?)px\]/g)) {
    if (!SCALE.has(String(parseFloat(match[1])))) {
      offScaleText.push(`${file}: text-[${match[1]}px]`);
    }
  }
  if (!file.startsWith(UI_DIR)) {
    const count = (src.match(/<select\b/g) || []).length;
    if (count > 0) nativeSelect[file] = count;
  }
}

const baseline = existsSync(BASELINE_PATH)
  ? JSON.parse(readFileSync(BASELINE_PATH, "utf8"))
  : { nativeSelect: {} };
const previous = baseline.nativeSelect ?? {};
const previousRawColors = baseline.rawColors ?? {};
const nativeSelectGrowth = [];
for (const [file, count] of Object.entries(nativeSelect)) {
  const allowed = previous[file] ?? 0;
  if (count > allowed) {
    nativeSelectGrowth.push(
      `${file}: ${count} native <select> (baseline ${allowed})`,
    );
  }
}

const rawColorGrowth = [];
for (const [file, literals] of Object.entries(rawColors)) {
  for (const [literal, count] of Object.entries(literals)) {
    const allowed = previousRawColors[file]?.[literal] ?? 0;
    if (count > allowed) {
      rawColorGrowth.push(
        `${file}: ${literal} ×${count} (baseline ${allowed})`,
      );
    }
  }
}

const issues = [];
if (rawHex.length) {
  issues.push(`Raw hex colors in Svelte styles:\n  ${rawHex.join("\n  ")}`);
}
if (important.length) {
  issues.push(`!important is not allowed:\n  ${important.join("\n  ")}`);
}
if (offScaleText.length) {
  issues.push(`Off-scale text sizes:\n  ${offScaleText.join("\n  ")}`);
}
if (nativeSelectGrowth.length) {
  issues.push(
    `Native <select> outside components/ui grew beyond baseline:\n  ${nativeSelectGrowth.join("\n  ")}`,
  );
}
if (rawColorGrowth.length) {
  issues.push(
    `Raw color literals grew beyond baseline:\n  ${rawColorGrowth.join("\n  ")}`,
  );
}

if (process.argv.includes("--update")) {
  writeFileSync(
    BASELINE_PATH,
    `${JSON.stringify({ nativeSelect, rawColors }, null, 2)}\n`,
  );
  console.log(
    `Updated ${BASELINE_PATH} (${Object.keys(nativeSelect).length} select files, ` +
      `${Object.keys(rawColors).length} raw-color files).`,
  );
  process.exit(0);
}

if (issues.length) {
  console.error("UI foundation gate failed.\n");
  console.error(issues.join("\n\n"));
  console.error(
    "\nUse design tokens (var(--…)), the text scale, and components/ui. " +
      "Only the native-select baseline can be refreshed with --update.",
  );
  process.exit(1);
}

console.log(
  `UI foundation OK (${files.length} Svelte files, 0 raw hex, 0 !important, ` +
    `0 off-scale text, native selects within baseline, 0 new raw colors).`,
);
