# Architecture

OmniBar is a Windows system-tray app showing AI subscription quotas and
balances. One React frontend, three frameless windows, one Rust backend that
owns every secret and every network call.

## Layers

```
crates/omnibar-core     pure, headless-testable core
  providers.rs            Value -> ProviderSnapshot parsers (fixture-tested)
  auth.rs                 OAuth/PKCE payload builders, token parsing
  history.rs              usage sampling, retention/pruning
  model (lib.rs)          ProviderSnapshot, sort order, SecretStore trait

src-tauri/src/main.rs   backend: commands, tray, windows, polling
  keyring vault           secrets at rest (OS Credential Manager)
  fetch per provider      official APIs only; 401/403 → one refresh retry
  settings.json           language/theme/fonts/intervals (app config dir)
  history.jsonl           sanitized samples (30-day retention)

src/                    React + i18next renderer (one app, ?window= surfaces)
  components/ui           Button/Select/Input/Chip/Card (only controls)
  themes.css + registry   47 themes as CSS token blocks + preview cards
  scenes/                 Gentle Shell animated backgrounds (Canvas2D)
```

## Surfaces (same frontend bundle)

| Surface | Window | Behavior |
|---|---|---|
| Panel "Resumen" | `panel` 320×640, fixed | Tray-click toggles it; spawns flush at the taskbar corner of the tray icon's monitor; overview + per-provider pager pages; **only configured providers** are listed |
| Widget bar | `widget` 288×72, fixed | Floating strip with per-provider segments; click opens panel; drag ≥6px moves it; spawns at the taskbar corner |
| Settings | `settings` 1280×860, resizable | Sidebar tabs: Proveedores / Apariencia / General; full window controls; invisible edge/corner grips resize it |

All three windows: `decorations:false`, `transparent:true`, `shadow:false` —
the visible contour is the themed CSS border (Windows' default 8px radius,
square when maximized). System-tray menu: Refresh, Settings, widget toggle,
autostart toggle, Quit.

## Security model

- The renderer **never** receives secrets. Pasted keys and OAuth tokens are
  written to the OS credential vault by backend commands and read back only
  inside Rust.
- Provider parsers are pure functions over JSON; errors surface as typed
  snapshot statuses, never raw responses.
- No telemetry, no analytics, no third-party network calls. See
  [SECURITY.md](../SECURITY.md) and [PRIVACY.md](../PRIVACY.md).

## Sync between windows

`update_settings` persists and emits `settings-updated`; every open window
applies language/theme/font changes live. Successful refreshes emit
`snapshots-updated`. History is sampled in the backend on every successful
refresh and read by the panel trend/daily charts.

## Refresh

Default every 5 minutes (configurable 1–1440) per configured provider, with
last-known-good stale data on transient failures and one token-refresh retry
on 401/403. See docs/providers.md for per-provider sources.
