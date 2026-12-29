; RAMP — Rust Audiophile Music Player (Inno Setup 6 Installer Script)
; Build dengan: ISCC.exe installer\RAMP.iss

#define MyAppName "RAMP"
#define MyAppFullName "RAMP - Rust Audiophile Music Player"
#define MyAppVersion "0.1.3"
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
CloseApplications=yes
RestartApplications=yes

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

[Code]
var
  ExistingInstallPage: TWizardPage;
  RadioUpdate: TNewRadioButton;
  RadioReinstall: TNewRadioButton;
  RadioUninstall: TNewRadioButton;
  IsAlreadyInstalled: Boolean;
  DetectedVersion: String;
  DetectedInstallDir: String;
  DetectedUninstallString: String;
  SkipExitPrompt: Boolean;

function DetectExistingInstallation(): Boolean;
var
  SubKey: String;
  Found: Boolean;
begin
  SubKey := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{8D6B4F2A-7E31-4C9B-9A41-2F7D8E5C1B90}_is1';
  Found := False;
  DetectedVersion := '';
  DetectedInstallDir := '';
  DetectedUninstallString := '';

  if RegQueryStringValue(HKEY_CURRENT_USER, SubKey, 'UninstallString', DetectedUninstallString) then
  begin
    Found := True;
    RegQueryStringValue(HKEY_CURRENT_USER, SubKey, 'DisplayVersion', DetectedVersion);
    if not RegQueryStringValue(HKEY_CURRENT_USER, SubKey, 'InstallLocation', DetectedInstallDir) then
      RegQueryStringValue(HKEY_CURRENT_USER, SubKey, 'Inno Setup: App Path', DetectedInstallDir);
  end
  else if RegQueryStringValue(HKEY_LOCAL_MACHINE, SubKey, 'UninstallString', DetectedUninstallString) then
  begin
    Found := True;
    RegQueryStringValue(HKEY_LOCAL_MACHINE, SubKey, 'DisplayVersion', DetectedVersion);
    if not RegQueryStringValue(HKEY_LOCAL_MACHINE, SubKey, 'InstallLocation', DetectedInstallDir) then
      RegQueryStringValue(HKEY_LOCAL_MACHINE, SubKey, 'Inno Setup: App Path', DetectedInstallDir);
  end;

  if Found and (DetectedVersion = '') then
    DetectedVersion := 'Unknown';

  Result := Found and (DetectedUninstallString <> '');
end;

procedure InitializeWizard();
var
  InfoLabel: TNewStaticText;
  DescUpdate, DescReinstall, DescUninstall: TNewStaticText;
  TopPos: Integer;
begin
  SkipExitPrompt := False;
  IsAlreadyInstalled := DetectExistingInstallation();

  ExistingInstallPage := CreateCustomPage(
    wpWelcome,
    'RAMP Already Installed',
    'An existing installation of RAMP was detected on this computer.'
  );

  InfoLabel := TNewStaticText.Create(WizardForm);
  InfoLabel.Parent := ExistingInstallPage.Surface;
  InfoLabel.Left := 0;
  InfoLabel.Top := 0;
  InfoLabel.Width := ExistingInstallPage.SurfaceWidth;
  InfoLabel.WordWrap := True;
  if DetectedInstallDir <> '' then
    InfoLabel.Caption := 'Detected Version: v' + DetectedVersion + #13#10 + 'Location: ' + DetectedInstallDir + #13#10#13#10 + 'Please choose how you want to proceed:'
  else
    InfoLabel.Caption := 'Detected Version: v' + DetectedVersion + #13#10#13#10 + 'Please choose how you want to proceed:';
  InfoLabel.AutoSize := True;

  TopPos := InfoLabel.Top + InfoLabel.Height + ScaleY(14);

  { Option 1: Update }
  RadioUpdate := TNewRadioButton.Create(WizardForm);
  RadioUpdate.Parent := ExistingInstallPage.Surface;
  RadioUpdate.Left := 0;
  RadioUpdate.Top := TopPos;
  RadioUpdate.Width := ExistingInstallPage.SurfaceWidth;
  RadioUpdate.Caption := 'Update RAMP to v{#MyAppVersion} (Recommended)';
  RadioUpdate.Font.Style := [fsBold];
  RadioUpdate.Checked := True;

  DescUpdate := TNewStaticText.Create(WizardForm);
  DescUpdate.Parent := ExistingInstallPage.Surface;
  DescUpdate.Left := ScaleX(20);
  DescUpdate.Top := RadioUpdate.Top + RadioUpdate.Height + ScaleY(2);
  DescUpdate.Width := ExistingInstallPage.SurfaceWidth - ScaleX(20);
  DescUpdate.WordWrap := True;
  DescUpdate.Caption := 'Updates the application files while preserving your library, playlists, EQ profiles, and settings.';
  DescUpdate.AutoSize := True;

  TopPos := DescUpdate.Top + DescUpdate.Height + ScaleY(12);

  { Option 2: Reinstall }
  RadioReinstall := TNewRadioButton.Create(WizardForm);
  RadioReinstall.Parent := ExistingInstallPage.Surface;
  RadioReinstall.Left := 0;
  RadioReinstall.Top := TopPos;
  RadioReinstall.Width := ExistingInstallPage.SurfaceWidth;
  RadioReinstall.Caption := 'Reinstall RAMP (Install Ulang)';
  RadioReinstall.Font.Style := [fsBold];

  DescReinstall := TNewStaticText.Create(WizardForm);
  DescReinstall.Parent := ExistingInstallPage.Surface;
  DescReinstall.Left := ScaleX(20);
  DescReinstall.Top := RadioReinstall.Top + RadioReinstall.Height + ScaleY(2);
  DescReinstall.Width := ExistingInstallPage.SurfaceWidth - ScaleX(20);
  DescReinstall.WordWrap := True;
  DescReinstall.Caption := 'Removes the previous installation first, then runs a fresh installation of RAMP v{#MyAppVersion}.';
  DescReinstall.AutoSize := True;

  TopPos := DescReinstall.Top + DescReinstall.Height + ScaleY(12);

  { Option 3: Uninstall }
  RadioUninstall := TNewRadioButton.Create(WizardForm);
  RadioUninstall.Parent := ExistingInstallPage.Surface;
  RadioUninstall.Left := 0;
  RadioUninstall.Top := TopPos;
  RadioUninstall.Width := ExistingInstallPage.SurfaceWidth;
  RadioUninstall.Caption := 'Uninstall RAMP';
  RadioUninstall.Font.Style := [fsBold];

  DescUninstall := TNewStaticText.Create(WizardForm);
  DescUninstall.Parent := ExistingInstallPage.Surface;
  DescUninstall.Left := ScaleX(20);
  DescUninstall.Top := RadioUninstall.Top + RadioUninstall.Height + ScaleY(2);
  DescUninstall.Width := ExistingInstallPage.SurfaceWidth - ScaleX(20);
  DescUninstall.WordWrap := True;
  DescUninstall.Caption := 'Completely removes the installed RAMP application from your computer and exits Setup.';
  DescUninstall.AutoSize := True;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := False;
  if PageID = ExistingInstallPage.ID then
  begin
    Result := not IsAlreadyInstalled;
  end
  else if IsAlreadyInstalled and RadioUpdate.Checked then
  begin
    if (PageID = wpSelectDir) or (PageID = wpSelectProgramGroup) then
      Result := True;
  end;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  UninstExe: String;
  ResultCode: Integer;
begin
  Result := True;

  if (CurPageID = ExistingInstallPage.ID) and IsAlreadyInstalled then
  begin
    UninstExe := RemoveQuotes(DetectedUninstallString);

    if RadioUpdate.Checked then
    begin
      if DetectedInstallDir <> '' then
        WizardForm.DirEdit.Text := RemoveBackslashUnlessRoot(DetectedInstallDir);
    end
    else if RadioReinstall.Checked then
    begin
      if FileExists(UninstExe) then
      begin
        if not Exec(UninstExe, '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_SHOW, ewWaitUntilTerminated, ResultCode) then
        begin
          MsgBox('Failed to uninstall the previous version (Error ' + IntToStr(ResultCode) + '). Setup will overwrite the installation.', mbInformation, MB_OK);
        end;
      end;
    end
    else if RadioUninstall.Checked then
    begin
      if FileExists(UninstExe) then
      begin
        if Exec(UninstExe, '', '', SW_SHOWNORMAL, ewWaitUntilTerminated, ResultCode) then
        begin
          if ResultCode = 0 then
          begin
            SkipExitPrompt := True;
            WizardForm.Close;
          end;
          Result := False;
        end
        else
        begin
          MsgBox('Failed to launch the uninstaller (Error ' + IntToStr(ResultCode) + ').', mbError, MB_OK);
          Result := False;
        end;
      end
      else
      begin
        MsgBox('Uninstaller executable not found:' + #13#10 + UninstExe, mbError, MB_OK);
        Result := False;
      end;
    end;
  end;
end;

procedure CancelButtonClick(CurPageID: Integer; var Cancel, Confirm: Boolean);
begin
  if SkipExitPrompt then
    Confirm := False;
end;
