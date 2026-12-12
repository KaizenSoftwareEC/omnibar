// Parity guard: every locale must define exactly the same keys as en.json.
// Run via `node scripts/check-locales.mjs`. Fails the build when a language drifts.
import { readFileSync, readdirSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const dir = join(dirname(fileURLToPath(import.meta.url)), "..", "crates", "omnibar-gpui", "locales");

function flatten(obj, prefix = "", out = new Set()) {
  for (const [k, v] of Object.entries(obj)) {
    const key = prefix ? `${prefix}.${k}` : k;
    if (v && typeof v === "object") flatten(v, key, out);
    else out.add(key);
  }
  return out;
}

const files = readdirSync(dir).filter((f) => f.endsWith(".json")).sort();
const locales = Object.fromEntries(
  files.map((f) => [f.replace(/\.json$/, ""), flatten(JSON.parse(readFileSync(join(dir, f), "utf8")))]),
);

const base = locales.en;
let failed = false;
for (const [lng, keys] of Object.entries(locales)) {
  const missing = [...base].filter((k) => !keys.has(k));
  const extra = [...keys].filter((k) => !base.has(k));
  if (missing.length || extra.length) {
    failed = true;
    console.error(`[${lng}] missing: ${missing.join(", ") || "-"} | extra: ${extra.join(", ") || "-"}`);
  } else {
    console.log(`[${lng}] OK — ${keys.size} keys`);
  }
}
if (failed) process.exit(1);
console.log("Locale parity OK");
