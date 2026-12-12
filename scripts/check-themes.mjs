// Theme contract guard: every registered theme must exist in themes.css,
// define every required token, and every CSS theme must be registered.
// Run via `npm run themes:check`.
import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const css = readFileSync(join(root, "src/themes.css"), "utf8");
const registry = readFileSync(join(root, "src/themes/registry.ts"), "utf8");

// Keep in sync with the contract comment at the top of src/themes.css.
const REQUIRED = [
  "--bg", "--surface", "--surface-edge", "--text", "--text-dim",
  "--accent", "--accent-2", "--ok", "--warn", "--critical",
  "--bar-track", "--radius", "--bar-h", "--bar-shape",
  "--card-clip", "--font", "--font-display", "--mono",
];

const cssThemes = new Map();
for (const m of css.matchAll(/\[data-theme="([a-z0-9][a-z0-9-]*)"\]\s*\{([^}]*)\}/g)) {
  cssThemes.set(m[1], m[2]);
}
const registryIds = [...registry.matchAll(/\{\s*id:\s*"([a-z0-9][a-z0-9-]*)"/g)].map((m) => m[1]);

let failed = false;
for (const id of registryIds) {
  const block = cssThemes.get(id);
  if (!block) {
    console.error(`[${id}] registered but missing [data-theme="${id}"] block in themes.css`);
    failed = true;
    continue;
  }
  const missing = REQUIRED.filter((tok) => !block.includes(`${tok}:`));
  if (missing.length) {
    console.error(`[${id}] missing tokens: ${missing.join(", ")}`);
    failed = true;
  } else {
    console.log(`[${id}] OK — all ${REQUIRED.length} tokens`);
  }
}
for (const id of cssThemes.keys()) {
  if (!registryIds.includes(id)) {
    console.error(`[${id}] in themes.css but not registered in src/themes/registry.ts`);
    failed = true;
  }
}
if (failed) process.exit(1);
console.log(`Theme contract OK (${registryIds.length} themes)`);
