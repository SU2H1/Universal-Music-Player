; The Windows installer of Universal Music Player (2.37.0), built with Inno Setup 6 by
; packaging/build.sh on Windows:
;
;   ISCC.exe /DAppVersion=2.37.0 /DSourceDir=pkg\UniversalMusicPlayer /DOutputDir=out
;            /DOutputName=UniversalMusicPlayer-2.37.0-windows-x64-setup /DIconFile=...\realhires.ico
;            packaging\windows\installer.iss
;
; It installs the same files as the portable zip into Program Files, adds a Start menu entry,
; optionally a desktop shortcut, and an uninstaller (Settings -> Apps).  The user's library,
; settings, likes, playlists, saved results and add-ons live in the data folder
; (%LOCALAPPDATA%\RealHiRes and %APPDATA%\RealHiRes), which neither the installer nor the
; uninstaller touches, so uninstalling, reinstalling and upgrading keep them.  The AppId must
; never change: it is how a newer installer finds and upgrades the installed copy.  The app's
; in-app update recognises an installed copy by unins000.exe next to it and runs the newer
; installer silently instead of replacing files in Program Files (realhires::update).

#ifndef AppVersion
  #error AppVersion is not defined (pass /DAppVersion=X.Y.Z)
#endif
#ifndef SourceDir
  #define SourceDir "..\..\pkg\UniversalMusicPlayer"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\out"
#endif
#ifndef OutputName
  #define OutputName "UniversalMusicPlayer-" + AppVersion + "-windows-x64-setup"
#endif

#define AppName "Universal Music Player"
#define AppExe "universal-music-player.exe"

[Setup]
AppId={{1CF7AF38-B406-4AAC-BF43-2CC52D6F9821}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=SU2H1
AppPublisherURL=https://github.com/SU2H1/Universal-Music-Player
AppSupportURL=https://github.com/SU2H1/Universal-Music-Player/issues
AppUpdatesURL=https://github.com/SU2H1/Universal-Music-Player/releases
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppName}
VersionInfoCompany=SU2H1
VersionInfoDescription={#AppName} Setup
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
WizardStyle=modern
; the language of Windows, asking only when it is neither English nor Japanese
ShowLanguageDialog=auto
Compression=lzma2/max
SolidCompression=yes
OutputDir={#OutputDir}
OutputBaseFilename={#OutputName}
#ifdef IconFile
SetupIconFile={#IconFile}
#endif
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
; the app (or its FFmpeg) may be running during an upgrade: close it first
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
; with the user's own logo when these shortcuts had it (2.41: the app keeps its .ico in {app})
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; IconFilename: "{code:ShortcutIcon}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; IconFilename: "{code:ShortcutIcon}"; Tasks: desktopicon

[InstallDelete]
; what a portable copy's in-app update leaves inside its folder (never made in Program Files)
Type: filesandordirs; Name: "{app}\.update-new"
Type: filesandordirs; Name: "{app}\.update-old"

[UninstallDelete]
Type: files; Name: "{app}\app-logo-*.ico"
Type: filesandordirs; Name: "{app}\.update-new"
Type: filesandordirs; Name: "{app}\.update-old"

[UninstallRun]
; 2.55: the firewall's rule for paired devices (firewall_win.rs writes it when the user allows it)
Filename: "{sys}\netsh.exe"; Parameters: "advfirewall firewall delete rule name=""Universal Music Player (paired devices)"" program=""{app}\{#AppExe}"""; Flags: runhidden; RunOnceId: "PairedDevicesRule"

[Run]
; also when run silently by the app's own update: the new version starts again afterwards
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall

[Code]
function ShortcutIcon(Param: String): String;
var
  Found: TFindRec;
begin
  Result := ExpandConstant('{app}\{#AppExe}');
  if FindFirst(ExpandConstant('{app}\app-logo-*.ico'), Found) then
  begin
    Result := ExpandConstant('{app}\') + Found.Name;
    FindClose(Found);
  end;
end;
