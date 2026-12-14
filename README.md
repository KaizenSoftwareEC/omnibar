# OmniBar

**AI plan quotas and balances in your Windows tray — no provider CLI required.**

OmniBar is a small native desktop app written in Rust with **GPUI** (Zed's
GPU-accelerated UI framework — no WebView, no HTML/JS). It lives in the
Windows system tray. Left-click the tray icon to open the floating panel and
see, alphabetically, the quota windows, plan and balances of:

| Provider        | Quota windows shown                              | Balance shown          | How you sign in (no CLI installed) |
| --------------- | ------------------------------------------------ | ---------------------- | ---------------------------------- |
| **Antigravity** | Gemini / Claude-GPT buckets (5h, 7d…)            | —                      | **Login** button (Google loopback, no `agy` required) or import a token |
| **Claude**      | 5 hour, 7 day (Sonnet/Opus scoped when reported) | Extra usage remaining  | **Login** button (browser approval, paste code back) or paste an OAuth token |
| **Codex**       | 5 hour, 7 day, code-review window                | ChatGPT credits (USD)  | **Login** button (browser, loopback callback) or paste a token / PAT |
| **Kimi**        | 5 hour, 7 day, monthly total quota               | Booster wallet (CNY)   | **Login** button (device code, fully CLI-free) or `sk-kimi-…` API key |

## Why OmniBar?

Most quota widgets only work if you already installed each vendor's CLI and
logged in through it, because they read the CLI's local credential files.
OmniBar keeps credentials **itself**: you sign in with its own login buttons
(Kimi device code / Claude approval code / Codex + Antigravity browser
loopback) or paste an API key / OAuth token once; it stores the secret in the
**Windows Credential Manager**, and the Rust backend queries each provider
directly. If a refresh fails, the panel keeps showing the last known values
marked `STALE` instead of going blank. One provider being down never erases
the others.

## Features

- **Tray-first**: lives in the system tray. Left-click toggles the panel,
  which spawns flush at the detected taskbar corner. Tray menu: show/hide
  panel, widget bar, refresh now, autostart toggle, Settings, Quit. The
  tooltip shows your worst remaining quota.
- **Panel + detail pages**: overview of all configured providers
  (alphabetical, brand marks, quota bars that turn red below your alert
  threshold, balances). Click a card for its detail page: 24h trend chart,
  last-7-days usage-change bars, today-change stat, and CSV export of the
  sampled history (`history-<provider>.csv` in the config dir).
- **Widget bar**: compact floating strip (288×72) with one mini segment per
  provider, the worst-provider line and its 24h sparkline. Drag it anywhere;
  click it to open the panel.
- **Settings window**: sidebar (Proveedores / Apariencia / General) with
  per-provider sign-in (login buttons or pasted keys; only configured
  providers are listed until you add one), theme previews, interface/mono
  fonts from your installed system fonts, language, refresh interval,
  alert threshold, per-surface startup toggles and autostart.
- **47 themes**: Gentle Shell's 7 core themes, its 20 animated example
  themes and 20 popular terminal schemes (Dracula, Nord, Tokyo Night,
  Catppuccin, Gruvbox, One Dark, Solarized, Rosé Pine, Kanagawa, Everforest,
  Monokai, Ayu, Night Owl, GitHub Dark/Light, Material, Synthwave '84, OLED
  Black), grouped by category in Settings with truthful preview cards.
  Tokens live in `crates/gpui/assets/themes.json` (generated from the
  former CSS token blocks); switching is runtime, no recompile. The
  **Aurora** animated scene is ported to GPUI canvas and animates behind
  the panel; the other animated themes currently paint their static sky
  gradient until their scenes are ported.
- **Official provider marks** in brand colors, rasterized from the standard
  SVG sources (see [NOTICE.md](NOTICE.md)).
- **Local history charts** (no CLI logs involved): every successful refresh
  records sanitized samples to `history.jsonl` (30-day retention).
- **English / Español**, centralized in
  `crates/gpui/locales/en.json` + `es.json`
  (`node scripts/check-locales.mjs` enforces key parity). Tray labels follow
  the same setting. First run defaults to English.
- **Real data only**: with nothing configured the UI shows an honest empty
  state, never synthetic accounts.
- **Configurable**: language, theme, fonts, refresh interval (1–1440 min),
  alert threshold (%) and per-surface startup visibility persist in
  `settings.json` under `%APPDATA%\dev.omnibar.app\` and apply live.

## Install / build from source

**Portable zip (no installer needed):** unzip `OmniBar-GPUI-<version>-windows.zip`
anywhere and run `OmniBar-GPUI.exe`. An Inno Setup script for a per-user
installer lives in [`packaging/omnibar.iss`](packaging/omnibar.iss).

Requirements: Windows 10/11 x64, Rust (MSVC toolchain) and, for packaging,
the Visual Studio Build Tools with *Desktop development with C++* (provides
DirectX 11 + `fxc.exe` for GPUI's shaders). No WebView2 needed.

```powershell
.\scripts\build-windows.ps1   # release exe + portable zip under target\package\
```

For development:

```powershell
cargo run --manifest-path crates/gpui/Cargo.toml          # desktop app (Windows/MSVC)
cargo test -p core         # provider parsers, model, auth helpers (headless)
node scripts/check-locales.mjs     # en/es key parity
```

Cross-compiling from Linux/WSL works with `cargo-xwin` (Docker image
`omnibar-xwin`), but GPUI's D3D11 shaders must be precompiled with `fxc.exe`
into `.cso` files and passed via `GPUI_SHADERS_DIR` — see
[docs/quickstart.md](docs/quickstart.md). (DXC output is DXIL and
**incompatible** with GPUI's D3D11 renderer.)

## Privacy & security

Local-first: no OmniBar account, no analytics, no telemetry, no ads.
Network requests go only to the four providers' usage endpoints
(`api.anthropic.com`, `chatgpt.com`, `api.kimi.com`,
`daily-cloudcode-pa.googleapis.com`) over HTTPS. Secrets live in the Windows
Credential Manager and are **never** logged, shown again in the UI, or sent
anywhere else — the whole app is one Rust process, there is no renderer.
See [PRIVACY.md](PRIVACY.md) and [SECURITY.md](SECURITY.md).

> OmniBar is a community project, not affiliated with Anthropic, OpenAI,
> Moonshot AI or Google. Provider quota endpoints are undocumented and can
> change without notice; parsers fail closed to last-known-good data.

## Known limitations

- **GPUI is pre-1.0** (0.3.x): upstream breaking changes land often; we pin
  minor releases.
- **Own OAuth login**: flows are implemented (Kimi device code, Claude manual
  code paste via PKCE, Codex/Antigravity loopback callbacks) and tokens
  auto-refresh when the provider returns a refresh token. They still need
  end-to-end runs with real accounts on Windows — pasting a token/API key in
  Settings works as the fallback.
- **Antigravity**: login uses the same public installed-app OAuth client,
  loopback redirect (`localhost:51121/oauth-callback`) and scopes as the
  official Antigravity app (client overridable via
  `ANTIGRAVITY_OAUTH_CLIENT_ID`/`ANTIGRAVITY_OAUTH_CLIENT_SECRET`). The
  `daily-cloudcode-pa` host is required (the unprefixed host returns dummy
  fractions).
- **Scenes**: only Aurora is animated in GPUI so far; the other 19 animated
  themes paint their static sky gradient.
- Release installers are signed with Azure Artifact Signing (SHA256) when the repository signing variables are configured; unsigned local builds may trigger SmartScreen.

## Contributing

PRs welcome — see [CONTRIBUTING.md](CONTRIBUTING.md). Provider parsers are
pure functions with fixture tests; please add a fixture when you touch one.

## License

MIT — see [LICENSE](LICENSE). Inspired by
[KimiCodeBar-Windows](https://github.com/JYH1878/KimiCodeBar-Windows) (tray
behavior) and [ai-usage-dashboard](https://github.com/neyham/ai-usage-dashboard)
(themeable quota cards). Architecture and themes inspired by
[Gentle Shell GPUI](https://github.com/Gentleman-Programming/gentle-shell-gpui)
(native GPUI shell and token-based theming).
