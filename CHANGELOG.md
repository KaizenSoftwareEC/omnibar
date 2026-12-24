# Changelog

All notable changes to OmniBar are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
aims to follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Development history before this changelog existed lives in
[`odd/tasks/omnibar.md`](odd/tasks/omnibar.md).

## [Unreleased]

## [1.3.1] - 2026-12-23

### Fixed

- Kimi quota parser now reads the current `/coding/v1/usages` ratio schema
  (`limit_5h`, `limit_month_total` / `limit_month_code`, and `limit_7d`
  only when present on legacy plans) with legacy fields as fallback,
  fixing the bogus weekly 7d bar and showing the monthly quota on new
  Kimi plans.

## [1.3.0] - 2026-12-23

### Removed

- Removed the OpenCode provider and all local Windows/WSL reader logic
  (local limits/stats reader, SQLite `opencode.db` reader, local account
  metadata, free-limit bar, token charts and Remote/Local account picker
  tabs). OmniBar now supports the four cloud API providers: Antigravity,
  Claude, Codex and Kimi. Existing 1.2.x `settings.json` and `history.jsonl`
  entries for OpenCode are ignored and pruned cleanly on upgrade.

### Fixed

- Start with Windows toggle no longer shows a stale cached state that can
  disagree with the tray or registry, and enabling/disabling it now also
  updates Task Manager's StartupApproved entry so Windows actually launches
  the installed executable at sign-in.

## [1.1.3] - 2026-12-14

### Added

- Redesigned Settings appearance: live Reading Desk for interface, panel
  and widget, preview cards for every theme group and widget layout, and
  consistent label-left/control-right rows across Settings.
- Numeric readouts now use the selected mono font across the panel,
  floating widget and Settings.

### Fixed

- Tray tooltip now lists each configured account's worst remaining
  percentage instead of collapsing all providers to one minimum.
- Panel now stays open while interacting with OmniBar and closes only on
  a real left click outside OmniBar, eliminating self-dismissal and
  missed outside clicks.

## [1.1.1] - 2026-12-13

### Fixed

- Kimi weekly window missing from the panel: `limits[]` carries only the
  5h window and the weekly window arrives as `usage` with a reset ~6d20h
  out; its kind is now inferred from the reset horizon (>6h and ≤8d out
  is weekly) instead of assuming 5h and deduplicating it away.

## [1.1.0] - 2026-12-13

### Added

- App update notifications and in-app installer updates: the shell checks
  GitHub Releases, persists notification state across restarts, and only
  launches verified installer assets (Settings → Updates page + banner).

### Fixed

- Kimi weekly quota window was mislabeled as "5 horas": `limits[]` windows
  now carry real `window_seconds` with canonical `5h`/`7d` ids, `usage`/
  `totalQuota` aggregates are deduplicated against them, and the weekly
  window sorts first — same order as Antigravity (7 días arriba, 5 horas
  abajo).

### Added

- Tray app with panel (Resumen), floating widget bar, and standalone Settings
  window (Proveedores / Apariencia / General sidebar tabs), now on a native
  GPUI (Rust) shell — single binary, no WebView.
- Official-login and pasted-key connections for Antigravity, Claude, Codex,
  and Kimi; secrets live only in the OS credential vault, owned by the Rust
  backend.
- 47 themes (Gentle Shell base themes, animated scenes, and popular schemes)
  with live preview cards, plus UI/mono font pickers including installed
  system font families.
- English/Spanish UI (shared locale dictionaries), per-surface startup toggles (widget/panel),
  low-quota alert threshold, refresh interval setting.
- Multi-account support (ROADMAP §4): up to 10 accounts per provider with
  labels, rename/delete (with confirmation), and OAuth/API-key badges.
  Existing single credentials migrate transparently as the "default"
  account; secrets stay per-account in the OS vault (split across two
  entries when large). Panel, detail pages, widget, history, pace and
  alerts are all account-aware.
- Pace/burndown (ROADMAP §7): per-window pace state (ahead/on-track/
  behind) from the app's own sampled history, projected exhaustion vs
  reset, and weekday daily targets for monthly quotas — shown in the
  provider detail page, with predictive pace alerts (once per reset
  cycle) through the §1 alert channels.
- Fase 3 quick wins (ROADMAP §3/§9): local panel shortcuts (Ctrl+1-9,
  Ctrl+R), recordable global hotkeys for toggling the panel and cycling
  providers (off by default), headless `omnibar --status` JSON CLI with
  0/1/2 exit codes, system-language seeding on first launch, diagnostics
  export (redacted log tail) with open-logs-folder, and portable
  preferences export/import as JSON.
- Panel display options (ROADMAP §6): per-window reset captions with
  countdown or clock format, minimal detail mode (short/weekly windows
  only), used-vs-remaining bars with threshold markers, balance/spend
  visibility toggles, and Detailed/Compact overview layouts with a
  max-providers cap (1-6).
- Refresh cadence controls (ROADMAP §5): discrete Manual/1/2/5/15/30 min
  intervals (legacy free-form values snap to the nearest choice), low-power
  cap of 30 min, adaptive 1-min polling while recently active, and optional
  refresh when the panel opens. The scheduler is due-based, so cadence
  changes apply live.
- Complete low-quota alerts (ROADMAP §1): red tray icon while a provider is
  below threshold, Windows toast + optional sound + on-screen overlay,
  per-window (5h/weekly) and per-provider (Global/Custom/Off) thresholds,
  next-reset warnings, exhausted/restored events, and credential-expiry
  warnings (7 days, stamped at token store time). Edge-triggered: alerts
  fire on transitions only, and stale/non-OK snapshots never alert.
- Usage history sampling with 24h trend, last-7-days deltas, and history
  download (CSV).
- Frameless themed windows (transparent background, themed 8px radius):
  tray-icon click toggles the panel, which spawns flush at the taskbar corner.
- Open-source project scaffolding: issue/PR templates, conduct/security
  policies, docs/ (quickstart, architecture, providers, releases).

### Changed

- Native GPUI shell over the shared `service` backend (settings,
  history and credential-vault files in the OS app-config dir).
  Distribution is a portable zip built by `scripts/build-windows.ps1`
  (Inno Setup script in `packaging/`).
