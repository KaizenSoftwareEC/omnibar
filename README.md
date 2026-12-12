# OmniBar

**AI plan quotas and balances in your Windows tray — no provider CLI required.**

OmniBar is a small Tauri 2 desktop app (Rust backend + React) that lives in the
Windows system tray. Left-click the tray icon to open the floating panel and see,
alphabetically, the quota windows, plan and balances of:

| Provider        | Quota windows shown                                   | Balance shown          | How you sign in (no CLI installed) |
| --------------- | ----------------------------------------------------- | ---------------------- | ---------------------------------- |
| **Antigravity** | Gemini / Claude-GPT buckets (5h, 7d…)                 | —                      | **Login** button (Google loopback, no `agy` required) or import a token |
| **Claude**      | 5 hour, 7 day (Sonnet/Opus scoped when reported)      | Extra usage remaining  | **Login** button (browser approval, paste code back) or paste an OAuth token |
| **Codex**       | 5 hour, 7 day, code-review window                     | ChatGPT credits (USD)  | **Login** button (browser, loopback callback) or paste a token / PAT |
| **Kimi**        | 5 hour, 7 day, monthly total quota                    | Booster wallet (CNY)   | **Login** button (device code, fully CLI-free) or `sk-kimi-…` API key |

## Why OmniBar?

Most quota widgets only work if you already installed each vendor's CLI and
logged in through it, because they read the CLI's local credential files.
OmniBar keeps credentials **itself**: you sign in with its own login buttons
(Kimi device code / Claude approval code / Codex browser loopback) or paste
an API key / OAuth token once, it stores the secret in the **Windows
Credential Manager**, and the Rust backend queries each provider directly.
If a refresh fails, the panel keeps showing the last known values marked
`STALE` instead of going blank. One provider being down never erases the others.

## Themes

The panel and widget are styled entirely with CSS custom properties, so skins
are runtime-switchable extremes, not recompiles. Bundled themes are Gentle
Shell's seven core themes (**Gentle** (default), **Clay**, **Clay Light**,
**Gentleman Cute**, **Gentleman Sexy**, **Studio**, **Studio Light**), its
20 animated example themes (Aurora, Koi Pond, Neon Rain, Sakura Dusk…), and
its 20 popular terminal schemes (Dracula, Nord, Tokyo Night, Catppuccin
Mocha/Latte, Gruvbox, One Dark, Solarized, Rosé Pine, Kanagawa, Everforest,
Monokai, Ayu, Night Owl, GitHub Dark/Light, Material, Synthwave '84, OLED
Black) — 47 themes grouped by category in Settings. All imported from
`gentle-shell-gpui` — the example themes
carry live animated canvas backgrounds (the original scene files, vendored
in `src/scenes/files/`, run on a small Canvas2D port of Gentle Shell's
scene kit) behind a calming veil. Settings also offers interface and
mono font selection, and equal-size preview cards for every theme (tap a
card to see it live). All controls are centralized custom
components (`Button`, `Select`, `Input`, `Chip`, `Card` in
`src/components/ui/` — no native `<select>`/widget styling) that only consume
theme tokens. Adding a theme = one `[data-theme="…"]` token block in
`src/themes.css` + one entry in `src/themes/registry.ts`;
`npm run themes:check` enforces the token contract.

- Phone-style pager navigation (like KimiCodeBar): first page is an
  **Overview** of all providers (alphabetical, mini quota bars, low-quota
  rows turn red, click a row to jump to its page), then one detail page per
  provider. Switch pages with the dots, mouse wheel, horizontal drag, or
  arrow keys. **Settings** (accounts, language, theme, refresh interval,
  alert threshold, auto-start) live in their own window — tray menu →
  *Settings* or the gear button in the panel.
- **Official provider marks**: each provider shows its standard SVG logo in
  its brand color (Claude clay `#D97757`, Codex gradient `#7A9DFF`, Kimi
  blue `#1783FF`, Antigravity blue `#3186FF`), centralized in
  `src/components/providers/branding.ts` (sources in [NOTICE.md](NOTICE.md)).
- **Local history charts** (no CLI logs involved): every successful refresh
  records sanitized samples to `history.jsonl` (30-day retention). Each
  provider page shows a 24h dual-line trend (hover/keyboard inspection,
  gaps >30 min hatched + broken line), a today-change stat, last-7-days
  usage-change bars, and CSV export of the sampled history.
- Two distinct views: the **extended panel window** (pager, charts, settings
  gear) and the **barrita** — a compact always-on-top strip (tray menu →
  *Toggle floating widget*) with one mini segment per provider, the
  tightest window + its 24h sparkline and reset countdown. Clicking the
  barrita opens the extended panel.
- Low-quota windows turn critical-red below a remaining threshold (default 20%).
- Auto-start with Windows (tray menu), refreshes every 5 minutes and on demand.
- Real data only: outside the desktop app the UI shows an honest empty state, never synthetic accounts.
- **English / Español**, centralized in `src/locales/en.json` + `es.json`
  (standard i18next bundled resources; `npm run i18n:check` enforces key
  parity). Backend tray labels follow the same setting. First run defaults
  to English — switch in the panel header.
- **Configurable**: language, theme, refresh interval (1–1440 min) and the
  low-quota alert threshold (%) persist in `settings.json` under the OS app
  config dir (Windows: `%APPDATA%\dev.omnibar.app\settings.json`) and apply
  live, including rebuilding the tray menu language.

## Install / build from source

Requirements: Windows 10 1809+ / 11 (WebView2 runtime is preinstalled on
Windows 11), Rust 1.77+, Node.js 20+, and for packaging the
Visual Studio Build Tools with *Desktop development with C++*.

```powershell
npm install
cargo install tauri-cli --version "^2"
cargo tauri build          # NSIS installer + portable exe under src-tauri/target/release/bundle/
```

For development:

```powershell
cargo tauri dev            # hot-reload frontend + native shell
cargo test -p omnibar-core # provider parsers, model, auth helpers (headless)
npm run build              # frontend type-check + production build
```

## Privacy & security

Local-first: no OmniBar account, no analytics, no telemetry, no ads.
Network requests go only to the four providers' usage endpoints
(`api.anthropic.com`, `chatgpt.com`, `api.kimi.com`,
`daily-cloudcode-pa.googleapis.com`) over HTTPS. Secrets live in the Windows
Credential Manager and are **never** sent to the renderer, logged, or shown
again in the UI. See [PRIVACY.md](PRIVACY.md) and [SECURITY.md](SECURITY.md).

> OmniBar is a community project, not affiliated with Anthropic, OpenAI,
> Moonshot AI or Google. Provider quota endpoints are undocumented and can
> change without notice; parsers fail closed to last-known-good data.

## Known limitations

- **Own OAuth login**: flows are implemented (Kimi device code with verified
  payloads and poll errors; Claude manual code paste via PKCE; Codex loopback
  callback on `localhost:1455`) and tokens auto-refresh when the provider
  returns a refresh token. They still need a first end-to-end run with a real
  account on Windows — until you verify yours, pasting a token/API key in
  Settings works as the fallback. Whether a plain OpenAI API key is accepted
  by the Codex usage endpoint is unverified.
- **Antigravity**: login uses the same public installed-app OAuth client,
  loopback redirect (`localhost:51121/oauth-callback`) and scopes as the
  official Antigravity app (client overridable via
  `ANTIGRAVITY_OAUTH_CLIENT_ID`/`ANTIGRAVITY_OAUTH_CLIENT_SECRET`), then
  queries `daily-cloudcode-pa` directly — no `agy` binary needed. The
  unprefixed host returns dummy fractions, so the daily host is required.
  Still needs one live verification run with a real Google account.
- Installers are not code-signed yet (Windows SmartScreen may warn).

## Contributing

PRs welcome — see [CONTRIBUTING.md](CONTRIBUTING.md). Provider parsers are
pure functions with fixture tests; please add a fixture when you touch one.

## License

MIT — see [LICENSE](LICENSE). Inspired by
[KimiCodeBar-Windows](https://github.com/JYH1878/KimiCodeBar-Windows) (tray
behavior) and [ai-usage-dashboard](https://github.com/neyham/ai-usage-dashboard)
(themeable quota cards).
