# Microsoft Store submission checklist — OmniBar (MSIX)

> The previous v1.0.0 submission as a Win32 EXE app was **rejected under
> Microsoft Store policy 10.2.9** because `OmniBar-Setup.exe` was unsigned.
> The Store re-signs MSIX packages for free during publishing, so OmniBar is
> now submitted as an **MSIX packaged app**. The Win32 app name in Partner
> Center was deleted and the app name reserved again as an MSIX packaged app.

## Required one-time setup (account holder only)

1. In [Partner Center](https://partner.microsoft.com/dashboard), go to
   **Apps and games → OmniBar by KaizenSoftwareEC** (the old Win32 product).
   Delete that product to free the name.
2. Create a new product: **+ New product → MSIX packaged app**, name:
   **OmniBar**.
3. After reserving the name, open the new product → **Product identity**.
   Copy exactly:
   - **Package identity name** (e.g. `KaizenSoftwareEC.OmniBar`)
   - **Publisher** (e.g. `CN=Kaizen Software, O=Kaizen Software, ...`)
4. In the GitHub repository, add these as **repository variables** (not
   secrets): `MSIX_IDENTITY_NAME` and `MSIX_PUBLISHER`. Optionally set
   `MSIX_VERSION` (4-part version); if omitted the workflow derives it from
   `Cargo.toml` (e.g. `1.1.1.0`).

## Per-release submission steps

1. Bump the version in `Cargo.toml` `[workspace.package] version` and in
   `packaging/omnibar.iss` `#define MyAppVersion` (the EXE installer keeps
   being built for direct/GitHub downloads).
2. Tag and push: `git tag v1.2.0 && git push origin v1.2.0`
3. `.github/workflows/release.yml` builds:
   - `OmniBar-v<tag>-windows.zip` (portable, unsigned, direct downloads)
   - `OmniBar-Setup.exe` (Inno installer, unsigned, direct downloads)
   - `OmniBar_<version>_x64.msix` (Store package, unsigned — the Store
     re-signs it)
4. Download the `.msix` from the GitHub Release assets and copy it to
   `docs/downloads/v<version>/OmniBar_<version>_x64.msix`. Commit and push so
   GitHub Pages serves it directly (HTTP 200, no redirects).
5. In Partner Center → **Packages**, add the package with the direct URL:
   ```
   https://kaizensoftwareec.github.io/omnibar/downloads/v<version>/OmniBar_<version>_x64.msix
   ```
   Architecture: **x64**. Languages: EN, ES.
6. Complete **Pricing and availability** (Free; all markets),
   **Properties** (Category: Developer tools; privacy policy URL below),
   **Store listings** (EN + ES), and **Age ratings**.
7. In **Notes for certification**, paste:
   > OmniBar is a quota viewer for AI services (Antigravity, Claude, Codex,
   > Kimi). It launches to a tray icon and an edge widget; without signing in
   > it shows guided empty states and full Settings. Live quota data requires
   > the user's own provider credentials (browser sign-in or pasted access
   > key, stored only in Windows Credential Manager). Testers can verify
   > launch, navigation, settings persistence and empty/error states without
   > an account. No account creation is required inside the app itself.
8. Submit for certification.

## Package URLs

| Version | Type | URL |
| --- | --- | --- |
| v1.0.0 (rejected) | EXE installer | `https://kaizensoftwareec.github.io/omnibar/downloads/v1.0.0/OmniBar-Setup.exe` — **do not resubmit** |
| current | MSIX package | `https://kaizensoftwareec.github.io/omnibar/downloads/v<version>/OmniBar_<version>_x64.msix` |

## Static links

- Privacy policy: https://kaizensoftwareec.github.io/omnibar/privacy-policy.html
- Support / website: https://github.com/KaizenSoftwareEC/omnibar
- Product ID: `509fb86a-11ae-4ae7-8891-d00240b52977` (old Win32; new MSIX
  product will have a new ID)

## Known certification risks / mitigations

- **Functional tests without credentials**: mitigated by the notes above;
  empty states are fully navigable (Settings, panel, widget).
- **Policy 10.2.9**: resolved by submitting as MSIX; the Store signs the
  package. The MSIX is submitted unsigned — do not purchase a code signing
  certificate for it.
- **Network behavior**: outbound HTTPS only to the four provider endpoints
  listed in the privacy policy, plus the unauthenticated GitHub update check
  (`api.github.com` + release download host). No analytics/telemetry.

## After approval

- Update the README and CHANGELOG with the Microsoft Store link.
- Future versions: bump version, tag, release, copy the new `.msix` to
  `docs/downloads/v<version>/`, and create a new Store submission.
