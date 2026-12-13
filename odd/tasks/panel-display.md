# OmniBar — Panel display §6 (minimal, reset format, bars, layout)

Branch: `feature/omnibar-v1` · Delivery: ask-on-risk (default) · Test runners: `cargo test -p core -p service`, `node scripts/check-locales.mjs`, `cargo xwin check --manifest-path crates/gpui/Cargo.toml` (Docker `omnibar-xwin`, `GPUI_SHADERS_DIR=/work/target/gpui-shaders-fxc`).
Source inventory: `docs/ROADMAP.md` §6 items (KimiCodeBar-Windows + CodexBar). User scoped (2026-12-12, "Continua" after §5): the remaining §6 display items — minimal mode, reset format, bar toggles/markers, Detailed/Compact layout. Deferred: Quota/Tokens segment (Tokens blocked by open §11 logs decision), "+" pager page, pager momentum, mascot, Orb widget, widget opacity/fullscreen/dock/hover/metric pinning, multi-account layout (needs §4). Baseline: `5154974` (§5 done+reviewed).

## Specs

- S1: "Formato de reset elegible: countdown vs hora de reloj" `[CodexBar]` (S) — panel cards gain a reset line per window (`resets_at_unix` was parsed but never displayed); format selectable.
- S2: "Modo minimal `[Kimi]`: panel muestra solo uso 5h/7d, oculta mensual/tendencia/membresía" (S) — detail page only.
- S3: "Barras 'como restante / como usado', marcadores de umbral sobre las barras, toggles de mostrar créditos/saldos/gastos" `[CodexBar]` (S).
- S4: "Layout del Overview Detailed/Compact y máximo de proveedores visibles (hasta 6)" `[CodexBar]` (S).

Assumptions (marked): defaults = reset format countdown, minimal off, bars show remaining, threshold markers ON, balances ON, today-change (spend) ON, layout detailed, max providers 6; inverted bars also switch the percent number to used%; threshold marker sits at the effective per-window threshold (core `threshold_for`); minimal mode hides trend chart, daily bars, today-change, CSV export, plan line and monthly/other windows in the detail card (session/weekly only, via core window classification); compact layout hides plan, balances and detail text and tightens padding/bars; max-providers caps overview cards only (pager dots/detail pages unaffected); clock format renders local HH:MM on Windows (Win32 FileTime conversion), UTC fallback elsewhere (dev only).

## Tasks

- T1 (S1–S4) Settings model: serde-default fields `reset_format`, `minimal_mode`, `bars_show_used`, `show_threshold_markers`, `show_balances`, `show_spend`, `overview_layout`, `overview_max_providers` with normalization (whitelists + clamp 1..=6) and `SettingsPatch` merges. RED tests first in service settings tests (defaults, legacy JSON, normalization, patch). Route: inline. Status: done. Evidence: RED observed (missing fields + legacy max-providers 0 bug caught by test, fixed with explicit default 6); service tests 14 PASS. Committed together with T2+T3.
- T2 (S1, S3) Card rendering: reset text per window (countdown/clock via panel helper), bars remaining↔used (fill + percent number), threshold marker at effective threshold on the fixed-width track, balances toggle, spend toggle gating the today-change line. Route: inline. Status: done. Evidence: card gains reset caption (countdown/clock; Windows local HH:MM via FileTimeToLocalFileTime, UTC fallback), used/remaining bars with effective-threshold markers, balances/spend toggles. xwin check clean. Same commit as T1.
- T3 (S2, S4) Minimal + layout: detail view minimal gating (hide trend/daily/export, session/weekly windows only in detail card, no plan line), compact card variant, overview max-providers cap. Route: inline. Status: done. Evidence: minimal detail hides trend/daily/today/export/plan and Other windows; compact variant (no shadow/plan/balances, tighter bars); overview capped by overview_max_providers. Same commit as T1.
- T4 (S1–S4) Settings UI: General pane "Panel display" group — segmented reset format and layout rows, max-providers segmented row, switches for minimal/bars-used/markers/balances/spend; locale keys en+es in the same change. Route: inline. Status: done. Evidence: General pane Panel-display group (segmented reset format/layout/max-providers + 5 switches); locale parity 154 keys; xwin check clean. Commit: this T4 work unit.
- T5 (S1–S4) Docs + verify: ROADMAP §6 checkboxes for done items (others stay open with notes), CHANGELOG, logbook; fmt/clippy/tests/locales/xwin; independent verifier + native review assess. Route: inline. Status: pending.

## Log

- L1 (user, verbatim): "Ahora bamos con las implementaciones que quedaron pendientes segun el .md que analizo los proyectos de codex y kimicodex bar"
- L2 (user decisions): §1 alerts (2026-12-12), then Fase 2 §5 refresh, then "Continua" → remaining §6 display items as scoped above.
- L3 (evidence, 2026-12-12): panel card (`panel.rs:94`) shows label + remaining% + fixed-width bar (`BAR_TRACK_PX`), plan top-right, balances lines below; no reset time rendered anywhere; detail view (`panel.rs:212`) = card + 24h trend + 7d bars + today-change + CSV export. Widget bar hardcodes nothing about resets either (out of scope here).
- L4 (execution, 2026-12-12): T1+T2+T3 done in one work-unit commit (settings model + card rendering + minimal/layout) — panel previously rendered no reset time at all, now per-window caption in both formats; xwin check clean after windows-0.101 API fixes (SYSTEMTIME in Foundation, FileTimeToLocalFileTime in Storage::FileSystem).
- L5 (execution, 2026-12-12): T4 done — Settings General gained the Panel display group (reset format, layout, max providers segmented rows; minimal/bars-used/markers/balances/spend switches).
- Next step: T5 docs (ROADMAP §6, CHANGELOG, logbook), full verify, independent verifier, native review assess.
