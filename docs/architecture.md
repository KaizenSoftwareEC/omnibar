# Architecture

OmniBar is a Windows system-tray app showing AI subscription quotas and
balances. One native GPUI process, three GPUI surfaces, one Rust backend
service that owns every secret and every network call. (It replaced the
former Tauri 2 + React shell in the T7–T13 migration; settings/history/
vault files are shared verbatim with that shell.)

## Layers

```
crates/omnibar-core     pure, headless-testable core
  providers.rs            Value -> ProviderSnapshot parsers (fixture-tested)
  auth.rs                 OAuth/PKCE payload builders, token parsing
  history.rs              usage sampling, daily deltas, CSV writer
  model (lib.rs)          ProviderSnapshot, sort order, SecretStore trait,
                          configured_panel_snapshots (display rule)

crates/omnibar-service  platform-agnostic backend (shared by shells)
  AppState                vault store, snapshot cache, settings, history,
                          pending login flows
  settings                AppSettings + normalized + merge-update patch
  snapshot pipeline       fetch/resolve/refresh per provider, stale cache
  login flows             Claude paste-code, Codex/Antigravity loopback,
                          Kimi device polling (tokio tasks, status in state)
  fonts                   installed OS font families

crates/omnibar-gpui     the GPUI shell (only UI; no renderer/IPC)
  main.rs                 panel + detail pages, tray/window ops, Shell state
  settings.rs             sidebar Settings window (Proveedores/Apariencia/General)
  widget.rs               fixed widget bar + worst-provider sparkline
  tray.rs / autostart.rs  tray-icon tray (poll thread -> GPUI loop), HKCU Run toggle
  themes.rs + themes.json 47-theme token registry (generated from the former CSS blocks)
  scene.rs                painted scenes (Aurora ported to GPUI canvas)
  charts.rs               24h trend canvas, sparkline, weekday labels
  i18n.rs + locales/      shared ES/EN dictionaries (embedded at build time)
  text_input.rs           minimal masked text field (paste support)
  assets/                 tray icon + provider mark PNGs
```

## Surfaces

| Surface | Window behavior |
|---|---|
| Panel | 320×520 fixed, frameless (transparent titlebar, themed 8px radius+border). Tray click toggles it; spawns flush at the detected taskbar corner of the tray icon's monitor. Overview cards (configured providers only, alphabetical); click a card for its detail page (quota windows, balances, 24h trend, 7-day bars, CSV export). |
| Widget bar | 288×72 fixed, frameless, draggable (click suppressed after >6px drags). Per-provider mini segments AN/CL/CO/KI, worst-provider line + 24h sparkline. Click opens the panel. |
| Settings | 760×560, resizable, native decorations. Sidebar: Proveedores (configured list, add-provider picker, paste-key + login forms with polling) / Apariencia (47 theme previews, OS font pickers) / General (language, interval, threshold, per-surface startup toggles, autostart). |

Tray menu: Show/hide panel, Widget bar (checked), Refresh now, Autostart
(checked), Settings, Quit — localized, rebuilt on language/startup changes.
Tooltip shows the worst remaining quota. The app is single-instance (named
mutex on Windows) and lives tray-only between surfaces
(`QuitMode::Explicit`); startup visibility follows the per-surface toggles.

## Security model

- Single process: secrets are written to the OS credential vault by the
  service and read back only inside Rust. No renderer exists to leak to.
- Provider parsers are pure functions over JSON; errors surface as typed
  snapshot statuses, never raw responses.
- No telemetry, no analytics, no third-party network calls. See
  [SECURITY.md](../SECURITY.md) and [PRIVACY.md](../PRIVACY.md).

## Sync between surfaces

All surfaces share one `AppState` in-process. Settings changes persist via
`settings_update` and every open view re-reads theme/language on its next
render (periodic publish also pushes fresh snapshots + language to open
panel/widget views and rebuilds the tray menu/tooltip). History is sampled
in the service on every successful refresh and read by the detail charts.

## Refresh

Default every 5 minutes (configurable 1–1440) per configured provider, with
last-known-good stale data on transient failures and one token-refresh retry
on 401/403. See docs/providers.md for per-provider sources.
