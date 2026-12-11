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
export const THEMES = [
  { id: "glass", label: "Glass Midnight" },
  { id: "eva", label: "EVA Segmented" },
  { id: "terminal", label: "Terminal Console" },
  { id: "vapor", label: "Vapor Slabs" },
  { id: "paper", label: "Paper Brutalist" },
] as const;

export type ThemeId = (typeof THEMES)[number]["id"];

export function isThemeId(v: string): v is ThemeId {
  return THEMES.some((t) => t.id === v);
}
