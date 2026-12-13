# OmniBar — Fase 3 quick wins (§3 atajos/CLI + §9 diagnósticos/redes)

Branch: `feature/omnibar-v1` · Delivery: ask-on-risk (default) · Test runners: `cargo test -p core -p service`, `node scripts/check-locales.mjs`, `cargo xwin check --manifest-path crates/gpui/Cargo.toml --all-targets` (Docker `omnibar-xwin`, `GPUI_SHADERS_DIR=/work/target/gpui-shaders-fxc`).
Source inventory: `docs/ROADMAP.md` §3 + §9 quick wins. User scoped (2026-12-12): "Fase 3 quick wins (Recommended)" over §6 widget remainders, §7 pace, §4 new providers. Baseline: `806f4f7` (§6 display done+reviewed).

## Specs

- S1: "Atajos locales tipo `Ctrl+1..9` para ir a la página del proveedor, `Ctrl+R` refrescar (el menú contextual de navegador ya está suprimido)" `[CodexBar]` (S) — panel-local, via focused root div keydown.
- S2: "**Hotkey global grabable** (ej. `Ctrl+Shift+K`, off por defecto) para mostrar/ocultar el panel `[Kimi]` (M)", plus ""Cycle provider" (rotar proveedor visible) como segundo atajo global `[CodexBar]` (S)".
- S3: "**CLI `--status`**: `omnibar.exe --status` imprime JSON de snapshots, exit codes 0/1/2 `[Kimi]` (M)".
- S4: "**Diagnósticos**: exportar logs redactados, abrir carpeta de logs `[Kimi]` (S)".
- S5: "**Preferencias portables**: exportar/importar ajustes JSON (hoy `settings.json` vive en el config dir) `[CodexBar]` (S)".
- S6: "Detección de idioma del sistema al primer arranque (hoy default EN; pendiente histórico) (S)".

Assumptions (marked): hotkey defaults = panel `ctrl+shift+k` OFF, cycle `ctrl+shift+c` OFF; combo canonical form `ctrl+alt+shift+<key>` lowercased (key = single letter/digit or f1–f12), at least one modifier required, invalid stored combos fall back to defaults (validation in service settings); global hotkey registration lives on a dedicated poll thread (250 ms) re-reading settings (pattern mirrors the tray poll thread), failures (combo taken) logged once per change and otherwise silent; grabber captures the next keydown with ≥1 modifier, Esc cancels; cycle opens the panel if closed, else advances detail page with wrap (overview → first … last → overview); `--status` exit codes: 0 = all configured providers Ok, 1 = some configured provider not Ok, 2 = none configured or fatal error; diagnostics export writes `omnibar-diagnostics.txt` in the config dir (log tail with token-ish values redacted + non-secret system/settings summary) following the existing CSV-export-to-config-dir pattern (no file dialogs exist in the app); preferences export writes `omnibar-settings-export.json` in the config dir, import reads `omnibar-settings-import.json` from the config dir and replaces settings wholesale (normalized).

## Tasks

- T1 (S2) Settings model: `hotkey_panel_enabled`/`hotkey_cycle_enabled` (bool, default false), `hotkey_panel_combo`/`hotkey_cycle_combo` (String, defaults ctrl+shift+k / ctrl+shift+c) with canonicalization + validation in normalization, `SettingsPatch` merges, pure combo parser helpers. RED tests first. Route: inline. Status: done. Evidence: canonical_hotkey_combo + defaults/fallback normalization, RED-first; service tests 18 PASS. Committed together with T2.
- T2 (S1) Local panel shortcuts: `PanelView` focus handle focused on open; root div `on_key_down` — Ctrl+R refreshNow, Ctrl+1..9 open provider detail nth in configured order. Route: inline. Status: done. Evidence: PanelView focus handle focused on open; root on_key_down Ctrl+R refresh_now, Ctrl+1..9 detail jump in configured order. xwin check --all-targets clean. Same commit as T1.
- T3 (S3) CLI `--status`: early arg handling in `main.rs` before single-instance/GUI: compute snapshots headless, pretty JSON to stdout, exit codes per assumptions; `--help` prints usage. Route: inline. Status: done. Evidence: run_status_cli before single-instance/GUI init; JSON pretty print flushed before exit; exits 0/1/2 per configured-Ok rule; --help usage. xwin check --all-targets clean. Commit: this T3 work unit.
- T4 (S2) Global hotkey thread (`hotkey.rs`): RegisterHotKey poll thread (windows cfg; no-op elsewhere), tray-style mpsc drain in shell — panel toggle reuses `dispatch_tray_action(TogglePanel)`, cycle uses new `cycle_panel_provider` in shell.rs. Route: inline. Status: done. Evidence: RegisterHotKey poll thread (250ms settings diff, MOD_NOREPEAT, failure logged per change) draining to dispatch_tray_action/cycle_panel_provider; cycle wraps overview->providers->overview. xwin check --all-targets clean. Commit: this T4 work unit.
- T5 (S2) Recorder UI: General pane shortcuts group — enable switches, combo display, Capture buttons; SettingsView capture state + root keydown conversion (≥1 modifier, Esc cancel); shortcuts hint line. Locales en+es in same change. Route: inline. Status: done. Evidence: Settings General shortcuts group (panel/cycle rows: capture button + enable switch), SettingsView capturing_hotkey state with focused-root keydown conversion (service canonical_hotkey_combo validation, Esc cancels), locales 159 keys parity, xwin --all-targets clean. Commit: this T5 work unit.
- T6 (S6) System language first launch: in `main.rs`, when settings.json is absent at load, seed language from OS (Windows UI language primary = Spanish → es; else env LANG fallback). Route: inline. Status: pending.
- T7 (S4, S5) Diagnostics + portable preferences: service `import_settings` (replace-all normalized+persist); General pane buttons — export diagnostics (redacted log tail), open logs folder, export preferences, import preferences; messages via existing settings message pattern. Locales in same change. Route: inline. Status: pending.
- T8 (S1–S6) Docs + verify: ROADMAP §3/§9 checkboxes, CHANGELOG, logbook; fmt/clippy/tests/locales/xwin --all-targets; independent verifier + native review. Route: inline. Status: pending.

## Log

- L1 (user, verbatim): "Ahora bamos con las implementaciones que quedaron pendientes segun el .md que analizo los proyectos de codex y kimicodex bar"
- L2 (user decisions): §1 alerts → §5 refresh → §6 display partial → "Continua" → Fase 3 quick wins (2026-12-12).
- L3 (evidence, 2026-12-12): no existing keyboard handling, arg parsing, or file dialogs in the gpui crate; GPUI keydown arrives via focused div `on_key_down` (`Keystroke{modifiers, key}` in gpui-pre 0.3.16); logs at `<config_dir>/omnibar.log` (main.rs tracing setup); CSV export pattern writes into the config dir and reports the path as the settings message — diagnostics/portable prefs follow it.
- L4 (execution, 2026-12-12): T1+T2 done in one commit — hotkey settings model (canonical combos, defaults ctrl+shift+k / ctrl+shift+c, both off) and panel-local shortcuts (GPUI focused-root keydown; window.focus takes (handle, cx) in gpui-pre 0.3.16).
- L5 (execution, 2026-12-12): T3 done — headless --status computed via service directly (no GUI/single-instance), exit codes 0/1/2; --help prints usage.
- L6 (execution, 2026-12-12): T4 done — hotkey.rs poll thread owns registrations, diffs settings every 250ms, actions drain like tray events; cycle_panel_provider in shell.rs. windows 0.101 notes: WM_HOTKEY is a plain u32 const.
- L7 (execution, 2026-12-12): T5 done — recorder captures next keydown with >=1 modifier into canonical combo + auto-enables the slot; Esc cancels; plain keys ignored while capturing.
- Next step: T6 system-language seeding on first launch; T7 diagnostics + portable preferences.
