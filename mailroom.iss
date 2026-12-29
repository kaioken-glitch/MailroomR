; Build the app first: cargo build --release
#define Version "0.7.1"
#define AppName "Mailroom"
#define Repo "https://github.com/kaioken-glitch/MailroomR"

[Setup]
; Never change AppId: it is how upgrades find the earlier install.
AppId={{8E2B6C1A-5F0D-4C7B-9A43-2D61F0B7E915}
AppName={#AppName}
AppVersion={#Version}
AppVerName={#AppName} {#Version}
AppPublisher={#AppName}
AppPublisherURL={#Repo}
AppSupportURL={#Repo}/issues
AppUpdatesURL={#Repo}/releases
VersionInfoVersion={#Version}
; Installs for the current user, so no admin rights are needed.
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#AppName}
DisableProgramGroupPage=yes
DisableWelcomePage=no
DisableDirPage=no
LicenseFile=installer\terms.txt
SetupIconFile=assets\icon.ico
WizardStyle=modern
WizardImageFile=installer\wizard-164.bmp,installer\wizard-328.bmp
WizardSmallImageFile=installer\small-55.bmp,installer\small-110.bmp
UninstallDisplayIcon={app}\mailroom.exe
UninstallDisplayName={#AppName}
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
; Don't carry over an earlier install's choice to skip the desktop shortcut.
UsePreviousTasks=no
OutputDir=dist
OutputBaseFilename=Mailroom-Setup-{#Version}

[Messages]
WelcomeLabel1=Welcome to Mailroom
WelcomeLabel2=This will install Mailroom {#Version} on your computer.%n%nSetup takes less than a minute. Close Mailroom before you continue.
FinishedHeadingLabel=Mailroom is ready

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"
Name: "startup"; Description: "Start Mailroom when I sign in to Windows"; GroupDescription: "Startup:"; Flags: unchecked

[Files]
Source: "target\release\mailroom.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\mailroom.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\mailroom.exe"; Tasks: desktopicon
Name: "{userstartup}\{#AppName}"; Filename: "{app}\mailroom.exe"; Tasks: startup

[Run]
Filename: "{app}\mailroom.exe"; Description: "Open Mailroom"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; The saved server address.
Type: filesandordirs; Name: "{userappdata}\Mailroom"
