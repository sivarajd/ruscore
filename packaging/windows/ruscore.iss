; Windows installer, made by package.ps1 with Inno Setup 6.3 or newer.
; It installs for one person, so Windows asks for no administrator password.
#ifndef Version
  #error Run packaging\windows\package.ps1
#endif

[Setup]
AppId={{6B0E7C1B-5D0B-4C39-9C5E-0D3C8E1F7A52}
AppName=RuScore
AppVersion={#Version}
AppVerName=RuScore {#Version}
AppPublisher=Sivaraj D
AppPublisherURL=https://github.com/sivarajd/ruscore
AppSupportURL=https://github.com/sivarajd/ruscore/issues
VersionInfoVersion={#Version}
DefaultDirName={autopf}\RuScore
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
MinVersion=10.0
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
SetupIconFile=..\..\crates\ruscore\assets\icon.ico
UninstallDisplayIcon={app}\ruscore.exe
WizardStyle=modern
ChangesAssociations=yes
Compression=lzma2
SolidCompression=yes
OutputDir={#Out}
OutputBaseFilename=RuScore-{#Version}-windows-{#Arch}-setup

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Program}"; DestDir: "{app}"; DestName: "ruscore.exe"; Flags: ignoreversion
Source: "..\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Notices}"; DestDir: "{app}"; DestName: "THIRD-PARTY-LICENSES.html"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\RuScore"; Filename: "{app}\ruscore.exe"
Name: "{autodesktop}\RuScore"; Filename: "{app}\ruscore.exe"; Tasks: desktopicon

; Adds RuScore to "Open with". MuseScore stays the program a double click opens.
[Registry]
Root: HKA; Subkey: "Software\Classes\RuScore.Score"; ValueType: string; ValueData: "Score"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\RuScore.Score\DefaultIcon"; ValueType: string; ValueData: "{app}\ruscore.exe,0"
Root: HKA; Subkey: "Software\Classes\RuScore.Score\shell\open\command"; ValueType: string; ValueData: """{app}\ruscore.exe"" ""%1"""
#define OpenWith(Ext) 'Root: HKA; Subkey: "Software\Classes\' + Ext + '\OpenWithProgids"; ValueType: string; ValueName: "RuScore.Score"; ValueData: ""; Flags: uninsdeletevalue'
#emit OpenWith(".mscz")
#emit OpenWith(".mscx")
#emit OpenWith(".musicxml")
#emit OpenWith(".mxl")

[Run]
Filename: "{app}\ruscore.exe"; Description: "{cm:LaunchProgram,RuScore}"; Flags: nowait postinstall skipifsilent
