#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif

#ifndef BinaryPath
  #define BinaryPath "..\..\target\release\rust-dbeaver.exe"
#endif

#ifndef IconPath
  #define IconPath "koro.ico"
#endif

#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif

[Setup]
AppId={{7C5B2F10-4B8E-4D19-9A3E-8F2C1A6D5E01}
AppName=KORO - Database Studio
AppVersion={#MyAppVersion}
AppPublisher=KORO
DefaultDirName={autopf}\KORO Database Studio
DefaultGroupName=KORO - Database Studio
DisableProgramGroupPage=yes
OutputDir={#OutputDir}
OutputBaseFilename=koro-database-studio-{#MyAppVersion}-x86_64-setup
SetupIconFile={#IconPath}
UninstallDisplayIcon={app}\koro-database-studio.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequiredOverridesAllowed=dialog

[Languages]
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#BinaryPath}"; DestDir: "{app}"; DestName: "koro-database-studio.exe"; Flags: ignoreversion

[Icons]
Name: "{group}\KORO - Database Studio"; Filename: "{app}\koro-database-studio.exe"
Name: "{autodesktop}\KORO - Database Studio"; Filename: "{app}\koro-database-studio.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\koro-database-studio.exe"; Description: "{cm:LaunchProgram,KORO - Database Studio}"; Flags: nowait postinstall skipifsilent
