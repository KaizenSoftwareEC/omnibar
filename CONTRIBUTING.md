# Contributing to OmniBar

Thanks for helping. Keep changes small, themeable, and secret-safe.

## Setup

- Rust (MSVC toolchain on Windows) + Node.js 20+ (only for the locale
  parity script). Windows for the full GPUI shell.
- No other setup: `cargo run -p omnibar-gpui` on Windows.

## Checks (must pass before a PR)

```powershell
cargo test -p omnibar-core     # parsers/model/auth/history — headless, no network
node scripts/check-locales.mjs # en/es locale key parity (106 keys)
cargo fmt --all -- --check
cargo clippy -p omnibar-core --all-targets -- -D warnings
cargo build --release -p omnibar-gpui --target x86_64-pc-windows-msvc
```

## Ground rules

- **Never** log, print, or return secrets outside the Rust backend service.
  UI paste fields are write-only for credentials.
- Provider parsers are pure `serde_json::Value -> ProviderSnapshot`
  functions in `crates/omnibar-core/src/providers.rs` with fixture tests in
  `crates/omnibar-core/tests/providers.rs`. Add a fixture for any field you
  start/stop reading; endpoints are undocumented and drift.
- Backend behavior (settings, vault, fetch/refresh, login flows, history)
  lives in `crates/omnibar-service`; the shells in `crates/omnibar-gpui`
  only adapt UI/events. Keep new backend logic in the service so it stays
  testable and shell-independent.
- UI copy lives ONLY in `crates/omnibar-gpui/locales/en.json` / `es.json`.
  Add the key to every locale in the same PR and keep
  `node scripts/check-locales.mjs` green. No hardcoded user-facing strings
  in views or tray code.
- Theming goes through the token registry
  (`crates/omnibar-gpui/assets/themes.json` + `themes.rs`): views consume
  `ThemeTokens`, never raw hex — except preview swatches, which read the
  registry themselves. New theme = token entry in `themes.json` (all
  fields) (+ category lists in `settings.rs` if animated/popular).
- Cards stay alphabetically ordered by provider (Antigravity, Claude,
  Codex, Kimi) and only configured providers appear — enforced by
  `configured_panel_snapshots` in `omnibar-core`.
- Conventional Commits (`feat:`, `fix:`, `docs:`, `test:`, `chore:`), no
  AI-attribution trailers.

## Reporting bugs

Include: OmniBar version, Windows version, provider affected, the sanitized
status chip shown (e.g. `SESSION EXPIRED`), and — if you must share panel
data — redacted percentages only. Never attach tokens or raw responses.
