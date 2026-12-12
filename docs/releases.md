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
   `OmniBar-<tag>-windows.zip`. Release notes are generated from merged
   PRs (`--generate-notes`).
   For a local installer instead: `.\scripts\build-windows.ps1`, then
   compile `packaging\omnibar.iss` with Inno Setup (`ISCC.exe`).

## Signing (known gap)

Release binaries are currently **unsigned**. Windows Smart App Control and
some SmartScreen flows may block or warn on unsigned executables. Until the
project ships with a trusted certificate (e.g. SignPath free signing for
open source), expect that friction and document it in release notes.
Do not work around it by disabling user security features in instructions.

## Pre-release checklist

- [ ] `cargo test -p core`, `node scripts/check-locales.mjs`,
      `cargo fmt --all -- --check` green locally (CI also runs them)
- [ ] `cargo build --release --manifest-path crates/gpui/Cargo.toml --target x86_64-pc-windows-msvc`
      succeeds (or `.\scripts\build-windows.ps1`)
- [ ] Tray, panel, widget, and Settings smoke-tested on Windows
- [ ] Fresh exe actually contains the new UI (rebuild after UI changes —
      a stale exe is the classic "fix doesn't work" cause)
