# Sign one file with Azure Artifact Signing (formerly Trusted Signing).
# Used directly for the payload exe and as the Inno Setup sign tool
# (see packaging/omnibar.iss, SignTool=trusted / SignedUninstaller=yes).
#
# Required env vars (set by scripts/build-windows.ps1 -Sign or CI):
#   ARTIFACT_SIGNING_SIGNTOOL  path to Windows SDK x64 signtool.exe
#   ARTIFACT_SIGNING_DLIB      path to Azure.CodeSigning.Dlib.dll
#   ARTIFACT_SIGNING_METADATA  path to metadata.json
#                              { Endpoint, CodeSigningAccountName, CertificateProfileName }
# Authentication is handled by the dlib via DefaultAzureCredential
# (azure/login OIDC in CI, or `az login` locally). The signing account
# signer role (Artifact Signing Certificate Profile Signer) is required.
param(
    [Parameter(Mandatory = $true)][string]$File,
    [string]$SignToolPath = $env:ARTIFACT_SIGNING_SIGNTOOL,
    [string]$DlibPath = $env:ARTIFACT_SIGNING_DLIB,
    [string]$MetadataPath = $env:ARTIFACT_SIGNING_METADATA
)
$ErrorActionPreference = "Stop"

foreach ($req in @(
    @{ Name = "signtool ($SignToolPath)"; Ok = $SignToolPath -and (Test-Path $SignToolPath) },
    @{ Name = "dlib ($DlibPath)"; Ok = $DlibPath -and (Test-Path $DlibPath) },
    @{ Name = "metadata ($MetadataPath)"; Ok = $MetadataPath -and (Test-Path $MetadataPath) }
)) {
    if (-not $req.Ok) { throw "Artifact Signing prerequisite missing: $($req.Name)" }
}
if (-not (Test-Path $File)) { throw "File to sign not found: $File" }

& $SignToolPath sign /v /fd SHA256 `
    /tr "http://timestamp.acs.microsoft.com" /td SHA256 `
    /dlib "$DlibPath" /dmdf "$MetadataPath" "$File"
if ($LASTEXITCODE -ne 0) { throw "signtool failed for $File" }
Write-Output "signed (SHA256, RFC3161 timestamp): $File"
