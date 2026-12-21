; Inno Setup script: builds the one-file Rustym installer for Windows.
; Inputs come from environment variables set by the build:
;   RUSTYM_VERSION  app version (from Cargo.toml)
;   RUSTYM_PAYLOAD  folder with rustym.exe, libmpv-2.dll, yt-dlp.exe, deno.exe, mpv.exe, mpv.com, ffmpeg.exe
;   RUSTYM_OUTPUT   folder for the finished Setup exe

#define MyAppName "Rustym"
#define RUSTYM_VERSION GetEnv("RUSTYM_VERSION")
#define RUSTYM_PAYLOAD GetEnv("RUSTYM_PAYLOAD")
#define RUSTYM_OUTPUT GetEnv("RUSTYM_OUTPUT")

[Setup]
AppId={{B7F2C9E4-3D6A-4C1E-9A58-7E6B1D4F2A10}
AppName={#MyAppName}
AppVersion={#RUSTYM_VERSION}
AppVerName={#MyAppName} {#RUSTYM_VERSION}
AppPublisher=Jagan Srinivasan
AppPublisherURL=https://github.com/Jagan-Srinivasan/Rustym
AppSupportURL=https://github.com/Jagan-Srinivasan/Rustym/issues
AppUpdatesURL=https://github.com/Jagan-Srinivasan/Rustym/releases
DefaultDirName={localappdata}\Programs\Rustym
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
DisableWelcomePage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#RUSTYM_OUTPUT}
OutputBaseFilename=Rustym-Setup-{#RUSTYM_VERSION}
SetupIconFile=..\..\assets\icons\rustym.ico
UninstallDisplayName={#MyAppName}
UninstallDisplayIcon={app}\rustym.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
MinVersion=10.0

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"; Flags: checkedonce

[Files]
Source: "{#RUSTYM_PAYLOAD}\rustym.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RUSTYM_PAYLOAD}\libmpv-2.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RUSTYM_PAYLOAD}\yt-dlp.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RUSTYM_PAYLOAD}\deno.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RUSTYM_PAYLOAD}\mpv.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RUSTYM_PAYLOAD}\mpv.com"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RUSTYM_PAYLOAD}\ffmpeg.exe"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\..\assets\icons\rustym.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\{#MyAppName}"; Filename: "{app}\rustym.exe"; WorkingDir: "{app}"; IconFilename: "{app}\rustym.ico"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\rustym.exe"; WorkingDir: "{app}"; IconFilename: "{app}\rustym.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\rustym.exe"; Description: "Launch {#MyAppName}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: filesandordirs; Name: "{app}"
