# Build the OmniBar GPUI shell for Windows and stage the portable package.
# Output: target\package\OmniBar-GPUI\ (exe + README + LICENSE) and
#         target\package\OmniBar-GPUI-windows.zip
# Requires: Rust MSVC toolchain + Windows SDK (fxc.exe for GPUI shaders).
#
# -Sign additionally signs the payload exe and builds a signed Inno
# installer (target\package-installer\OmniBar-Setup.exe, uninstaller
# included) with Azure Artifact Signing (formerly Trusted Signing).
# Required env vars: AZURE_CODE_SIGNING_ACCOUNT_NAME,
# AZURE_CODE_SIGNING_CERTIFICATE_PROFILE_NAME, optionally
# AZURE_CODE_SIGNING_ENDPOINT (default https://eus.codesigning.azure.net/),
# ARTIFACT_SIGNING_DLIB (Azure.CodeSigning.Dlib.dll from the
# Microsoft.Trusted.Signing.Client NuGet package) and
# ARTIFACT_SIGNING_SIGNTOOL (Windows SDK x64 signtool.exe; auto-detected).
# Auth flows through DefaultAzureCredential: run `az login` locally with
# the Artifact Signing Certificate Profile Signer role assigned.
param([switch]$Sign)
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

if ($Sign) {
    $account = $env:AZURE_CODE_SIGNING_ACCOUNT_NAME
    $profile = $env:AZURE_CODE_SIGNING_CERTIFICATE_PROFILE_NAME
    $endpoint = $env:AZURE_CODE_SIGNING_ENDPOINT
    if (-not $endpoint) { $endpoint = "https://eus.codesigning.azure.net/" }
    if (-not $account -or -not $profile) {
        throw "-Sign requires AZURE_CODE_SIGNING_ACCOUNT_NAME and AZURE_CODE_SIGNING_CERTIFICATE_PROFILE_NAME"
    }
    $dlib = $env:ARTIFACT_SIGNING_DLIB
    if (-not $dlib -or -not (Test-Path $dlib)) {
        $found = Get-ChildItem "target\artifact-signing" -Recurse -Filter "Azure.CodeSigning.Dlib.dll" -ErrorAction SilentlyContinue | Where-Object { $_.FullName -match "\\x64\\" } | Select-Object -First 1
        if ($found) { $dlib = $found.FullName }
    }
    if (-not $dlib -or -not (Test-Path $dlib)) {
        throw "Azure.CodeSigning.Dlib.dll not found: set ARTIFACT_SIGNING_DLIB (Microsoft.Trusted.Signing.Client NuGet, bin\x64)"
    }
    $signtool = $env:ARTIFACT_SIGNING_SIGNTOOL
    if (-not $signtool -or -not (Test-Path $signtool)) {
        $sdkBin = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
        $foundTool = Get-ChildItem $sdkBin -Recurse -Filter "signtool.exe" -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match "\\x64\\" } | Sort-Object FullName -Descending | Select-Object -First 1
        if ($foundTool) { $signtool = $foundTool.FullName }
    }
    if (-not $signtool -or -not (Test-Path $signtool)) {
        throw "signtool.exe (x64) not found: set ARTIFACT_SIGNING_SIGNTOOL"
    }
    $signDir = "target\artifact-signing"
    New-Item -ItemType Directory -Force $signDir | Out-Null
    $metadata = Join-Path $signDir "metadata.json"
    @{ Endpoint = $endpoint; CodeSigningAccountName = $account; CertificateProfileName = $profile } |
        ConvertTo-Json | Set-Content $metadata -Encoding UTF8
    $env:ARTIFACT_SIGNING_DLIB = $dlib
    $env:ARTIFACT_SIGNING_SIGNTOOL = $signtool
    $env:ARTIFACT_SIGNING_METADATA = (Resolve-Path $metadata).Path
    & ".\scripts\sign-artifact-signing.ps1" -File "$stage\OmniBar-GPUI.exe"
}

$zip = "target\package\OmniBar-GPUI-windows.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path $stage -DestinationPath $zip
Write-Output "portable package: $zip"

if ($Sign) {
    $isccCmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    $iscc = if ($isccCmd) { $isccCmd.Source } else { "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" }
    if (-not (Test-Path $iscc)) { throw "ISCC.exe not found: install Inno Setup 6" }
    $signScript = (Resolve-Path "scripts\sign-artifact-signing.ps1").Path
    $signCmd = "trusted=powershell -ExecutionPolicy Bypass -NoProfile -File `"$signScript`" `$f"
    & $iscc /DTrustedSigning "/S$signCmd" "packaging\omnibar.iss"
    if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }
    $installer = "target\package-installer\OmniBar-Setup.exe"
    if (-not (Test-Path $installer)) { throw "Installer not produced: $installer" }
    & $env:ARTIFACT_SIGNING_SIGNTOOL verify /pa "$stage\OmniBar-GPUI.exe"
    if ($LASTEXITCODE -ne 0) { throw "payload signature verification failed" }
    & $env:ARTIFACT_SIGNING_SIGNTOOL verify /pa $installer
    if ($LASTEXITCODE -ne 0) { throw "installer signature verification failed" }
    Write-Output "signed installer: $installer"
} else {
    Write-Output "installer (optional): compile packaging\omnibar.iss with ISCC.exe, or re-run with -Sign for a signed installer"
}
