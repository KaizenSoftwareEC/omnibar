# Microsoft Store submission checklist — OmniBar v1.0.0

> **Historical (v1.0.0 submission, REJECTED under policy 10.2.9 — unsigned EXE).**
> Steps 1–8 below describe that original submission; do NOT resubmit the
> v1.0.0 package URL. Resubmissions follow the signed-build rules in
> "Known certification risks" and "After approval" below.

Prepared package (same installer as the GitHub release and winget):

- **File**: `OmniBar-Setup.exe` (v1.0.0, Inno Setup, per-user install, silent switches `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART`, registered uninstaller)
- **SHA256**: `8EA695DA42885B5B3CAE626C19E6BFA5E7B788CD3F0ECD1E1CE1DFBCA71751C1`
- **Source build**: tag `v1.0.0` in this repo (release asset is the same file)
- **Privacy policy**: https://kaizensoftwareec.github.io/omnibar/privacy-policy.html (live, GitHub Pages from `/docs`)
- **Screenshots**: `docs/store/screenshots/01-panel.png`, `02-settings.png` (1920×1080 desktop captures)
- **Logo**: `docs/store/logo-300.png`
- **Listing texts**: `docs/store-listing.md` (EN primary + ES additional listing, keywords, age-rating answers)

## Submission steps (Partner Center, browser — account holder only)

1. [Partner Center](https://partner.microsoft.com/dashboard) → **Apps and games → + New product → MSIX or EXE app**, name: **OmniBar** (reserve the name).
2. **Packages**: add a package with **direct URL** `https://kaizensoftwareec.github.io/omnibar/downloads/v1.0.0/OmniBar-Setup.exe` (architecture x64, type EXE, languages EN+ES, installer parameters `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART`). Do **not** use the GitHub Releases asset URL — it 302-redirects to a signed CDN URL and Partner Center rejects redirecting package URLs. The Pages copy is the identical binary (same SHA256) served with HTTP 200; keep its bytes unchanged after submission.
3. **Pricing and availability**: Free; markets: all.
4. **Properties**: category **Developer tools**; privacy policy URL above; support contact email (required for company accounts); website: https://github.com/KaizenSoftwareEC/omnibar
5. **Store listings**: paste EN description/features/keywords from `docs/store-listing.md`, add the ES listing with the Spanish texts, upload both screenshots and the 300×300 logo.
6. **Age ratings**: complete the questionnaire using the suggested answers in `docs/store-listing.md` (no objectionable content; no publisher data collection — credentials stay on the device).
7. **Submission options / Notes for certification** (important): the app needs the *tester's own* provider accounts to show live quota. Suggested note:
   > OmniBar is a quota viewer for AI services (Antigravity, Claude, Codex, Kimi). It launches to a tray icon and an edge widget; without signing in it shows guided empty states and full Settings. Live quota data requires the user's own provider credentials (browser sign-in or pasted access key, stored only in Windows Credential Manager) — testers can verify launch, navigation, settings persistence and empty/error states without an account. No account creation is required inside the app itself.
8. Submit for certification. Typical turnaround: a few days; expect possible feedback loops on listing metadata.

## Known certification risks

- **Functional tests without credentials**: mitigated by the notes above; empty states are fully navigable (Settings, panel, widget).
- **Unsigned EXE (v1.0.0 REJECTED, policy 10.2.9)**: the v1.0.0 submission was rejected because `OmniBar-Setup.exe` was unsigned — Store EXE submissions are NOT exempt. Resubmissions must use a signed build (Azure Artifact Signing, SHA256, payload + installer + uninstaller; see `docs/releases.md` Signing). Verify before submitting: `signtool verify /pa OmniBar-Setup.exe` must pass, and the Pages copy at the new `docs/downloads/v<version>/` URL must be byte-identical to the signed release asset. Keep the rejected v1.0.0 Pages file untouched; submit the new version under its own URL.
- **Network behavior**: outbound HTTPS only to the four provider endpoints listed in the privacy policy, plus the unauthenticated GitHub update check (`api.github.com` + release download host, user-installable only, sends only the app version); no analytics/telemetry (stated in the policy and true in code).

## After approval

- Announce the Store link in the GitHub release notes and README.
- Future versions: bump `version` in the root `Cargo.toml` + `MyAppVersion` in `packaging/omnibar.iss`, rebuild **signed** (CI release publishes the signed `OmniBar-Setup.exe`; local equivalent is `.\scripts\build-windows.ps1 -Sign`), cut the new GitHub release, update the winget manifest hash, copy the new signed installer to `docs/downloads/v<version>/OmniBar-Setup.exe` (the app's update checker downloads from GitHub Releases and verifies the published digest; the Store submission uses the Pages copy), and create a new Store submission with the new package. Never submit an unsigned build: confirm the Artifact Signing variables are set on the release run and `signtool verify /pa` passes on the exact Pages bytes.
