# Quickstart — build OmniBar from source

## Prerequisites

- **Node.js 20+** and **Rust 1.77+** (`rustup`)
- **Windows** for the full desktop shell: Visual Studio Build Tools
  (MSVC + Windows SDK) and the **WebView2 runtime** (preinstalled on
  Windows 11; Evergreen bootloader on older systems)
- Linux/macOS: frontend-only development works (`npm run dev`); the Tauri
  shell targets Windows (cross-compile below for testing the exe)

## Run in development

```powershell
npm install
cargo tauri dev        # desktop app with HMR frontend
```

Browser-only: `npm run dev` then open the Vite URL. Outside the desktop app
there is no demo data — panels show the honest empty state.

## Checks (CI runs these; see CONTRIBUTING.md)

```powershell
cargo test -p omnibar-core
npm run i18n:check
npm run themes:check
npm run build
cargo fmt --all -- --check
cargo clippy -p omnibar-core --all-targets -- -D warnings
```

## Build the Windows installer (.exe)

```powershell
npm run build                                     # frontend → dist/
cargo tauri build --target x86_64-pc-windows-msvc  # NSIS installer + portable exe
```

Artifacts land in `target/x86_64-pc-windows-msvc/release/` (portable
`omnibar.exe`) and `…/release/bundle/nsis/` (installer).

### Cross-compile from Linux/WSL (Docker xwin)

The maintainer builds with a prepared Docker image (rust + clang/lld/
llvm-rc + cargo-xwin):

```bash
npm run build
docker run --rm -v "$PWD:/work" -w /work omnibar-xwin:latest \
  cargo xwin build --release --target x86_64-pc-windows-msvc
```

Then copy `target/x86_64-pc-windows-msvc/release/omnibar.exe` to Windows
(`stop the running app first — a running exe cannot be overwritten`).

> **Note:** builds are unsigned. Windows Smart App Control may block an
> unsigned binary from some paths; the NSIS installer from CI releases is
> the supported distribution route. See docs/releases.md.
