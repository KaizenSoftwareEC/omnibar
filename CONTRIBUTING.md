# Contributing to OmniBar

Thanks for helping. Keep changes small, themeable, and secret-safe.

## Setup

- Rust 1.77+, Node.js 20+; Windows for the full Tauri shell
  (Visual Studio Build Tools, WebView2 runtime).
- `npm install`

## Checks (must pass before a PR)

```powershell
cargo test -p omnibar-core   # parsers/model/auth — headless, no network
cargo fmt --all -- --check
npm run i18n:check           # en/es locale key parity (52 keys)
npm run themes:check         # theme token contract (17 tokens × themes)
npm run build                # TypeScript + Vite production build
cargo tauri dev              # manual smoke test on Windows
```

## Ground rules

- **Never** log, print, or return secrets to the frontend. New backend
  commands must be write-only for credentials.
- Provider parsers are pure `serde_json::Value -> ProviderSnapshot`
  functions in `crates/omnibar-core/src/providers.rs` with fixture tests in
  `crates/omnibar-core/tests/providers.rs`. Add a fixture for any field you
  start/stop reading; endpoints are undocumented and drift.
- UI components are centralized in `src/components/ui/` (`Button`, `Select`,
  `Input`, `Chip`, `Card`) plus domain components (`QuotaBar`). Never use
  native-styled controls (`<select>`, native number spinners, unstyled
  buttons) in screens — compose the centralized components instead.
- UI theming goes through CSS custom properties in `src/themes.css`
  (three layers: primitives → semantic → components). Components may ONLY
  use `var(--…)` tokens (no hardcoded colors). New theme = token block in
  `themes.css` (all 17 required tokens) + entry in `src/themes/registry.ts`;
  `npm run themes:check` must pass.
- Cards stay alphabetically ordered by provider (Antigravity, Claude, Codex,
  Kimi) — enforced in both Rust and TypeScript.
- UI copy lives ONLY in `src/locales/en.json` / `es.json` (i18next keys);
  backend `detail`/balance/window labels are keys too. Add the key to every
  locale in the same PR and keep `npm run i18n:check` green. No hardcoded
  user-facing strings in components or Rust tray code.
- Conventional Commits (`feat:`, `fix:`, `docs:`, `test:`, `chore:`), no
  AI-attribution trailers.

## Reporting bugs

Include: OmniBar version, Windows version, provider affected, the sanitized
status chip shown (e.g. `SESSION EXPIRED`), and — if you must share panel
data — redacted percentages only. Never attach tokens or raw responses.
