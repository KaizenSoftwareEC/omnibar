# Build the OmniBar GPUI shell for Windows and stage the portable package.
# Output: target\package\OmniBar-GPUI\ (exe + README + LICENSE) and
#         target\package\OmniBar-GPUI-windows.zip
# Requires: Rust MSVC toolchain + Windows SDK (fxc.exe for GPUI shaders).
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

cargo build --release --manifest-path crates/gpui/Cargo.toml --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

$stage = "target\package\OmniBar-GPUI"
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item "target\x86_64-pc-windows-msvc\release\gpui.exe" "$stage\OmniBar-GPUI.exe" -Force
Copy-Item "packaging\README.txt" "$stage\README.txt" -Force
Copy-Item "LICENSE" "$stage\LICENSE.txt" -Force

$zip = "target\package\OmniBar-GPUI-windows.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path $stage -DestinationPath $zip
Write-Output "portable package: $zip"
Write-Output "installer (optional): compile packaging\omnibar.iss with ISCC.exe"
