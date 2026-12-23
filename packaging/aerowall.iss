; =============================================================================
; AeroWall v1.0.0 — Per-User Windows Installer (Inno Setup 6)
; Zero UAC / Administrator privileges required (NFR-SEC-01)
; =============================================================================

#define MyAppName "AeroWall"
#define MyAppVersion "1.0.1"
#define MyAppPublisher "AeroWall Project"
#define MyAppURL "https://github.com/tinhBa180906/AeroWall"
#define MyAppEngineExe "aerowall-engine.exe"
#define MyAppStudioExe "aerowall-studio.exe"

[Setup]
AppId={{8E2D4C9A-7B11-4F3B-9D82-AEROWALL1000}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
OutputDir=..\dist
OutputBaseFilename=AeroWall-v{#MyAppVersion}-win64-setup
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
UninstallDisplayIcon={app}\{#MyAppEngineExe}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Launch AeroWall automatically when Windows starts (HKCU, zero UAC)"; GroupDescription: "Startup:"

[Files]
Source: "..\dist\AeroWall-v{#MyAppVersion}-win64\{#MyAppEngineExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\AeroWall-v{#MyAppVersion}-win64\{#MyAppStudioExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\AeroWall-v{#MyAppVersion}-win64\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\AeroWall-v{#MyAppVersion}-win64\USER_GUIDE.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\AeroWall-v{#MyAppVersion}-win64\RELEASE_NOTES_v1.0.0.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppEngineExe}"
Name: "{group}\{#MyAppName} Settings Studio"; Filename: "{app}\{#MyAppStudioExe}"
Name: "{group}\User Guide"; Filename: "{app}\USER_GUIDE.md"
Name: "{group}\Uninstall {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppEngineExe}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "AeroWall"; ValueData: """{app}\{#MyAppEngineExe}"""; Flags: uninsdeletevalue; Tasks: autostart
; Ensure HKCU Run entry is always cleaned on uninstall even if enabled later from System Tray or Studio
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "AeroWall"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#MyAppEngineExe}"; Description: "Launch {#MyAppName} now"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "taskkill.exe"; Parameters: "/IM {#MyAppStudioExe} /F"; Flags: runhidden; RunOnceId: "StopAeroWallStudio"
Filename: "taskkill.exe"; Parameters: "/IM {#MyAppEngineExe} /F"; Flags: runhidden; RunOnceId: "StopAeroWallEngine"
