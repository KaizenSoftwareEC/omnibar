## What changes

<!-- One or two sentences. Link the issue if there is one. -->

## Type

- [ ] Bug fix
- [ ] Feature
- [ ] Theme / appearance
- [ ] Docs / chore

## Checks (must pass locally — see CONTRIBUTING.md)

- [ ] `cargo test -p omnibar-core` (if Rust/core changed)
- [ ] `npm run i18n:check` (if any user-facing string changed — key added to **both** locales)
- [ ] `npm run themes:check` (if theme tokens/registry changed)
- [ ] `npm run build` (TypeScript + Vite)
- [ ] `cargo fmt --all -- --check` and `cargo clippy -p omnibar-core --all-targets -- -D warnings` (if Rust changed)
- [ ] Manual smoke test in the desktop app when UI/windows behavior changed

## Security checklist

- [ ] No secrets, tokens, cookies, or raw provider responses are logged, printed, or returned to the frontend
- [ ] No native-styled controls (`<select>`, spinners, unstyled buttons) — centralized `src/components/ui/` components only
- [ ] Theme colors via `var(--…)` tokens only (no hardcoded colors in components)
- [ ] Conventional Commit title, no AI-attribution trailers

## Screenshots (UI changes)

<!-- Before/after if applicable. -->
