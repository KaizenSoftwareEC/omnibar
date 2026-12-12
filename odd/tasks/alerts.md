# OmniBar — Alertas completas (ROADMAP §1)

Branch: `feature/omnibar-v1` · Delivery: ask-on-risk (default) · Test runners: `cargo test -p core`, `cargo test -p service`, `node scripts/check-locales.mjs`, `cargo xwin check --manifest-path crates/gpui/Cargo.toml` (Docker `omnibar-xwin`).
Source inventory: `docs/ROADMAP.md` §1 (analysis of KimiCodeBar-Windows + CodexBar), chosen as first feature. Excluded by user decision: predictive pace alerts (no pace yet) and balance money threshold (tied to DeepSeek, not a provider). Baseline before this feature: `0c0ea31` (gpui-pre-kit migration committed as its own work unit).

## Specs

- S1: "Icono del tray en rojo cuando un proveedor baja del umbral" `[Kimi]` (S)
- S2: "Notificación del sistema (toast de Windows) al bajar del umbral" `[Kimi]` (M)
- S3: "Umbral por ventana (sesión/semanal) y por proveedor (Global/Custom/Off)" `[CodexBar]` (M)
- S4: "Aviso de reset próximo: ventana 5h a <15 min de resetear" `[Kimi]`; "próximos resets en general" `[CodexBar]` (S)
- S5: "Eventos de sesión agotada / restaurada" `[CodexBar]` (M)
- S6: "Aviso de credencial por vencer (token OAuth próximo a expirar)" `[CodexBar]` (S)
- S7: "Toggle de sonido y de alerta en pantalla (overlay)" `[CodexBar]` (M)
- S8 (existing base): "Hoy existe el ajuste `alert_threshold_percent` (default 20%): no dispara nada todavía — todo lo anterior se cablea sobre ese umbral."

Assumptions (marked, defaults chosen where ROADMAP gives no value): channel defaults = toast ON, overlay ON, sound OFF; credential-expiry warning window = 7 days, edge-triggered once per `expires_at` value; reset-soon evaluated on a 60 s tick independent of the refresh interval; exhausted = remaining ≤ 0 derived from window data (no exhausted flag exists in the model); alerts only fire for snapshots with `status == Ok && !stale`.

## Tasks

- T1 (S3, S4, S5) Core alert engine: new `crates/core/src/alerts.rs` — pure edge-triggered evaluation (`AlertConfig` + `AlertState` in, `AlertEvent::{ThresholdBreach, Exhausted, Restored, ResetSoon}` out) over `ProviderSnapshot`s; window-kind classifier (session/weekly from window id + `window_seconds` fallback); provider modes Global/Custom/Off; per-window-kind threshold overrides; gate `Ok && !stale`. Tests first (RED) in `crates/core/tests/alerts.rs`, one per rule + `is_critical` regression unchanged. Route: inline. Status: done. Evidence: RED observed (unresolved `core::alerts` import), then `crates/core/src/alerts.rs` implemented; `cargo test -p core` 10 alerts tests PASS (35 total), clippy `-D warnings` clean. Commit: `518fc80`.
- T2 (S3, S6, S7) Service persistence: `AppSettings` gains serde-default fields (toast/sound/overlay toggles, per-provider threshold modes, per-window overrides) with normalization + `SettingsPatch` merge; credential `expires_at_unix` persisted at `store_tokens` time and surfaced via `StoredCredential` + `credential_expiries()` (pasted keys stay `None`). Unit tests for normalization/patch. Route: inline. Status: done. Evidence: RED observed in both crates; `cargo test -p core -p service` green (36 core incl. absolute-expiry parse test, 5 new service settings tests). Commit: this T2 work unit.
- T3 (S1, S4, S5) Shell wiring + tray: `AlertState` in `Shell`; evaluate in `fetch_and_publish` after snapshots are stored, before `refresh_tray()`; tray icon swaps to a red variant while any configured provider is breached (main thread, generated from the normal icon); 60 s tick evaluates ResetSoon + credential expiry from last snapshots; widget critical fill stops hardcoding 20% and reads the settings threshold. Route: inline. Status: pending.
- T4 (S2, S7) Windows channels: `gpui/src/notify.rs` — best-effort WinRT toast (AUMID set for current process, failures logged via tracing, never blocking) and `MessageBeep` sound, both `#[cfg(windows)]` with no-op fallbacks; new `windows` features only as needed. Route: inline. Status: pending.
- T5 (S3, S6, S7) Settings UI + overlay + locales: General pane gains a notifications group (toast/sound/overlay switches, per-window threshold inputs); Providers pane rows gain Global/Custom/Off mode + custom % input; on-screen overlay window (frameless, bottom-right, auto-dismiss, click dismisses) mirroring the panel/widget slot pattern; locale keys in en+es in the same change; fix stale path in `scripts/check-locales.mjs`. Route: inline. Status: pending.
- T6 (S1–S8) Docs + verify: ROADMAP §1 checkboxes updated, CHANGELOG entry, logbook entry in `odd/tasks/omnibar.md`; `cargo fmt`, `cargo clippy -p core -D warnings`, `cargo test -p core` + `-p service`, `node scripts/check-locales.mjs`, `cargo xwin check` green. Route: inline. Status: pending.

## Log

- L1 (user, verbatim): "Ahora bamos con las implementaciones que quedaron pendientes segun el .md que analizo los proyectos de codex y kimicodex bar"
- L2 (user decision, 2026-12-12): "§1 Alertas completas (Recommended)" — scope = ROADMAP §1 only, pace and balance-threshold/DeepSeek excluded. The ROADMAP doc itself already recorded: "como primera feature se eligió Alertas completas (pausada a pedido del autor hasta revisar este documento)".
- L3 (evidence, 2026-12-12): exploration map — hook point `fetch_and_publish` (`crates/gpui/src/shell.rs:706-708` store, `:735` tray refresh); NO absolute credential expiry persisted today (`TokenSet.expires_in_secs` parsed but dropped by `parse_stored_secret`, `core/auth.rs:43-65`); window ids unnormalized across providers and `window_seconds` mostly `None`; tray icon built once, no `set_icon` call exists; widget hardcodes `<20.0` critical (`widget.rs:93-97`); locale parity script path stale (`scripts/check-locales.mjs:7`).
- L4 (execution, 2026-12-12): pre-existing gpui-pre-kit migration (verified, uncommitted in tree) committed as baseline work unit `0c0ea31` so alert diffs stay reviewable. `cargo test -p core` green before the commit.
- L5 (execution, 2026-12-12): T1 done in `518fc80` (core engine, 10 RED-first tests). T2 done: `expires_at_unix` stamped at `store_tokens` (`service/http.rs`), surfaced via `StoredCredential` + `credential_expiries()` (metadata only); `AppSettings` gained toast/sound/overlay toggles (defaults on/off/on), per-window overrides, per-provider map keyed by vault id, all serde-default so existing `settings.json` loads unchanged; `alert_config()` bridges settings to the core engine.
- Next step: T3 shell wiring + red tray icon + 60 s reset/credential tick.
