; RAMP — Rust Audiophile Music Player (Inno Setup 6 Installer Script)
; Build dengan: ISCC.exe installer\RAMP.iss

#define MyAppName "RAMP"
#define MyAppFullName "RAMP - Rust Audiophile Music Player"
#define MyAppVersion "0.1.0"
#define MyAppPublisher "ElCarr16"
#define MyAppURL "https://github.com/ElCarr16/RAMP"
#define MyAppExeName "ramp.exe"

[Setup]
AppId={{8D6B4F2A-7E31-4C9B-9A41-2F7D8E5C1B90}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
AllowNoIcons=yes
; Mendukung instalasi per-user (tanpa UAC) atau seluruh pengguna (Program Files)
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=output
OutputBaseFilename=RAMP-Setup-{#MyAppVersion}
SetupIconFile=..\assets\ramp.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppFullName}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: checkedonce

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Comment: "{#MyAppFullName}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon; Comment: "{#MyAppFullName}"

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Bersihkan cache/konfigurasi jika folder kosong
Type: dirifempty; Name: "{userappdata}\RAMP"
