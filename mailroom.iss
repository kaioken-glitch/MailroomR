; Build first: cargo build --release
[Setup]
AppId={{8E2B6C1A-5F0D-4C7B-9A43-2D61F0B7E915}
AppName=Mailroom
AppVersion=0.1.0
AppPublisher=Mailroom
; Installs for the current user, so testers don't need admin rights.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Mailroom
DisableProgramGroupPage=yes
OutputDir=dist
OutputBaseFilename=Mailroom-Setup-0.1.0
UninstallDisplayIcon={app}\mailroom.exe
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "target\release\mailroom.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Mailroom"; Filename: "{app}\mailroom.exe"
Name: "{autodesktop}\Mailroom"; Filename: "{app}\mailroom.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\mailroom.exe"; Description: "Open Mailroom"; Flags: nowait postinstall skipifsilent
