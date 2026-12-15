; Inno Setup 7 / 6 script for RustWisp (Windows 10 & Windows 11, x64)
; Produces a single rustwisp-setup.exe installer with embedded Logo 03 icon and zero WebView2/Node prerequisites.

#define MyAppName "RustWisp"
#ifndef MyAppVersion
#define MyAppVersion "1.0.3"
#endif
#ifndef AppBinary
#error Run build-windows.ps1 to select the current Cargo executable.
#endif
#if GetVersionNumbersString(AppBinary) != MyAppVersion + ".0"
#error RustWisp binary version differs from installer version.
#endif
#define MyAppExeName "rustwisp.exe"

[Setup]
AppId={{8D4F2B6A-5E91-4C3B-9F21-7C8A6D1E2F90}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
VersionInfoVersion={#MyAppVersion}.0
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
OutputDir=..\dist
OutputBaseFilename=rustwisp-setup
SetupIconFile=..\assets\rustwisp.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
Compression=lzma2/ultra64
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional icons:"; Flags: unchecked

[Files]
Source: "{#AppBinary}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; AppUserModelID: "RustWisp"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; AppUserModelID: "RustWisp"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "Launch {#MyAppName}"; Flags: nowait postinstall skipifsilent
