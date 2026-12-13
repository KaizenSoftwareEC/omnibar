# OmniBar — resource consumption & performance optimization round
Branch: `feature/omnibar-v1` · Delivery: ask-on-risk (default) · Test runners: `cargo test -p core`, `cargo test -p service`, `cargo clippy -p core --all-targets -- -D warnings`, `cargo xwin check --manifest-path crates/gpui/Cargo.toml --all-targets` (gpui does not link on Linux), `node scripts/check-locales.mjs` when copy changes.
Objective: apply every ranked optimization from the 2026-12-13 static audit (idle/always-on cost first), each as a verified work-unit commit on the feature branch.
Route per task: inline (parent writes following this logbook). No Writer trigger: units share `shell.rs`/`panel.rs` integration points and depend on the service-side primitives, so they are sequential slices, not parallel units.

## Specs

- S1: "Se puede optimizar aun mas el consumo de recursor y optimizar rendimiento ??" — audit found, ranked by idle/always-on cost: (1) QuickJS backdrop workers generate a frame every 33 ms forever, `Box::leak`ed players never park (`crates/gpui/src/backdrop/mod.rs:40-102`); (2) duplicate uncoalesced snapshot fetches on surface open, no in-flight guard (`crates/service/src/state.rs:48-58`, `shell.rs:475-476`, `panel.rs:1759-1762`); (3) new reqwest `Client` per cycle discards the connection pool (`pipeline.rs:336-340`, `http.rs:69-75`); (4) 60 s alert tick clones the entire 30-day history and reads the OS vault every minute (`shell.rs:987-1028`); history appends a line even when the 1-minute dedupe collapses the sample (`state.rs:89-113`); (5) always-on polls: tray 50 ms thread + 120 ms drain (`tray.rs:161-205`), hotkey 250 ms cloning all settings even when disabled (`hotkey.rs:117-177`), widget position poll 250 ms for its whole lifetime (`widget.rs:328-366`); (6) 33 ms animation ticks clone settings+theme just to check `scene.is_some()` (`panel.rs:1776-1815`, `settings/mod.rs:1864-1882`); (7) per-render full settings clones and whole-history clones in panel detail (`panel.rs:1455,847-853`); (8) settings login poll notifies every 800 ms even when unchanged (`settings/mod.rs:935-970`).
- S2: "APLICAMELO SOLUCIONAMELO TODO" — implement all of S1 as verified work units; already-optimized behavior (due-based scheduler, Manual never due, low-power/adaptive precedence, parallel account fetch) must not regress.
- S3: Acceptance: `cargo test -p core` and `cargo test -p service` green (new tests pin single-flight, shared-client reuse shape, history append dedupe, expiry-cache TTL where pure); `cargo xwin check` clean for the gpui crate; no locale-key changes expected (none planned); live Windows CPU idle sample (tray-only after opening/closing an animated panel) remains the user's certification step.

## Tasks

- T1 (S1#3, partial S1#2): shared reqwest `Client` in `AppState`; pipeline/http/login use it instead of building a client per call. Route: inline. Status: done (process-wide shared client in http.rs; pipeline/login/auth all reuse its pool). Evidence: cargo test -p core -p service green, xwin check clean.
- T2 (S1#2): single-flight fetch primitive in `AppState` + shell integration; manual/tray refresh updates scheduler `last_fetch` so the periodic fetch cannot duplicate seconds later; per-surface spawn_refresh on open kept but coalesced by the single-flight (behavior preserved, duplicate network pass removed). Route: inline. Status: done. Evidence: service tests green; scheduler adopts service fetch stamp (main.rs).
- T3 (S1#1): park QuickJS backdrop workers — clear size / stop frame generation when no live surface paints; reuse frame buffers where cheap. Route: inline. Status: pending.
- T4 (S1#4): alert tick stops cloning full history (borrow for pace) and caches credential expiries (TTL refresh); `record_samples` skips the file append when the upsert deduped with same percent. Route: inline. Status: done. Evidence: core upsert bool test + service record_samples/expiry-cache tests green; shell borrows history under lock.
- T5 (S1#5): poll loops — hotkey thread stops cloning/parsing when both hotkeys are disabled (settings version shortcut or early park); widget position watcher arms only after mouse-down/drag start; tray stays event-driven as-is beyond a longer idle sleep if safe. Route: inline. Status: pending.
- T6 (S1#6, S1#7): cache `has_scene` in panel/settings entities (no per-tick settings/theme clone); slow focus-loss check when static; cache pace/daily derivations in panel detail keyed by history length + last fetch instead of re-cloning history per render. Route: inline. Status: pending.
- T7 (S1#8): settings login poll notifies only on status change. Route: inline. Status: pending.
- T8 (S1#4 minor): settings update skips the pretty-write when normalized content is unchanged. Route: inline. Status: pending.

## Log

- L1 (user, verbatim): "Se puede optimizar aun mas el consumo de recursor y optimizar rendimiento ??"
- L2 (user, verbatim, 2026-12-13): "APLICAMELO SOLUCIONAMELO TODO" — full authorization to implement S1#1–#8 as work-unit commits on `feature/omnibar-v1`.
- L3 (evidence, 2026-12-13): static audit (explorer, spot-checked by parent at `backdrop/mod.rs:53-92`): ranked hot spots in S1; already-optimized items listed in S2 guard. Findings are hypotheses until the live Windows idle CPU sample (S3) confirms #1/#5 impact.
