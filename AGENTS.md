# OmniBar — Agent Guide

Windows tray app (GPUI + Rust, single native binary, no WebView) showing AI
provider quota/balance for Antigravity, Claude, Codex, Kimi (Remote) and
OpenCode (Local: pure local Go/Console limits + usage stats on Windows/WSL,
no keys imported). Read
[CONTRIBUTING.md](CONTRIBUTING.md) for ground rules before writing code;
this file is the map.

## Commands

| Task | Command |
|---|---|
| Desktop dev (Windows) | `cargo run --manifest-path crates/gpui/Cargo.toml` |
| Portable package | `.\scripts\build-windows.ps1` → `target\package\OmniBar-GPUI-windows.zip` |
| Core tests | `cargo test -p core` (headless, no network) |
| Locale parity | `node scripts/check-locales.mjs` |
| Rust fmt/clippy | `cargo fmt --all -- --check`, `cargo clippy -p core --all-targets -- -D warnings` |
| Windows cross-compile (Linux/WSL) | Docker image `omnibar-xwin` → `GPUI_SHADERS_DIR=<fxc .cso dir> cargo xwin build --release --manifest-path crates/gpui/Cargo.toml --target x86_64-pc-windows-msvc` (see docs/quickstart.md) |

## Architecture in one paragraph

One Rust process, three crates. `crates/core` is pure model/parsers/
auth payloads/history (fixture-tested). `crates/service` owns ALL
secrets (OS Credential Manager via `keyring`), ALL network requests,
settings (`settings.json`), history (`history.jsonl`), token refresh and the
OAuth/device login flows. `crates/gpui` is the only shell: tray
(panel spawn flush at the detected taskbar corner), frameless panel with
per-provider detail pages (24h trend, 7-day bars, CSV export), fixed widget
bar, and the sidebar Settings window — all views read the service's
sanitized `ProviderSnapshot`s in-process; there is no renderer/IPC layer.
Themes are a generated token registry (`assets/themes.json`, from the
Gentle Shell catalog) parsed once at runtime; the Aurora scene is ported to GPUI
canvas in `src/scene.rs`, other animated themes paint their static sky
gradient for now.

## Invariants (do not break)

- **Secrets never leave the service**: no UI surface reads stored
  credentials back; login/paste flows are write-only for secrets. Local
  connectors never export or store tool credentials at all: OpenCode reads
  only local `usage/limits` + `stats`, detects on explicit click, and on
  background refresh queries only already-running WSL distros. No logging
  of tokens/responses (see SECURITY.md, AI_POLICY.md).
- **Alphabetical provider order** (Antigravity, Claude, Codex, Kimi,
  OpenCode) via `configured_panel_snapshots` in core; only *configured*
  providers appear in panel/widget/provider rows (`auth_required` is
  filtered there).
- **UI copy only via locale keys** in `crates/gpui/locales/en.json`
  + `es.json`; add to both in the same change or
  `node scripts/check-locales.mjs` fails. No hardcoded strings in views/tray.
- **Theming via tokens only**: views consume `ThemeTokens` from the
  registry (`themes.rs`); preview swatches read the registry per-theme.
  New theme = full token entry in `themes.json` (+ category in settings).
- **Frameless panel/widget**: transparent window background, custom
  titlebar (panel closeOnly = hide to tray via tray toggle), 8px themed
  radius; the visible contour is the themed border. Settings is frameless
  too (custom titlebar, native resize frame kept); on Windows `shell.rs`
  clears the DWM border (`hide_native_border`) — roots must paint an
  opaque theme bg under the scene canvas or the desktop shows through.
- Conventional Commits, no AI-attribution trailers.

## Where things live

- Settings/persistence: backend `settings.json` (app config dir
  `%APPDATA%\dev.omnibar.app\`), samples in `history.jsonl` (30-day
  retention, 1-min dedupe) — owned by `service`, shared verbatim
  stable across versions.
- Themes: `crates/gpui/assets/themes.json` (generated from the Gentle
  Shell catalog: token blocks + scene/sky metadata) + `themes.rs`;
  scenes in `src/scene.rs` (Aurora ported; rest static-sky fallback).
- Icons: tray icon `assets/icon.png`; provider marks
  `assets/providers/*.svg` (normalized to `24×24` with an 18-unit visible
  height centered at `y=12`; full-color marks via cached resvg `img()`,
  monochrome Kimi K/OpenCode via theme-tinted `svg().data()`, sources in
  NOTICE.md).
- Packaging: `scripts/build-windows.ps1` (portable zip),
  `packaging/omnibar.iss` (Inno Setup installer, per-user).
- Feature logbook: `odd/tasks/omnibar.md` (specs S#, tasks T#, log L#).
