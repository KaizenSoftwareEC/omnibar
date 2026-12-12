/**
 * Central theme registry — the single source of truth for theme ids/labels.
 *
 * To create a theme:
 * 1. Add a `[data-theme="<id>"]` token block in src/themes.css defining EVERY
 *    required token listed at the top of that file.
 * 2. Add one entry here.
 * 3. Run `npm run themes:check` (fails if registry/CSS drift or tokens miss).
 * Components never change: they only consume var(--…) tokens.
 */
// All themes come from Gentle Shell (gentle-shell-gpui/crates/app/themes/*.json).
export const THEMES = [
  { id: "clay", label: "Clay" },
  { id: "clay-light", label: "Clay Light" },
  { id: "gentle", label: "Gentle" },
  { id: "gentleman-cute", label: "Gentleman Cute" },
  { id: "gentleman-sexy", label: "Gentleman Sexy" },
  { id: "studio", label: "Studio" },
  { id: "studio-light", label: "Studio Light" },
] as const;

export type ThemeId = (typeof THEMES)[number]["id"];

export function isThemeId(v: string): v is ThemeId {
  return THEMES.some((t) => t.id === v);
}
