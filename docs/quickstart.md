# Quickstart — build OmniBar from source

## Prerequisites

- **Rust** with the MSVC toolchain (`rustup`)
- **Windows** for the full desktop shell: Visual Studio Build Tools
  (MSVC C++ build tools + Windows SDK — the SDK also provides `fxc.exe`
  for GPUI's D3D11 shaders)
- **Node.js 20+** only for the locale parity check script
- Linux/macOS: core/service tests run headless; the GPUI shell targets
  Windows (cross-compile below for testing the exe)

## Run in development

```powershell
cargo run --manifest-path crates/gpui/Cargo.toml   # desktop app (Windows/MSVC)
```

The app lives in the system tray; click the tray icon or use the startup
toggles in Settings → General to show the panel/widget. With nothing
configured the panel shows the honest empty state.

## Checks (CI runs these; see CONTRIBUTING.md)

```powershell
cargo test -p core
node scripts/check-locales.mjs
cargo fmt --all -- --check
cargo clippy -p core --all-targets -- -D warnings
cargo build --release --manifest-path crates/gpui/Cargo.toml --target x86_64-pc-windows-msvc
```

> The release profile uses fat LTO + `opt-level = "s"` (see the workspace
> `Cargo.toml`), so a from-scratch release build takes several minutes
> instead of seconds; incremental debug/check builds are unaffected.

## Build the portable package (.zip)

```powershell
.\scripts\build-windows.ps1
```

Produces `target\package\OmniBar-GPUI\OmniBar-GPUI.exe` (portable,
unzip-and-run) and `target\package\OmniBar-GPUI-windows.zip`. For an
installer, compile `packaging\omnibar.iss` with Inno Setup (`ISCC.exe`)
after running the script.

## Cross-compile from Linux/WSL (Docker xwin)

GPUI's D3D11 renderer embeds HLSL shaders compiled by **`fxc.exe`**
(SM4.1 DXBC). DXC output is DXIL and **incompatible** — do not use it.
Compile the 16 shaders once on Windows with the SDK's fxc:

```powershell
# on Windows, once:
foreach ($m in "quad","opaque_quad","shadow","path_tile","underline","monochrome_sprite","subpixel_sprite","polychrome_sprite") {
  & fxc.exe /nologo /T vs_4_1 /E "${m}_vertex"   /Fo "out\${m}_vs.cso" /O3 shaders.hlsl
  & fxc.exe /nologo /T ps_4_1 /E "${m}_fragment" /Fo "out\${m}_ps.cso" /O3 shaders.hlsl
}
```

(`shaders.hlsl` ships in the `gpui_renderer_d3d11` crate cache:
`~/.cargo/registry/src/*/gpui_renderer_d3d11-*/src/shaders.hlsl`.)

Then cross-compile with those `.cso` files:

```bash
docker run --rm -e GPUI_SHADERS_DIR=/work/target/gpui-shaders-fxc \
  -v "$PWD:/work" -w /work omnibar-xwin:latest \
  cargo xwin build --release --manifest-path crates/gpui/Cargo.toml --target x86_64-pc-windows-msvc
```

Copy `target/x86_64-pc-windows-msvc/release/gpui.exe` to Windows
(stop the running app first — a running exe cannot be overwritten). On a
real Windows/MSVC machine none of this is needed: the GPUI build script
runs `fxc.exe` itself, which is how CI builds it.

> **Note:** builds are unsigned. Windows Smart App Control may block an
> unsigned binary from some paths. See docs/releases.md.
