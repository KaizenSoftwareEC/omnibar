# Releases

## Cutting a release

1. Bump the version in all three places (they must agree):
   - `package.json` → `version`
   - `src-tauri/tauri.conf.json` → `version`
   - `src-tauri/src/main.rs` → the `OmniBar/x.y.z` user-agent string in
     `auth_http_client()`
2. Move the `[Unreleased]` section of [CHANGELOG.md](../CHANGELOG.md) under
   the new version heading with today's date.
3. Tag and push: `git tag v0.2.0 && git push origin v0.2.0`
4. `.github/workflows/release.yml` builds on `windows-latest` and publishes
   a GitHub Release with:
   - the NSIS installer (`…-setup.exe`) from the Tauri bundle
   - the portable `omnibar.exe`
   Release notes are generated from merged PRs (`--generate-notes`).

## Signing (known gap)

Release binaries are currently **unsigned**. Windows Smart App Control and
some SmartScreen flows may block or warn on unsigned executables. Until the
project ships with a trusted certificate (e.g. SignPath free signing for
open source), expect that friction and document it in release notes.
Do not work around it by disabling user security features in instructions.

## Pre-release checklist

- [ ] `cargo test -p omnibar-core`, `npm run i18n:check`,
      `npm run themes:check`, `npm run build` green locally (CI also runs them)
- [ ] `cargo tauri build` succeeds and the installer installs/uninstalls cleanly
- [ ] Tray, panel, widget, and Settings smoke-tested on Windows
- [ ] Fresh exe actually contains the new frontend (rebuild after frontend
      changes — a stale exe is the classic "fix doesn't work" cause)
