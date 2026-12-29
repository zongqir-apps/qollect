; Inno Setup 6 installer script for Qollect Native (GPUI)
; Compile on Windows via:
;   ISCC.exe /DMyAppVersion=<version> /DMyExePath=C:\temp\qollect-gpui-target\release\qollect-gpui.exe /DMyOutputDir=C:\temp\dist packaging\windows\qollect-gpui.iss

#ifndef MyAppVersion
  #error "MyAppVersion must be passed via /DMyAppVersion=<version> (single source: Cargo.toml)"
#endif
#ifndef MyExePath
  #define MyExePath "..\..\target\release\qollect-gpui.exe"
#endif
#ifndef MyOutputDir
  #define MyOutputDir "..\..\dist-installer"
#endif

[Setup]
AppId={{8F6E2C7B-3E6B-4C7A-9B3E-7A4D5E2F1084}
AppName=Qollect
AppVersion={#MyAppVersion}
AppVerName=Qollect {#MyAppVersion}
AppPublisher=Qollect Team
AppPublisherURL=https://qollect.zongqir.com
AppSupportURL=https://github.com/zongqir-apps/qollector/issues
AppUpdatesURL=https://github.com/zongqir-apps/qollector/releases
DefaultDirName={localappdata}\Qollect-GPUI
DefaultGroupName=Qollect
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\..\crates\qollect-gpui\assets\icon.ico
UninstallDisplayIcon={app}\qollect-gpui.exe
UninstallDisplayName=Qollect (Native GPUI)
OutputDir={#MyOutputDir}
OutputBaseFilename=Qollect-Setup-{#MyAppVersion}-x64
Compression=lzma2/ultra64
LZMAUseSeparateProcess=yes
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut (Qollect)"; GroupDescription: "Additional tasks:"
Name: "autostart"; Description: "Start Qollect minimized at Windows sign-in"; GroupDescription: "Additional tasks:"

[Files]
Source: "{#MyExePath}"; DestDir: "{app}"; DestName: "qollect-gpui.exe"; Flags: ignoreversion
Source: "..\..\crates\qollect-gpui\assets\fonts\AlibabaPuHuiTi-3-Regular.ttf"; DestDir: "{app}\fonts"; Flags: ignoreversion
Source: "..\..\crates\qollect-gpui\assets\fonts\AlibabaPuHuiTi-3-Medium.ttf"; DestDir: "{app}\fonts"; Flags: ignoreversion
Source: "..\..\crates\qollect-gpui\assets\fonts\JetBrainsMono-Regular.ttf"; DestDir: "{app}\fonts"; Flags: ignoreversion
Source: "..\..\crates\qollect-gpui\assets\fonts\JetBrainsMono-Medium.ttf"; DestDir: "{app}\fonts"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Qollect"; Filename: "{app}\qollect-gpui.exe"
Name: "{autodesktop}\Qollect"; Filename: "{app}\qollect-gpui.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Qollect"; ValueData: """{app}\qollect-gpui.exe"" --minimized"; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{app}\qollect-gpui.exe"; Description: "Launch Qollect now"; Flags: nowait postinstall skipifsilent
Filename: "{app}\qollect-gpui.exe"; Flags: nowait; Check: WizardSilent

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  // Give the running instance a moment to finish graceful shutdown and release SQLite WAL locks.
  Sleep(900);
  // Stop any lingering GPUI or legacy Qollect process WITHOUT /T so an installer spawned right before
  // parent exit can never kill itself via process-tree termination.
  Exec('taskkill.exe', '/IM qollect-gpui.exe /F', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec('taskkill.exe', '/IM qollect.exe /F', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(350);
  Result := '';
end;
