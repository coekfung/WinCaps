; Build with Inno Setup 7 after `cargo build --release --locked`.
; ISCC.exe installer.iss
#define AppVersion ReadIni(SourcePath + "\Cargo.toml", "package", "version")

[Setup]
AppId=WinCaps
AppName=WinCaps
AppVersion={#AppVersion}
AppPublisher=Zhuofeng Wang
AppCopyright=Copyright (c) 2026 Zhuofeng Wang
VersionInfoCompany=Zhuofeng Wang
VersionInfoDescription=WinCaps Setup
VersionInfoProductName=WinCaps
VersionInfoVersion={#AppVersion}
VersionInfoProductVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\WinCaps
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0.22621
DisableProgramGroupPage=yes
DisableDirPage=no
UninstallDisplayIcon={app}\wincaps.exe
AppMutex=Local\WinCaps
CloseApplications=no
RestartApplications=no
OutputDir=target\installer
OutputBaseFilename=WinCaps-{#AppVersion}-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupIconFile=assets\tray.ico

[Files]
Source: "target\release\wincaps.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\WinCaps"; Filename: "{app}\wincaps.exe"

[Registry]
Root: HKCU; Subkey: "Software\WinCaps"; Flags: dontcreatekey uninsdeletekey

[Run]
Filename: "{app}\wincaps.exe"; Description: "Run WinCaps"; Flags: nowait postinstall skipifsilent

[Code]
procedure CurStepChanged(CurStep: TSetupStep);
var
  ResultCode: Integer;
begin
  if CurStep = ssPostInstall then
  begin
    if not Exec(ExpandConstant('{app}\wincaps.exe'), '--refresh-startup', '', SW_HIDE,
      ewWaitUntilTerminated, ResultCode) then
      MsgBox('Could not update WinCaps startup configuration.', mbError, MB_OK)
    else if ResultCode <> 0 then
      MsgBox('Could not update WinCaps startup configuration.', mbError, MB_OK);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ResultCode: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    if not Exec(ExpandConstant('{app}\wincaps.exe'), '--remove-startup', '', SW_HIDE,
      ewWaitUntilTerminated, ResultCode) then
      RaiseException('Could not remove WinCaps startup configuration.')
    else if ResultCode <> 0 then
      RaiseException('Could not remove the WinCaps startup task. Check that Task Scheduler is available and retry.');
  end;
end;
