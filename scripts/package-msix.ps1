# Build an MSIX package from the staged portable OmniBar-GPUI package.
# Output: target\package-msix\OmniBar_<version>_x64.msix
#
# For Microsoft Store submission the package does NOT need a CA-trusted
# signature; the Store re-signs it during publishing. It DOES need an
# Identity Name and Publisher string that match the reserved Store app.
# Get those from Partner Center after reserving the app name, then set
# them as GitHub variables (or pass them as parameters / env vars here).
param(
    [string]$IdentityName = $env:MSIX_IDENTITY_NAME,
    [string]$Publisher = $env:MSIX_PUBLISHER,
    [string]$Version = $env:MSIX_VERSION,
    [string]$MakeAppx = $env:MSIX_MAKEAPPX,
    [string]$SourceDir = "target\package\OmniBar-GPUI",
    [string]$OutDir = "target\package-msix"
)
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $IdentityName) { throw "MSIX Identity Name is required (set MSIX_IDENTITY_NAME or pass -IdentityName). Get it from Partner Center after reserving the app name." }
if (-not $Publisher) { throw "MSIX Publisher is required (set MSIX_PUBLISHER or pass -Publisher). Get it from Partner Center; it must match the Store-assigned publisher (e.g. CN=...)." }
if (-not $Version) {
    # Cargo uses semver; MSIX requires 4-part version. Take major.minor.patch and append .0
    $cargo = Get-Content "Cargo.toml" | Select-String -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
    if (-not $cargo) { throw "Could not read version from Cargo.toml" }
    $v = $cargo.Matches.Groups[1].Value
    $parts = $v -split '\.'
    while ($parts.Length -lt 3) { $parts += '0' }
    $Version = "$($parts[0]).$($parts[1]).$($parts[2]).0"
}
if (-not (Test-Path $SourceDir)) { throw "Source package not found: $SourceDir. Run scripts/build-windows.ps1 first." }

# Locate makeappx.exe (Windows SDK) if not provided
if (-not $MakeAppx -or -not (Test-Path $MakeAppx)) {
    $candidates = @(
        "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.0.22621.0\x64\makeappx.exe",
        "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.0.22000.0\x64\makeappx.exe",
        "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.0.19041.0\x64\makeappx.exe",
        "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.0.18362.0\x64\makeappx.exe"
    )
    $MakeAppx = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $MakeAppx) {
        $found = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Recurse -Filter "makeappx.exe" -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '\\x64\\' } | Sort-Object FullName -Descending | Select-Object -First 1
        if ($found) { $MakeAppx = $found.FullName }
    }
}
if (-not $MakeAppx -or -not (Test-Path $MakeAppx)) { throw "makeappx.exe (x64) not found. Install the Windows SDK or set MSIX_MAKEAPPX." }

$work = "$OutDir\staging"
if (Test-Path $work) { Remove-Item -Recurse -Force $work }
New-Item -ItemType Directory -Force $work | Out-Null
New-Item -ItemType Directory -Force "$work\assets" | Out-Null

# Copy payload
Copy-Item "$SourceDir\*" $work -Recurse -Force

# Generate manifest from template
$manifestTemplate = Get-Content "packaging\AppxManifest.xml.template" -Raw
$manifest = $manifestTemplate `
    -replace '__MSIX_IDENTITY_NAME__', $IdentityName `
    -replace '__MSIX_PUBLISHER__', $Publisher `
    -replace '__MSIX_VERSION__', $Version
$manifest | Set-Content "$work\AppxManifest.xml" -Encoding UTF8

# Generate required Store assets from the 300x300 logo (best-effort; if
# ImageMagick is not present, the caller must provide the assets manually).
$logo = "docs\store\logo-300.png"
$magick = Get-Command magick -ErrorAction SilentlyContinue
if ($magick -and (Test-Path $logo)) {
    & $magick.Source "$logo" -resize 50x50 "$work\assets\StoreLogo.png"
    & $magick.Source "$logo" -resize 150x150 "$work\assets\Square150x150Logo.png"
    & $magick.Source "$logo" -resize 44x44 "$work\assets\Square44x44Logo.png"
} else {
    Write-Warning "ImageMagick not found; MSIX assets may be missing. Provide 50x50 StoreLogo.png, 150x150 Square150x150Logo.png and 44x44 Square44x44Logo.png under packaging/msix-assets/ (they will be copied to assets/)."
    if (Test-Path "packaging\msix-assets") {
        Copy-Item "packaging\msix-assets\*" "$work\assets\" -Force
    }
}

$msix = "$OutDir\OmniBar_$Version`_x64.msix"
if (Test-Path $msix) { Remove-Item $msix -Force }
& $MakeAppx pack /d $work /p $msix /o
if ($LASTEXITCODE -ne 0) { throw "makeappx failed" }

Write-Output "MSIX package: $msix"
