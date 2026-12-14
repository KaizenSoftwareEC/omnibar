# Releases

## Cutting a release

1. Bump the version in **one** place: `Cargo.toml` →
   `[workspace.package] version` (all crates inherit it; the
   `OmniBar/x.y.z` user-agent in `service` follows automatically).
2. Move the `[Unreleased]` section of [CHANGELOG.md](../CHANGELOG.md) under
   the new version heading with today's date.
3. Tag and push: `git tag v0.2.0 && git push origin v0.2.0`
4. `.github/workflows/release.yml` builds on `windows-latest` (MSVC + fxc
   present) and publishes a GitHub Release with the portable zip
   `OmniBar-<tag>-windows.zip` and the Inno installer `OmniBar-Setup.exe`.
   Release notes are generated from merged PRs (`--generate-notes`).
   For a local signed installer instead: `.\scripts\build-windows.ps1 -Sign`
   (see Signing below); without `-Sign` it prints the manual unsigned
   `ISCC.exe packaging\omnibar.iss` path.

## Signing (Azure Artifact Signing)

Release binaries are signed with **Azure Artifact Signing** (formerly
Trusted Signing): SHA256 file digest, RFC3161 timestamp
(`http://timestamp.acs.microsoft.com`, SHA256). The payload
`OmniBar-GPUI.exe`, the Inno `OmniBar-Setup.exe`, and the generated
uninstaller (`SignedUninstaller`) are all signed — Microsoft Store
policy 10.2.9 requires every PE file in the package to chain to the
Microsoft Trusted Root Program, and v1.0.0 was rejected for shipping
unsigned. CI verifies signatures (`signtool verify /pa`) before
publishing and fails the release if verification fails.

One-time account-holder setup (Settings in Azure + GitHub):

| Where | Name | Value |
| --- | --- | --- |
| Azure | Artifact Signing account + certificate profile | Identity validated as **Kaizen Software** (must match the Partner Center publisher display name); profile signer role assigned |
| GitHub variable | `AZURE_CODE_SIGNING_ACCOUNT_NAME` | Artifact Signing account name |
| GitHub variable | `AZURE_CODE_SIGNING_CERTIFICATE_PROFILE_NAME` | Certificate profile name |
| GitHub variable (optional) | `AZURE_CODE_SIGNING_ENDPOINT` | e.g. `https://eus.codesigning.azure.net/` (default) |
| GitHub secret | `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID` | OIDC app registration used by `azure/login` |

Without the signing variables the workflow still builds, but warns
`UNSIGNED` and the binaries will trip SmartScreen/Smart App Control
and fail Store certification. Do not work around it by disabling user
security features in instructions. Locally, `-Sign` uses the same
signing script via `az login` (DefaultAzureCredential).

## Pre-release checklist

- [ ] `cargo test -p core`, `node scripts/check-locales.mjs`,
      `cargo fmt --all -- --check` green locally (CI also runs them)
- [ ] `cargo build --release --manifest-path crates/gpui/Cargo.toml --target x86_64-pc-windows-msvc`
      succeeds (or `.\scripts\build-windows.ps1`)
- [ ] Tray, panel, widget, and Settings smoke-tested on Windows
- [ ] Fresh exe actually contains the new UI (rebuild after UI changes —
      a stale exe is the classic "fix doesn't work" cause)
