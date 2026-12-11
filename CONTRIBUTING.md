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
- UI theming goes through CSS custom properties in `src/themes.css`
  (three layers: primitives → semantic → components). No hardcoded colors in
  components; new themes are new token blocks.
- Cards stay alphabetically ordered by provider (Antigravity, Claude, Codex,
  Kimi) — enforced in both Rust and TypeScript.
- Conventional Commits (`feat:`, `fix:`, `docs:`, `test:`, `chore:`), no
  AI-attribution trailers.

## Reporting bugs

Include: OmniBar version, Windows version, provider affected, the sanitized
status chip shown (e.g. `SESSION EXPIRED`), and — if you must share panel
data — redacted percentages only. Never attach tokens or raw responses.
