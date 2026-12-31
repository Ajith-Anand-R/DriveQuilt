; Inno Setup 6 Installer Script for DriveQuilt (Windows x64)
; Build with: iscc packaging\windows\DriveQuilt.iss
; NOTE: Unsigned release candidate unless SignTool is explicitly configured.

#define AppName "DriveQuilt"
#define AppVersion "0.1.0-alpha.5"
#define AppPublisher "Alpha Innovations"
#define AppExeName "drivequilt-desktop.exe"
#define CliExeName "drivequilt.exe"

[Setup]
AppId={{8D6B5E3F-6C12-4F8B-A1D2-5B8E9C4F7A11}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL=https://github.com/Ajith-Anand-R/DriveQuilt
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
AllowNoIcons=yes
PrivilegesRequired=lowest
LicenseFile=..\..\LICENSE-MIT
OutputDir=..\..\dist
OutputBaseFilename=DriveQuilt-{#AppVersion}-x64-Setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\{#AppExeName}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\..\target\release\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\target\release\{#CliExeName}"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "INSTALL.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\vendor\glint-index\LICENSE"; DestDir: "{app}\vendor-licenses"; DestName: "glint-index-LICENSE"; Flags: ignoreversion
Source: "..\..\vendor\glint-num\LICENSE"; DestDir: "{app}\vendor-licenses"; DestName: "glint-num-LICENSE"; Flags: ignoreversion
Source: "..\..\vendor\glint-query\LICENSE"; DestDir: "{app}\vendor-licenses"; DestName: "glint-query-LICENSE"; Flags: ignoreversion
Source: "..\..\vendor\rf-archive\LICENSE"; DestDir: "{app}\vendor-licenses"; DestName: "rf-archive-LICENSE"; Flags: ignoreversion
Source: "..\..\vendor\rf-core-lite\LICENSE"; DestDir: "{app}\vendor-licenses"; DestName: "rf-core-lite-LICENSE"; Flags: ignoreversion
Source: "..\..\vendor\rf-win-ops\LICENSE"; DestDir: "{app}\vendor-licenses"; DestName: "rf-win-ops-LICENSE"; Flags: ignoreversion
Source: "..\..\vendor\sd-fs-watcher\LICENSE"; DestDir: "{app}\vendor-licenses"; DestName: "sd-fs-watcher-LICENSE"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{group}\Uninstall {#AppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
