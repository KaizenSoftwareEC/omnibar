# OmniBar — Multi-cuenta por proveedor (§4)

Branch: `feature/omnibar-v1` · Delivery: ask-on-risk (default) · Test runners: `cargo test -p core -p service`, `node scripts/check-locales.mjs`, `cargo xwin check --manifest-path crates/gpui/Cargo.toml --all-targets` (Docker `omnibar-xwin`), plus WSL/Docker Linux run of `cargo test -p gpui`.
Source inventory: `docs/ROADMAP.md` §4 multi-account item + §11 question 2 ("¿vale el refactor del vault y la migración de secretos existentes?"). User approved (2026-12-12): "Si implementame". Baseline: HEAD after Kimi .ai live fix (`0b1c4a6`).

## Specs

- S1: "**Multi-cuenta por proveedor**: hasta 10 cuentas, renombrar/reordenar/borrar (con confirmación), badges de método (Key/OAuth)" `[Kimi]` (L) — "Hoy: exactamente 1 credencial por proveedor (`provider:default` en el vault). Requiere migración sin perder secretos guardados."
- S2 (existing invariants kept): alphabetical provider order; only configured providers appear; secrets never leave service; legacy single credential becomes account `default` without re-login.

Assumptions (marked): account identity = `(provider, account_id)`; legacy vault entry `default` is account id `default` (label shown only when >1 account exists for that provider); account registry (id + optional label) lives in `settings.json` (`provider_accounts`), vault stays the secret store (split entries become `{account}` / `{account}:refresh`); max 10 accounts per provider (adding beyond is refused in UI); alert thresholds stay per-provider (apply to all its accounts); history samples gain `account_id` (serde default `default` for legacy lines); pace/trend/daily/CSV filter by account; rename = editable label field in the account row form, reorder = registry order as tiebreak after provider name (drag reorder UI deferred — registry order is the stored order); delete asks confirmation inline (button turns into Confirmar/Cancelar); widget shows at most 4 account segments (first by provider order); new accounts get generated ids (`acc-<random>`), never reuse `default`.

## Tasks

- T1 (S1) Core model: `ProviderSnapshot.account_id` (+ label) and `UsageSample.account_id` with serde defaults for legacy data; history upsert/daily_deltas account-aware; pace filters samples by account and reports carry it; alert state/events keyed by (provider, account, window) incl. credential-expiry dedup per account. RED tests first. Route: inline. Status: done. Evidence: account.rs 5 tests PASS (legacy serde defaults, upsert separation, per-account daily deltas, pace account filtering, alert/credential per-account independence); core suites 63 PASS; xwin --all-targets clean. Committed together with compile fixes across service/gpui literal sites.
- T2 (S1) Service plumbing: settings `provider_accounts` registry (patch replace, normalization: max 10/provider, known providers, dedupe ids); `load_stored_credential(state, provider, account)` incl. split entries per account; `store_tokens_for` per account; pipeline computes one snapshot per account (registry ∪ implicit default); login flows + pending-auth keyed by (provider, account); refresh re-stores to the same account; credential expiries per account (skip when refresh token exists). Route: inline. Status: pending.
- T3 (S1) Settings UI: account rows per configured account (label, auth badge Key/OAuth where known, Remove with inline confirm), add-account form (new generated id, optional label, login/paste write to the new account), rename via label field; Kimi region switch stays provider-level. Route: inline. Status: pending.
- T4 (S1) Panel/widget/tray: cards per account (label chip when >1), detail pages and pager dots per account, trend/pace/CSV filtered by account, widget segments capped at 4, tray tooltip worst-across-accounts (unchanged semantics). Route: inline. Status: pending.
- T5 (S1) Docs + verify: ROADMAP §4 multi-account + §11 Q2 resolved, CHANGELOG, logbook; full verify incl. WSL gpui suite; verifier + native review. Route: inline. Status: pending.

## Log

- L1 (user, verbatim): "Ahora bamos con las implementaciones que quedaron pendientes segun el .md que analizo los proyectos de codex y kimicodex bar"
- L2 (user decisions): §1 → §5 → §6 display partial → Fase 3 → §7 pace → tests → live Kimi .ai login fix → multi-account approved (2026-12-12): "Si implementame" in reply to one-account-per-provider limitation.
- L3 (evidence, 2026-12-12): vault today is `(provider, "default")` single entry (split layout `default`/`default:refresh` for large token sets since b7745ba); `SecretStore` trait is already account-parameterized; snapshots/history/alerts state are keyed by provider only and must gain the account dimension; live Kimi .ai login works on the user's machine (split storage verified across restart).
- L4 (execution, 2026-12-12): T1 done — ProviderSnapshot/UsageSample/PaceReport/alert events carry account_id (default for legacy), history upsert+daily_deltas account-aware, pace samples filtered by account, alert state keyed (provider,account,window), credential/paced dedup per account. Core suites green; workspace compiles via xwin --all-targets.
- Next step: T2 service plumbing (registry, per-account load/store, multi-account pipeline, login flows keyed by account).
