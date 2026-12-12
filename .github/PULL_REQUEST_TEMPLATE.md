## What changes

<!-- One or two sentences. Link the issue if there is one. -->

## Type

- [ ] Bug fix
- [ ] Feature
- [ ] Theme / appearance
- [ ] Docs / chore

## Checks (must pass locally — see CONTRIBUTING.md)

- [ ] `cargo test -p omnibar-core` (if Rust/core changed)
- [ ] `node scripts/check-locales.mjs` (if any user-facing string changed — key added to **both** locales)
- [ ] `cargo build --release -p omnibar-gpui --target x86_64-pc-windows-msvc` (if the GPUI shell changed)
- [ ] `cargo fmt --all -- --check` and `cargo clippy -p omnibar-core --all-targets -- -D warnings` (if Rust changed)
- [ ] Manual smoke test in the desktop app when UI/windows behavior changed

## Security checklist

- [ ] No secrets, tokens, cookies, or raw provider responses are logged, printed, or exposed to the UI
- [ ] No hardcoded colors or user-facing strings in views — `ThemeTokens` and locale keys only
- [ ] Theme colors via `var(--…)` tokens only (no hardcoded colors in components)
- [ ] Conventional Commit title, no AI-attribution trailers

## Screenshots (UI changes)

<!-- Before/after if applicable. -->
