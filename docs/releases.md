# Releases

## Cutting a release

1. Bump the version in **one** place: `Cargo.toml` →
   `[workspace.package] version` (all crates inherit it; the
   `OmniBar/x.y.z` user-agent in `service` follows automatically).
2. Move the `[Unreleased]` section of [CHANGELOG.md](../CHANGELOG.md) under
   the new version heading with today's date.
3. Tag and push: `git tag v0.2.0 && git push origin v0.2.0`
4. `.github/workflows/release.yml` builds on `windows-latest` (MSVC + fxc
   present) and publishes a GitHub Release with:
   - portable zip `OmniBar-<tag>-windows.zip`
   - Inno installer `OmniBar-Setup.exe` (for direct downloads; unsigned)
   - MSIX package `OmniBar_<version>_x64.msix` (for Microsoft Store;
     the Store re-signs it, no certificate needed)
   Release notes are generated from merged PRs (`--generate-notes`).
   For a local installer: `.\scripts\build-windows.ps1`, then compile
   `packaging\omnibar.iss` with Inno Setup (`ISCC.exe`). For a local MSIX:
   `.\scripts\package-msix.ps1` (requires `MSIX_IDENTITY_NAME` and
   `MSIX_PUBLISHER` from Partner Center).

## Microsoft Store distribution (MSIX)

OmniBar is submitted to the Microsoft Store as an **MSIX packaged app**.
Microsoft re-signs MSIX packages during publishing, so no code signing
certificate is required. The previous v1.0.0 submission as a Win32 EXE
was rejected under policy 10.2.9 because `OmniBar-Setup.exe` was unsigned;
switching to MSIX resolves that.

One-time account-holder setup (Partner Center + GitHub):

| Where | Name | Value |
| --- | --- | --- |
| Partner Center | App name reservation | Delete old Win32 product, create new **MSIX packaged app**, reserve **OmniBar** |
| Partner Center | `Package identity name` | e.g. `KaizenSoftwareEC.OmniBar` |
| Partner Center | `Publisher` | e.g. `CN=Kaizen Software, O=Kaizen Software, ...` |
| GitHub variable | `MSIX_IDENTITY_NAME` | Paste Partner Center *Package identity name* |
| GitHub variable | `MSIX_PUBLISHER` | Paste Partner Center *Publisher* string exactly |
| GitHub variable (optional) | `MSIX_VERSION` | 4-part version like `1.1.1.0`; derived from `Cargo.toml` if omitted |

Without `MSIX_IDENTITY_NAME` and `MSIX_PUBLISHER` the workflow still
publishes the portable zip and EXE installer, but warns that the MSIX
was not built and the Store package must be produced manually or by
re-running after setting the variables.

## Pre-release checklist

- [ ] `cargo test -p core`, `node scripts/check-locales.mjs`,
      `cargo fmt --all -- --check` green locally (CI also runs them)
- [ ] `cargo build --release --manifest-path crates/gpui/Cargo.toml --target x86_64-pc-windows-msvc`
      succeeds (or `./scriptsuild-windows.ps1`)
- [ ] Tray, panel, widget, and Settings smoke-tested on Windows
- [ ] Fresh exe actually contains the new UI (rebuild after UI changes —
      a stale exe is the classic "fix doesn't work" cause)
- [ ] If this release is for the Store: MSIX built by CI or locally with
      `./scripts/package-msix.ps1` and copied to
      `docs/downloads/v<version>/OmniBar_<version>_x64.msix`
