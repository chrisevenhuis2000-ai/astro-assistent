; Inno Setup: Windows-installer voor Nachtwacht, zonder beheerdersrechten.
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
; Zelfde AppId als de eerdere "Astro-assistent": installeert eroverheen.
AppId={{6C1E4A8B-3F0D-4D0B-9E44-AA5C7A3E2B10}
AppName=Nachtwacht
AppVersion={#AppVersion}
AppPublisher=Crixium
DefaultDirName={localappdata}\Programs\Nachtwacht
DefaultGroupName=Nachtwacht
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=Nachtwacht-Setup-{#AppVersion}
SetupIconFile=nachtwacht.ico
UninstallDisplayIcon={app}\Nachtwacht.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "dutch"; MessagesFile: "compiler:Languages\Dutch.isl"

[Tasks]
Name: "desktopicon"; Description: "Snelkoppeling op het bureaublad"; Flags: unchecked

[InstallDelete]
; opruimen van de oude naam
Type: files; Name: "{app}\AstroAssistent.exe"
Type: files; Name: "{userdesktop}\Astro-assistent.lnk"
Type: filesandordirs; Name: "{userprograms}\Astro-assistent"

[Files]
Source: "..\dist\Nachtwacht\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{group}\Nachtwacht"; Filename: "{app}\Nachtwacht.exe"
Name: "{userdesktop}\Nachtwacht"; Filename: "{app}\Nachtwacht.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Nachtwacht.exe"; Description: "Nachtwacht starten"; Flags: nowait postinstall skipifsilent
