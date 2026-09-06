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
; Preserve an existing startup preference while updating the executable path.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "WinCaps"; ValueData: """{app}\wincaps.exe"""; Flags: uninsdeletevalue; Check: StartupEnabled
; Also remove startup enabled later through the tray.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "WinCaps"; Flags: dontcreatekey uninsdeletevalue
Root: HKCU; Subkey: "Software\WinCaps"; Flags: dontcreatekey uninsdeletekey

[Run]
Filename: "{app}\wincaps.exe"; Description: "Run WinCaps"; Flags: nowait postinstall skipifsilent

[Code]
function StartupEnabled: Boolean;
begin
  Result := RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'WinCaps');
end;
