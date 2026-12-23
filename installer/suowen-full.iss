; SuoWen Windows Full Installer Script (Inno Setup 6)
; Bundles dynamic pdfium.dll (Apache-2.0) for full CJK/CID PDF text extraction & native page-1 thumbnails.

#define AppName "SuoWen"
#define AppVersion "0.2.0"
#define AppPublisher "SuoWen Open Source"
#define AppExeGui "suowen-gui.exe"
#define AppExeCli "suowen.exe"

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
OutputBaseFilename=SuoWen-Setup-{#AppVersion}-x64-Full
SetupIconFile=..\assets\suowen.ico
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\{#AppExeGui}
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Additional icons:"; Flags: unchecked
Name: "autostart"; Description: "Launch SuoWen in system tray at Windows sign-in"; GroupDescription: "Startup:"; Flags: unchecked
Name: "contextmenu"; Description: "Add 'Search with SuoWen' to Windows Explorer folder context menu"; GroupDescription: "Shell Integration:"

[Files]
Source: "..\dist\suowen.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\suowen-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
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
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "SuoWen"; ValueData: """{app}\{#AppExeGui}"""; Flags: uninsdeletevalue; Tasks: autostart
Root: HKCU; Subkey: "Software\Classes\Directory\shell\SuoWenSearch"; ValueType: string; ValueData: "Search with SuoWen"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\SuoWenSearch"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#AppExeGui}"",0"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\SuoWenSearch\command"; ValueType: string; ValueData: """{app}\{#AppExeGui}"" --path ""%1"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\SuoWenSearch"; ValueType: string; ValueData: "Search with SuoWen"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\SuoWenSearch"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\{#AppExeGui}"",0"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\Background\shell\SuoWenSearch\command"; ValueType: string; ValueData: """{app}\{#AppExeGui}"" --path ""%V"""; Tasks: contextmenu

[UninstallRun]
Filename: "taskkill.exe"; Parameters: "/F /IM suowen-gui.exe"; Flags: runhidden; RunOnceId: "KillSuoWenGui"
Filename: "taskkill.exe"; Parameters: "/F /IM suowen.exe"; Flags: runhidden; RunOnceId: "KillSuoWenCli"

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\SuoWen"
Type: filesandordirs; Name: "{app}"
