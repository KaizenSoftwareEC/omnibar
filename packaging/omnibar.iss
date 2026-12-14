; OmniBar installer (Inno Setup 6).
; Build the portable stage first:  .\scripts\build-windows.ps1
; Then compile:                    ISCC.exe packaging\omnibar.iss
; Output: target\package-installer\OmniBar-Setup.exe (per-user install).

#define MyAppName "OmniBar"
#define MyAppVersion "1.1.1"
#define MyAppExeName "OmniBar-GPUI.exe"

[Setup]
AppId={{8E7B9C4A-5D3F-4E2A-B6C1-9F0A7D5E2B48}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher=Kaizen Software
SetupIconFile=icon.ico
DefaultDirName={localappdata}\Programs\OmniBar
DefaultGroupName=OmniBar
PrivilegesRequired=lowest
; In-app updates download this installer while OmniBar is running:
; let Setup close the running app (Restart Manager) before replacing
; the exe, then the postinstall launch below starts the new version.
CloseApplications=yes
RestartManager=yes
OutputDir=..\target\package-installer
OutputBaseFilename=OmniBar-Setup
Compression=lzma
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\{#MyAppExeName}
; When compiled with /DTrustedSigning (see scripts/build-windows.ps1 -Sign
; and .github/workflows/release.yml), sign Setup + the generated
; uninstaller with the "trusted" sign tool passed via ISCC /S.
; Microsoft Store policy 10.2.9 requires SHA256+ signatures chaining to
; the Microsoft Trusted Root Program for the installer and its PE files.
#ifdef TrustedSigning
SignTool=trusted
SignedUninstaller=yes
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
#ifdef TrustedSigning
Source: "..\target\package\OmniBar-GPUI\OmniBar-GPUI.exe"; DestDir: "{app}"; Flags: ignoreversion signonce
#else
Source: "..\target\package\OmniBar-GPUI\OmniBar-GPUI.exe"; DestDir: "{app}"; Flags: ignoreversion
#endif
Source: "..\target\package\OmniBar-GPUI\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\package\OmniBar-GPUI\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\OmniBar"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\OmniBar"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#MyAppName}}"; Flags: nowait postinstall skipifsilent
