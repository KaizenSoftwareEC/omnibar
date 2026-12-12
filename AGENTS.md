# OmniBar — Agent Guide

Windows tray app (Tauri 2 + Rust + React/TypeScript) showing AI provider
quota/balance for Antigravity, Claude, Codex, and Kimi. Read
[CONTRIBUTING.md](CONTRIBUTING.md) for ground rules before writing code;
this file is the map.

## Commands

| Task | Command |
|---|---|
| Frontend dev | `npm run dev` (browser demo serves an honest empty state) |
| Desktop dev | `cargo tauri dev` (Windows; WebView2 runtime required) |
| Frontend build | `npm run build` (tsc + Vite → `dist/`) |
| Core tests | `cargo test -p omnibar-core` (headless, no network) |
| Locale parity | `npm run i18n:check` |
| Theme contract | `npm run themes:check` |
| Rust fmt/clippy | `cargo fmt --all -- --check`, `cargo clippy -p omnibar-core --all-targets -- -D warnings` |
| Windows cross-compile (Linux/WSL) | Docker image `omnibar-xwin` → `cargo xwin build --release --target x86_64-pc-windows-msvc` (see docs/quickstart.md) |

## Architecture in one paragraph

The Rust backend (`src-tauri/src/main.rs`) owns **all** secrets (OS
Credential Manager via `keyring`) and **all** network requests. The React
renderer only receives sanitized `ProviderSnapshot`s through Tauri commands
and never sees tokens. Pure parsing/model logic lives in `crates/omnibar-core`
(`providers.rs` parsers are `Value -> ProviderSnapshot` with fixture tests).
Three frameless themed windows share one React app (`?window=` param):
`tray` panel "Resumen" (fixed spawn at the taskbar corner, closeOnly
titlebar), the floating widget bar (draggable, resizable:false), and the
standalone Settings window (the only resizable surface — invisible edge/
corner grips call `startResizeDragging`). Window behavior details:
`src/components/WindowControls.tsx`.

## Invariants (do not break)

- **Secrets never cross to the frontend**: no command returns stored
  credentials; login commands are write-only for secrets. No logging of
  tokens/responses (see SECURITY.md, AI_POLICY.md).
- **Alphabetical provider order** (Antigravity, Claude, Codex, Kimi) in Rust
  (`sort_snapshots`) and TS; only *configured* providers appear in panel/
  widget/getting rows (auth-required snapshots are filtered out).
- **UI copy only via i18next keys** in `src/locales/en.json` + `es.json`
  (backend detail labels are keys too); add to both locales in the same
  change or `i18n:check` fails. No hardcoded strings in components/Rust tray.
- **Theming via tokens only**: components use `var(--…)` from
  `src/themes.css`; new theme = token block + registry entry
  (`src/themes/registry.ts`) or `themes:check` fails.
- **Centralized UI**: use `src/components/ui/` (Button, Select, Input, Chip,
  Card) — never native `<select>`, number spinners, or unstyled buttons.
- **Frameless windows**: `decorations:false` + `transparent:true` +
  `shadow:false`; the visible contour is the themed CSS border (8px Windows
  corner radius, square when maximized). Do not re-enable native frames.
- Conventional Commits, no AI-attribution trailers.

## Where things live

- Settings/persistence: backend `settings.json` (app config dir), mirrored to
  every window via `settings-updated` events; history samples in
  `history.jsonl` (30-day retention).
- Themes/fonts: `src/themes/registry.ts`, `src/themes.css`, `src/fonts/`
  (catalog ids resolve to system families; `list_fonts` enumerates installed
  Windows font families).
- Animated scenes: `src/scenes/` (Gentle Shell ports; static themes render
  no canvas so the CSS `--bg` shows through).
- Feature logbook: `odd/tasks/omnibar.md` (specs S#, tasks T#, log L#).
