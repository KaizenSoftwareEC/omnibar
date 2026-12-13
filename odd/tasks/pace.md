# OmniBar — Pace/burndown §7 (desde historial propio)

Branch: `feature/omnibar-v1` · Delivery: ask-on-risk (default) · Test runners: `cargo test -p core -p service`, `node scripts/check-locales.mjs`, `cargo xwin check --manifest-path crates/gpui/Cargo.toml --all-targets` (Docker `omnibar-xwin`).
Source inventory: `docs/ROADMAP.md` §7 pace item + §1 pending predictive pace alerts. User scoped (2026-12-12): "§7 Pace/burndown (Recommended)". Baseline: HEAD after Fase 3 (`7ab1fe0` + docs close). Computed from OmniBar's own sampled history — no local CLI/session logs (S3 untouched).

## Specs

- S1: "**Pace/burndown**: ritmo de consumo con signo ('en déficit/en reserva'), 'se agota en…' / 'dura hasta el reset', modelo de días laborables y objetivo diario para cuotas mensuales" `[CodexBar]` (M) — se puede calcular desde nuestro propio historial.
- S2: "Alertas predictivas de pace (cuando exista pace, ver §7)" `[CodexBar]` (S) — §1 pending item, now unblocked.

Assumptions (marked): pace sign = actual remaining − ideal remaining at now (ideal depletes linearly to 0 at reset over `window_seconds`); bands: ≥ +5pt Ahead ("en reserva"), ≤ −5pt Behind ("en déficit"), else on-track; burn rate = least-squares slope over the current window segment (since window start when known, else after last >20pt drop = reset boundary); projection = now + remaining/rate; monthly daily target distributes remaining over remaining weekdays (Mon–Fri UTC days to reset; only for windows ≥14d or monthly-identified); predictive alert fires once per reset cycle when projection lands before reset (channel toggles apply; sound off for pace by design); UI surface = provider detail page pace panel (overview cards unchanged).

## Tasks

- T1 (S1) Core pace engine: new `crates/core/src/pace.rs` — `compute_pace(snapshot, samples, now) -> Vec<PaceReport>` (state, pace_percent, burn_rate_per_hour, projected_exhaustion_unix, lasts_until_reset, daily_target_percent, resets_at_unix). RED tests first in `crates/core/tests/pace.rs` (bands/boundaries, projection, reset-segment slope, monthly weekday target, insufficient data, exhausted). Route: inline. Status: done. Evidence: RED observed (unresolved core::pace), then 8 pace tests PASS (bands at ±5 boundaries, regression slope exact, reset-segment after >20pt drop, weekday daily target 6.25% case, exhausted/flat/insufficient variants). Committed together with T2-T4.
- T2 (S2) Predictive alerts: `AlertEvent::PaceRunningOut` + `AlertState::evaluate_pace` edge-triggered per reset cycle; notify copy (`alerts.paceTitle/Body`) en+es; sound off for pace events. RED tests in core alerts tests. Route: inline. Status: done. Evidence: AlertEvent::PaceRunningOut + evaluate_pace dedup per reset cycle; alerts tests 17 PASS (fires once per cycle, silent when lasting/ahead). Same commit as T1.
- T3 (S2) Shell wiring: `evaluate_and_dispatch_alerts` computes pace from app-state history samples and feeds `evaluate_pace`. Route: inline. Status: done. Evidence: evaluate_and_dispatch_alerts computes pace from AppState history samples and extends events via evaluate_pace before dispatch. Same commit as T1.
- T4 (S1) Detail UI: pace panel in `detail_view` (state line, pace %, projection/lasts suffix, weekday daily target) hidden in minimal mode; locale keys en+es. Route: inline. Status: done. Evidence: detail pace pane (state + signed pace %, lasts/runs-out suffix, weekday daily target), hidden in minimal mode and when all Unknown; locales 175 keys parity; xwin --all-targets clean. Same commit as T1.
- T5 (S1, S2) Docs + verify: ROADMAP §7 pace + §1 predictive checkboxes, CHANGELOG, logbook; fmt/clippy/tests/locales/xwin; verifier + native review. Route: inline. Status: pending.

## Log

- L1 (user, verbatim): "Ahora bamos con las implementaciones que quedaron pendientes segun el .md que analizo los proyectos de codex y kimicodex bar"
- L2 (user decisions): §1 alerts → §5 refresh → §6 display partial → Fase 3 quick wins → "Continua" → §7 Pace/burndown (2026-12-12).
- L3 (evidence, 2026-12-12): history samples are per-window used% with 1-min dedupe (`core/history.rs`), 30-day retention; detail view already builds short/long window series from them; pace needs no new data source. `classify_window` bounds Weekly to <14d (monthly = Other).
- L4 (execution, 2026-12-12): T1-T4 done in one work-unit commit — pace engine (least-squares burn over current window segment, ideal-line pace bands, weekday daily targets), predictive PaceRunningOut alerts wired through shell dispatch to toast/overlay (sound off), detail pace panel. Tests: pace 8 + alerts 17 PASS; locales 175; xwin clean.
- L5 (verification + review, 2026-12-12): T5 done. Verifier S1/S2 met with hand-computed probes; exhausted-duplicate advisory fixed pre-emptively (0605684). Native review: corroborated BLOCKER (stale pace alerts) corrected (47f3eed freshness gate in compute_pace), targeted validation passed both criteria, burned. Advisories carried: dedup fallback/erase semantics, scan cost at 30d history scale, weekday partial-day, untested cross-window filtering and gpui branches.
- Next step: live Windows smoke (pace panel + predictive toast with a fast-burning window); user picks next block (§6 widget remainders, §4 providers, §2 updates, or publish).
