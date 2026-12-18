; Windows installer. Build with: iscc /DVersion=0.1.1 build-aux\vocalis.iss
[Setup]
AppId=co.dumitres.Vocalis
AppName=Vocalis
AppVersion={#Version}
AppPublisher=George Dumitrescu
AppPublisherURL=https://github.com/geodro/vocalis
; Per user, so installing needs no administrator.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Vocalis
DisableProgramGroupPage=yes
DisableDirPage=yes
LicenseFile=..\LICENSE
SetupIconFile=..\data\icons\vocalis.ico
UninstallDisplayIcon={app}\vocalis.exe
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=force
OutputDir=..
OutputBaseFilename=vocalis-setup
WizardStyle=modern

[Files]
Source: "..\target\release\vocalis.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Vocalis"; Filename: "{app}\vocalis.exe"

[Registry]
; Written by the app's own "Start with the system" switch.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "Vocalis"; ValueType: none; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\vocalis.exe"; Description: "Start Vocalis"; Flags: nowait postinstall skipifsilent
; Vocalis updates itself by running this silently after quitting, so it is
; started again from here.
Filename: "{app}\vocalis.exe"; Flags: nowait; Check: WizardSilent
