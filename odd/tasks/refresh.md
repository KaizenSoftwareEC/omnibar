# OmniBar — Refresco §5 (frecuencias discretas, low-power, adaptativo, refresco al abrir)

Branch: `feature/omnibar-v1` · Delivery: ask-on-risk (default) · Test runners: `cargo test -p core -p service`, `node scripts/check-locales.mjs`, `cargo xwin check --manifest-path crates/gpui/Cargo.toml` (Docker `omnibar-xwin`, `GPUI_SHADERS_DIR=/work/target/gpui-shaders-fxc`).
Source inventory: `docs/ROADMAP.md` §5 (KimiCodeBar-Windows + CodexBar polling options). User scoped this step (2026-12-12): "Fase 2 · Refresco §5" — discrete frequencies + refresh-on-open + low-power first, adaptive after. Baseline: `417abf9` (alerts §1 complete, reviewed).

## Specs

- S1: "Frecuencias discretas Manual/1/2/5/15/30 min" `[CodexBar]` (S) — the refresh interval becomes a discrete choice; Manual (0) disables periodic auto-refresh entirely (tray/panel manual refresh still works).
- S2: ""refrescar al abrir el panel"" `[CodexBar]` (S) — opening the panel triggers a fetch (toggleable).
- S3: "Low-power mode: tope de auto-refresco a 30 min" `[CodexBar]` (S) — auto-refresh never more often than every 30 min while enabled (Manual stays Manual).
- S4: "Modo adaptativo: 1 min si hubo actividad reciente / camino el intervalo si está idle (default en ambos)" `[Ambos]` (M) — recent user activity (surface opens / tray actions) pulls the effective interval to 1 min; idle falls back to the configured interval.
- S5 (existing base): "Hoy: intervalo fijo configurable (1–1440 min, default 5) — el adaptativo se monta encima" — replaced by S1 discretisation.

Assumptions (marked): legacy free-form interval values snap to the nearest discrete choice (ties to the smaller; e.g. 1440 → 30, 7 → 5, 3 → 2); channel defaults = low-power OFF, adaptive OFF, refresh-on-open ON; "recent activity" = a surface open or tray action within the last 10 minutes; precedence: Manual (0) > low-power cap (30) > adaptive (1) > configured.

## Tasks

- T1 (S1, S3, S4) Settings model: `refresh_interval_minutes` snaps to discrete {0,1,2,5,15,30} in normalization; new serde-default fields `low_power_enabled` (false), `refresh_adaptive_enabled` (false), `refresh_on_panel_open` (true); pure `effective_refresh_minutes(recent_activity)` implementing the precedence; `SettingsPatch` merge for the three toggles. RED tests first in service settings tests (snap table, precedence matrix, legacy defaults). Route: inline. Status: done. Evidence: RED observed (missing effective_refresh_minutes/fields), then service tests 8 PASS incl. snap table (1440->30, ties smaller), precedence matrix Manual>low-power>adaptive>configured, legacy defaults. Committed together with T2+T3 below.
- T2 (S1, S3, S4) Scheduler: replace the sleep-then-fetch loop in `main.rs` with a due-based poll (15 s poll of settings; fetch when due by effective interval; Manual parks auto-fetch); `Shell.last_activity` (Instant) stamped on tray actions and surface opens; recent = activity within 10 min. Route: inline. Status: done. Evidence: main.rs due-based 15s poll using effective_refresh_minutes(activity_recent); Shell.last_activity stamped on tray actions + surface opens, recent = 10 min. xwin check clean. Same commit as T1.
- T3 (S2) Refresh-on-open: `open_panel_at` fetches after a successful open when `refresh_on_panel_open` is on. Route: inline. Status: done. Evidence: open_panel_at fetches after successful open when refresh_on_panel_open (default true). Same commit as T1.
- T4 (S1–S4) Settings UI: General pane interval free-text input replaced by a discrete segmented row (Manual/1/2/5/15/30, current highlighted) plus switches for low-power, adaptive, refresh-on-open; `interval` InputState removed; locale keys en+es added in the same change. Route: inline. Status: done. Evidence: segmented discrete row replaces free-text interval (InputState removed); low-power/adaptive/refresh-on-open switches; locale parity 139 keys en+es; xwin check clean. Commit: this T4 work unit.
- T5 (S1–S5) Docs + verify: ROADMAP §5 checkboxes, CHANGELOG, logbook L24 in `odd/tasks/omnibar.md`; fmt/clippy/tests/locales/xwin check; native review assess over the range (per-unit if budget refuses). Route: inline. Status: pending.

## Log

- L1 (user, verbatim): "Ahora bamos con las implementaciones que quedaron pendientes segun el .md que analizo los proyectos de codex y kimicodex bar"
- L2 (user decision, 2026-12-12): after §1 closed, "Continua" → chose "Fase 2 · Refresco §5 (Recommended)" over quick-wins-only, full Fase 2, or publish-first (no git remote configured).
- L3 (execution, 2026-12-12): T1+T2+T3 done in one work-unit commit (Manual would otherwise be broken between units): discrete snap {0,1,2,5,15,30} with legacy-value migration, effective_refresh_minutes precedence, due-based scheduler poll, activity stamps, refresh-on-open. Service tests 8 PASS; xwin check clean.
- L4 (execution, 2026-12-12): T4 done — interval free-text replaced by Manual/1/2/5/15/30 segmented buttons plus low-power/adaptive/refresh-on-open switches; parity green.
- Next step: T5 docs (ROADMAP §5, CHANGELOG, logbook), full verify, native review assess over 417abf9..HEAD.
