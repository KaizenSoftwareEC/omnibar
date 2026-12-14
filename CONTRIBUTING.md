# Contributing to OmniBar

Thanks for helping. Keep changes small, themeable, and secret-safe.

## Setup

- Rust (MSVC toolchain on Windows) + Node.js 20+ (only for the locale
  parity script). Windows for the full GPUI shell.
- No other setup: `cargo run --manifest-path crates/gpui/Cargo.toml` on Windows.

## Recommended harness: Gentle AI

Development on this repo is expected to go through
[Gentle AI](https://github.com/Gentleman-Programming/gentle-ai), the
harness that configures the agent you already use (Claude Code, OpenCode,
Codex, Pi, …) instead of hand-wiring it:

- Install Gentle AI and run its setup for your agent, so development
  follows Organic Driven Development (ODD): feature specs (`S#`) and a
  task logbook under `odd/tasks/`, test-first changes, and reviewable
  Conventional-Commit work units on a feature branch.
- Persistent memory (Engram) and the curated skill registry
  (`.atl/skill-registry.md`) are part of the setup — check prior
  decisions there before re-litigating architecture.
- For codebase exploration, init CodeGraph (`gentle-ai codegraph init`)
  and prefer symbol/call-path queries over broad grepping; each worktree
  needs its own index.
- Optional receipt-driven review (`gentle-ai review assess`) gives a
  bounded native review pass on high-risk changes (delivery, security,
  stored data) before merge.

Plain `cargo` development without the harness still works — the checks
below are the contract either way. PRs are auto-reviewed by CodeRabbit
(`.coderabbit.yaml`); keep the checks green and address its findings
like any other reviewer.

## Checks (must pass before a PR)

```powershell
cargo test -p core     # parsers/model/auth/history — headless, no network
node scripts/check-locales.mjs # en/es locale key parity (106 keys)
cargo fmt --all -- --check
cargo clippy -p core --all-targets -- -D warnings
cargo build --release --manifest-path crates/gpui/Cargo.toml --target x86_64-pc-windows-msvc
```

## Ground rules

- **Never** log, print, or return secrets outside the Rust backend service.
  UI paste fields are write-only for credentials.
- Provider parsers are pure `serde_json::Value -> ProviderSnapshot`
  functions in `crates/core/src/providers.rs` with fixture tests in
  `crates/core/tests/providers.rs`. Add a fixture for any field you
  start/stop reading; endpoints are undocumented and drift.
- Backend behavior (settings, vault, fetch/refresh, login flows, history)
  lives in `crates/service`; the shells in `crates/gpui`
  only adapt UI/events. Keep new backend logic in the service so it stays
  testable and shell-independent.
- UI copy lives ONLY in `crates/gpui/locales/en.json` / `es.json`.
  Add the key to every locale in the same PR and keep
  `node scripts/check-locales.mjs` green. No hardcoded user-facing strings
  in views or tray code.
- Theming goes through the token registry
  (`crates/gpui/assets/themes.json` + `themes.rs`): views consume
  `ThemeTokens`, never raw hex — except preview swatches, which read the
  registry themselves. New theme = token entry in `themes.json` (all
  fields) (+ category lists in `settings.rs` if animated/popular).
- Cards stay alphabetically ordered by provider (Antigravity, Claude,
  Codex, Kimi) and only configured providers appear — enforced by
  `configured_panel_snapshots` in `core`.
- Conventional Commits (`feat:`, `fix:`, `docs:`, `test:`, `chore:`), no
  AI-attribution trailers.

## Reporting bugs

Include: OmniBar version, Windows version, provider affected, the sanitized
status chip shown (e.g. `SESSION EXPIRED`), and — if you must share panel
data — redacted percentages only. Never attach tokens or raw responses.
