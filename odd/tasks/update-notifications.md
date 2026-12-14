# App update notifications + in-app update (sidebar/app)
Branch: feat/app-updates (merge to main at close). Test runners: cargo test -p core, cargo test -p service, node scripts/check-locales.mjs, cargo clippy -p core, cargo fmt --check. Route: inline (single dependent unit; no writer trigger). Risk: item 5 (delivery/installer) -> independent verifier at feature end.

## Specs
- S1: "Quiero hacer el sistema de notificaciones cuando esta disponible una nueva actualizacion y en la sidebar y app tambien lo que respecta a actualizar la propia app"
- S2: Chosen scope: "Descargar e instalar (Recommended)" — "Avisa en la app/sidebar, descarga el instalador oficial y lo ejecuta para actualizar. El instalador corre con su flujo normal."
- S3: Notify when a newer version exists through the existing notification channels (toast/overlay per existing toggles), at most once per version unless manually re-checked; dismissing a version stops re-notifying for that version only.
- S4: Automatic check at most once per 24h (persisted last-check), manual "Check now" bypasses throttle; checks fail silently (warn log only, no UI error noise).
- S5: Settings sidebar gets an Updates page under General showing current version, latest known version, last-check time, auto-check toggle, Check now, and Download & install when an update is available; an update banner also surfaces in the app when a newer version is known and not dismissed.
- S6: Download safety: fetch the official `OmniBar-Setup.exe` release asset over HTTPS, verify size and SHA256 against the release digest when published, and only then launch the installer (visible flow, no silent switches). Failed verification deletes the partial download and never launches.
- S7: All new UI copy via locale keys in en.json + es.json in the same change (parity gate passes); secrets invariant untouched (no credential reads; update check is unauthenticated); privacy docs updated for the new GitHub endpoint.
- S8: Existing behavior preserved: quota alerts, refresh loop, settings persistence for older settings.json (serde defaults), Store/winget channels unaffected (same installer binary).

## Tasks
- T1 (S1,S6): core version comparison (strip `v`, numeric dotted compare) + unit tests. Route: inline. Risk: 5 (feeds installer flow).
- T2 (S4,S6,S8): service settings fields (auto-check toggle, last-checked, dismissed version) mirrored across struct/Default/Patch/merge; new http/updates module (latest-release fetch, asset select, download+verify, launch). Route: inline. Risk: 5.
- T3 (S1,S3,S4): gpui Shell update state + throttled check hook + notify::dispatch_update respecting toast/overlay toggles. Route: inline. Risk: 5.
- T4 (S2,S5,S7): Settings Updates page + sidebar entry + in-app banner + reset entry + EN/ES locale keys. Route: inline. Risk: 5.
- T5 (S6,S7,S8): docs (privacy policy endpoints, submission note), explicit Inno CloseApplications config, full checks (core/service tests, locales, clippy, fmt, Windows compile), independent verifier, mem mirror. Route: inline + verifier. Risk: 5.

## Log
- L1 (2026-12-13): "Quiero hacer el sistema de notificaciones cuando esta disponible una nueva actualizacion y en la sidebar y app tambien lo que respecta a actualizar la propia app"
- L2 (2026-12-13): Scope decision answered: "Descargar e instalar (Recommended)".
- L3 (2026-12-13): Exploration handoff received (notify dispatch, settings 5-site pattern, sidebar Page registration, 15s/60s loops, version sources, no existing update check).
- L4 (2026-12-13): T1 done: core updates module (parse/compare/is_newer). RED observed (5 new tests failed against stub), then GREEN: cargo test -p core all suites ok.
- L5 (2026-12-13): T2 done: settings fields (auto-check/last-checked/dismissed) across struct/Default/Patch/merge/normalized + portable-import mapping; service http/updates fetch/parse/download-verify/launch. RED observed (3 failures vs stub), then GREEN: cargo test -p service 50 passed. Cargo.lock regenerated (stale 0.1.0 workspace entries -> 1.0.0 + sha2 edge).
- L6 (2026-12-13): T3 done: Shell update state + 24h-throttled check on the 60s alert tick (manual force path returns result), notify::dispatch_update_available via toast/overlay toggles, download+verify+launch orchestration. Inno iss gained explicit CloseApplications/RestartManager.
- L7 (2026-12-13): T4 done: Settings Updates page (current/latest/last-checked/auto-check toggle/check/download-install), accent banner on other Settings pages with dismiss, EN+ES keys (273 keys parity OK).
- L8 (2026-12-13): T5 own checks GREEN: cargo test -p core -p service all ok, clippy -p core -D warnings ok, fmt check ok, locale parity ok, Windows cargo xwin check (gpui, x86_64-pc-windows-msvc) ok after fixing update_banner visibility + import-mapping field. Privacy policy + submission docs updated for the GitHub endpoint. Pending: independent verifier (risk item 5), native review assess, merge to main.
- L9 (2026-12-13): Independent verifier: S1,S2,S4,S5,S7,S8 pass; 2 blockers (S3 notified-dedupe was session-only; S6 expectation-less asset could launch). Correction batch: persisted update_notified_version + should_notify_update(force re-notifies) + scroll tests; parse requires https + size>0 + well-formed sha256 digest, verify_download fails closed with no expectations (+verifier probe tests); core parse_version rejects non -/+ suffix junk; future last-checked timestamp is due; Latest row uses latest-known version; dead Download button removed. Own rechecks GREEN (core 81, service 55, xwin check --all-targets ok). Recheck of the 2 blockers requested.
