; DocSift Windows Full Installer Script (Inno Setup 6)
; Bundles dynamic pdfium.dll (Apache-2.0) for full CJK/CID PDF text extraction & native page-1 thumbnails.

#define AppName "DocSift"
#define AppVersion "0.1.0"
#define AppPublisher "DocSift Open Source"
#define AppExeGui "docsift-gui.exe"
#define AppExeCli "docsift.exe"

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
OutputBaseFilename=DocSift-Setup-{#AppVersion}-x64-Full
SetupIconFile=..\assets\docsift.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\{#AppExeGui}
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Additional icons:"; Flags: unchecked
Name: "autostart"; Description: "Launch DocSift in system tray at Windows sign-in"; GroupDescription: "Startup:"; Flags: unchecked
Name: "contextmenu"; Description: "Add 'Search with DocSift' to Windows Explorer folder context menu"; GroupDescription: "Shell Integration:"

[Files]
Source: "..\dist\docsift.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\docsift-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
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
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "DocSift"; ValueData: """{app}\{#AppExeGui}"""; Flags: uninsdeletevalue; Tasks: autostart
Root: HKCU; Subkey: "Software\Classes\Directory\shell\DocSiftSearch"; ValueType: string; ValueData: "Search with DocSift"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\DocSiftSearch"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#AppExeGui}"",0"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\DocSiftSearch\command"; ValueType: string; ValueData: """{app}\{#AppExeGui}"" --path ""%1"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\DocSiftSearch"; ValueType: string; ValueData: "Search with DocSift"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\DocSiftSearch"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#AppExeGui}"",0"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\DocSiftSearch\command"; ValueType: string; ValueData: """{app}\{#AppExeGui}"" --path ""%V"""; Tasks: contextmenu

[UninstallRun]
Filename: "taskkill.exe"; Parameters: "/F /IM docsift-gui.exe"; Flags: runhidden; RunOnceId: "KillDocSiftGui"
Filename: "taskkill.exe"; Parameters: "/F /IM docsift.exe"; Flags: runhidden; RunOnceId: "KillDocSiftCli"

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\DocSift"
Type: filesandordirs; Name: "{app}"
