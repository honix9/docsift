; WispSeek Windows Full Installer Script (Inno Setup 6)
; Bundles dynamic pdfium.dll (Apache-2.0) for full CJK/CID PDF text extraction & native page-1 thumbnails.

#define AppName "WispSeek"
#define AppVersion "0.3.6"
#define AppPublisher "WispSeek Open Source"
#define AppExeGui "wispseek-gui.exe"
#define AppExeCli "wispseek.exe"

[Setup]
AppId={{B7F4D8C1-92A4-4E6B-8D1E-5A9F2C4E1088}
AppName={#AppName} (Full PDFium Edition)
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=WispSeek-Setup-{#AppVersion}-x64-Full
SetupIconFile=..\assets\wispseek.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\{#AppExeGui}
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Additional icons:"; Flags: unchecked
Name: "autostart"; Description: "Launch WispSeek in system tray at Windows sign-in"; GroupDescription: "Startup:"; Flags: unchecked
Name: "contextmenu"; Description: "Add 'Search with WispSeek' to Windows Explorer folder context menu"; GroupDescription: "Shell Integration:"

[Files]
Source: "..\dist\wispseek.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\wispseek-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\pdfium.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\PDFIUM-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README_ZH.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\FAQ.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeGui}"
Name: "{group}\Uninstall {#AppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeGui}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "WispSeek"; ValueData: """{app}\{#AppExeGui}"""; Flags: uninsdeletevalue; Tasks: autostart
Root: HKCU; Subkey: "Software\Classes\Directory\shell\WispSeekSearch"; ValueType: string; ValueData: "Search with WispSeek"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\WispSeekSearch"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#AppExeGui}"",0"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\WispSeekSearch\command"; ValueType: string; ValueData: """{app}\{#AppExeGui}"" --path ""%1"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\WispSeekSearch"; ValueType: string; ValueData: "Search with WispSeek"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\WispSeekSearch"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#AppExeGui}"",0"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\WispSeekSearch\command"; ValueType: string; ValueData: """{app}\{#AppExeGui}"" --path ""%V"""; Tasks: contextmenu

[UninstallRun]
Filename: "taskkill.exe"; Parameters: "/F /IM wispseek-gui.exe"; Flags: runhidden; RunOnceId: "KillWispSeekGui"
Filename: "taskkill.exe"; Parameters: "/F /IM wispseek.exe"; Flags: runhidden; RunOnceId: "KillWispSeekCli"

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\WispSeek"
Type: filesandordirs; Name: "{app}"

[Run]
Filename: "{app}\{#AppExeGui}"; Description: "Launch {#AppName}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\{#AppExeGui}"; Parameters: "--cleanup-old"; Flags: nowait runasoriginaluser; Check: IsAutoUpdateMode

[Code]
function IsAutoUpdateMode: Boolean;
begin
  Result := ExpandConstant('{param:WISPSEEK_AUTOUPDATE|0}') = '1';
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  Exec('taskkill.exe', '/F /IM wispseek-gui.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec('taskkill.exe', '/F /IM wispseek.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(250);
  Result := '';
end;
