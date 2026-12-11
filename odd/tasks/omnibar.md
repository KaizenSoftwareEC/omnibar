# OmniBar v1 — AI plan usage bar for Windows (tray + floating panel, own auth, extreme themes)

Branch: `feature/omnibar-v1` · Delivery: ask-on-risk (default) · Test runners: `cargo test -p omnibar-core`, `npm run build` (frontend), Tauri build in Windows CI.
Project name: OmniBar. New stack (Tauri 2 + Rust + React/TypeScript); the previous WPF attempt under `../OmniBar/omnibar/` is reference only, untouched.

## Specs

- S1: "Quiero tener multi proveedor cuota y saldo, para claude codex kimi y antigravity orden alfabetico" — Providers in v1: Antigravity, Claude, Codex, Kimi. Each shows quota windows and balance/credits where the provider exposes them. Cards sorted alphabetically by provider display name.
- S2: "Bandeja + panel flotante (Recommended)" — Windows system tray app: click tray icon opens the panel; a floating widget can stay on the desktop. Low quota alerts (configurable threshold).
- S3: "la no necesidad dde que las herramientas esten instaladas en la pc como codex, claude etc instalados sino sacar de auth o algun otro lado" — No official CLI required. OmniBar does its OWN login (OAuth browser flow) or accepts a pasted API key, stored in the Windows Credential Manager. Known limit: Antigravity has no public OAuth client of its own, so its adapter starts in explicit "import token" mode and fails closed until a token is provided.
- S4: "Usame el nombre de OmniBar pero planteemos un nuevo stack ya que visualmente me parecia feo ese y no se podia estilizar o crear temas variados estilizados extremos" — Extreme user-selectable themes (CSS-variable skins), switchable at runtime without code changes.
- S5: "Quiero crear un proyecto opensource" — MIT, public docs (README, PRIVACY, SECURITY, CONTRIBUTING), no telemetry, secrets never leave the backend or reach the renderer.

## Tasks

- T1 (S2, S4) Scaffold: Cargo workspace (`omnibar-core` pure Rust + `src-tauri`), React+TS+Vite frontend, tray/panel/widget windows, theme token system. Route: inline. Status: done. Evidence: Windows-target `cargo check` PASS (build.rs stubbed locally only — this Linux host lacks llvm-rc/MSVC; real build in Windows CI); frontend build PASS.
- T2 (S1, S3) Core model: sanitized `ProviderSnapshot`, alphabetical sort (Rust + TS), secret-store trait, stale/critical semantics. Route: inline. Status: done. Evidence: `tests/model.rs` 4/4 PASS.
- T3 (S1) Provider parsers with fixtures (no network): Claude `limits[]`+legacy+extra-usage-cents, Codex wham windows/credits/reset-credits, Kimi usages/totalQuota/booster (1e-8 CNY), Antigravity groups/buckets (daily- host required). Route: inline. Status: done. Evidence: `tests/providers.rs` 6/6 PASS + 2 RFC3339 unit tests.
- T4 (S3) Own-auth: paste token/API key → Windows Credential Manager (keyring, write-only to renderer) incl. Settings UI; PKCE builders + Kimi device payloads + token parsing (RFC7636 vector PASS). Claude/Codex browser completion flows NOT yet verified with a real account. Route: inline. Status: partial.
- T5 (S2, S4) Panel UI: alphabetical cards, per-theme bars, balances, critical highlight, Refresh, Connect-accounts settings, widget mode (`?window=widget`), offline synthetic demo, backend push events + 5-min periodic refresh. Interval/threshold settings UI pending. Route: inline. Status: partial.
- T6 (S5) Docs + CI: README/PRIVACY/SECURITY/CONTRIBUTING/LICENSE (MIT), `ci.yml` (Windows) and `release.yml` (tag NSIS). Workflows not yet run remotely. Route: inline. Status: done (pending first remote run).

## Log

- L1 (user, verbatim): "Quiero crear un proyecto opensource para una barra de uso de planaes de ia personablizable con temas para windows con informacion tipo https://github.com/JYH1878/KimiCodeBar-Windows, estilos tipo https://github.com/neyham/ai-usage-dashboard, lo importante es que la no necesidad dde que las herramientas esten instaladas en la pc como codex, claude etc instalados sino sacar de auth o algun otro lado, si necesitas aclaraciones preguntame"
- L2 (user decisions): multi-provider quota+balance for Claude/Codex/Kimi/Antigravity alphabetical; form = tray + floating panel; name = OmniBar with a NEW stack (previous WPF visuals rejected: "no se podia estilizar o crear temas variados estilizados extremos").
- L3 (evidence): `../OmniBar/omnibar/` WPF attempt scans local sessions (SqliteScanner/JsonlTailScanner) — contradicts S3; kept untouched as reference. Stack chosen: Tauri 2 + Rust + React/TS (stack of both reference repos; CSS-variable themes; small Windows installer).
- L4 (evidence, 2026-12-11): Explorer mapped endpoints from `../OmniBar/Win-CodexBar`, CodexBar (Swift) and the two GitHub references. Core tests 16/16 PASS; frontend build PASS; Windows-target `cargo check` PASS. Engram mirror: attempted by explorer, rejected `ambiguous_project` (workspace is not a registered project) — mirror pending, this file is the source.
- Next steps: (1) push + first Windows CI run; (2) verify Claude/Codex browser OAuth completion with a real account, then enable login buttons; (3) Antigravity token-import UX/error polish; (4) settings UI for refresh interval + alert threshold; (5) low-quota notifications + red tray icon.
