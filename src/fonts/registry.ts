/**
 * Central font registry (mirrors Gentle Shell's font slots, adapted to the
 * web stack): one Interface font + one Mono font, each a curated stack of
 * widely available system families. The backend settings validator keeps
 * the same id lists in src-tauri/src/main.rs (AppSettings::normalized).
 */
export interface FontOption {
  id: string;
  label: string;
  stack: string;
}

export const UI_FONT_OPTIONS: readonly FontOption[] = [
  { id: "system", label: "Segoe UI (system)", stack: '"Segoe UI", system-ui, sans-serif' },
  { id: "rounded", label: "Verdana", stack: "Verdana, Geneva, sans-serif" },
  { id: "serif", label: "Georgia", stack: 'Georgia, "Times New Roman", serif' },
  { id: "compact", label: "Tahoma", stack: "Tahoma, Geneva, sans-serif" },
  { id: "mono", label: "Consolas (monospaced)", stack: '"Consolas", "Lucida Console", monospace' },
];

export const MONO_FONT_OPTIONS: readonly FontOption[] = [
  { id: "consolas", label: "Consolas", stack: '"Consolas", "Lucida Console", monospace' },
  { id: "cascadia", label: "Cascadia Code", stack: '"Cascadia Code", Consolas, monospace' },
  { id: "courier", label: "Courier New", stack: '"Courier New", Courier, monospace' },
  { id: "lucida", label: "Lucida Console", stack: '"Lucida Console", Monaco, monospace' },
];

export function fontStack(options: readonly FontOption[], id: string | undefined): string {
  return options.find((o) => o.id === id)?.stack ?? options[0].stack;
}

/** Resolve a stored setting: curated option id, else an installed family name. */
export function resolveFontStack(
  options: readonly FontOption[],
  value: string | undefined,
  generic: "sans-serif" | "monospace",
): string {
  const hit = options.find((o) => o.id === value);
  if (hit) return hit.stack;
  const family = value?.trim();
  if (family) return `"${family.replace(/"/g, "")}", ${generic}`;
  return options[0].stack;
}

export function isFontId(options: readonly FontOption[], id: string | null | undefined): boolean {
  return id != null && options.some((o) => o.id === id);
}
