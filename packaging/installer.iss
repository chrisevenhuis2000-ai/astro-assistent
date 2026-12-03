; Inno Setup: Windows-installer zonder beheerdersrechten.
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{6C1E4A8B-3F0D-4D0B-9E44-AA5C7A3E2B10}
AppName=Astro-assistent
AppVersion={#AppVersion}
AppPublisher=Crixium
DefaultDirName={localappdata}\Programs\AstroAssistent
DefaultGroupName=Astro-assistent
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=AstroAssistent-Setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "dutch"; MessagesFile: "compiler:Languages\Dutch.isl"

[Tasks]
Name: "desktopicon"; Description: "Snelkoppeling op het bureaublad"; Flags: unchecked

[Files]
Source: "..\dist\AstroAssistent\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{group}\Astro-assistent"; Filename: "{app}\AstroAssistent.exe"
Name: "{userdesktop}\Astro-assistent"; Filename: "{app}\AstroAssistent.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\AstroAssistent.exe"; Description: "Astro-assistent starten"; Flags: nowait postinstall skipifsilent
