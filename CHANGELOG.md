# Changelog

All notable changes to OmniBar are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project
aims to follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Development history before this changelog existed lives in
[`odd/tasks/omnibar.md`](odd/tasks/omnibar.md) (L1–L59 and counting).

## [Unreleased]

### Added

- Tray app with panel (Resumen), floating widget bar, and standalone Settings
  window (Proveedores / Apariencia / General sidebar tabs) on Tauri 2 + React.
- Official-login and pasted-key connections for Antigravity, Claude, Codex,
  and Kimi; secrets live only in the OS credential vault, owned by the Rust
  backend.
- 47 themes (Gentle Shell base themes, animated scenes, and popular schemes)
  with live preview cards, plus UI/mono font pickers including installed
  system font families.
- English/Spanish UI (i18next), per-surface startup toggles (widget/panel),
  low-quota alert threshold, refresh interval setting.
- Usage history sampling with 24h trend, last-7-days deltas, and history
  download (CSV).
- Frameless themed windows: custom titlebar drag, edge/corner resize grips on
  Settings, tray-icon click toggles the panel, no browser context menu.
- Open-source project scaffolding: issue/PR templates, conduct/security
  policies, docs/ (quickstart, architecture, providers, releases).
