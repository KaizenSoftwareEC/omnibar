# Changelog

All notable changes to OmniBar are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
aims to follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Development history before this changelog existed lives in
[`odd/tasks/omnibar.md`](odd/tasks/omnibar.md) (L1–L59 and counting).

## [Unreleased]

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
- Usage history sampling with 24h trend, last-7-days deltas, and history
  download (CSV).
- Frameless themed windows (transparent background, themed 8px radius):
  tray-icon click toggles the panel, which spawns flush at the taskbar corner.
- Open-source project scaffolding: issue/PR templates, conduct/security
  policies, docs/ (quickstart, architecture, providers, releases).

### Changed

- Migration completed: the Tauri 2 + React shell was replaced by the GPUI
  shell over a shared `omnibar-service` backend (same settings, history and
  credential-vault files). Distribution is now a portable zip built by
  `scripts/build-windows.ps1` (Inno Setup script in `packaging/`).
