; Inno Setup: installatiewizard voor Nightgazer (de Rust-app), zonder beheerdersrechten.
;
; Bouwen (Windows, na `cargo build --release -p nachtwacht-app -p nachtwacht-cli` in rust/):
;   iscc /DAppVersion=0.13.1 packaging\nightgazer-setup.iss
; Resultaat: dist\Nightgazer-Setup-<versie>.exe
;
; Het programma heet intern nog nachtwacht.exe: de updater en de releases rekenen op die naam.
; Updates uit de app komen in %LOCALAPPDATA%\AstroAssistent\rust\versions; de geïnstalleerde
; nachtwacht.exe start daar automatisch de nieuwste goede versie. Een nieuwere installer
; overschrijft gewoon de geïnstalleerde versie.
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#define Bin "..\rust\target\release"

[Setup]
; Eigen AppId: staat los van de Python-app "Nachtwacht", die blijft gewoon geïnstalleerd.
AppId={{FBAE76EC-E57D-41FC-80F0-5821F82C9C9C}
AppName=Nightgazer
AppVersion={#AppVersion}
AppVerName=Nightgazer {#AppVersion}
AppPublisher=Nightgazer
AppPublisherURL=https://nightgazer.space
AppSupportURL=https://github.com/chrisevenhuis2000-ai/astro-assistent
AppUpdatesURL=https://github.com/chrisevenhuis2000-ai/astro-assistent/releases
AppCopyright=Nightgazer
VersionInfoVersion={#AppVersion}
VersionInfoProductVersion={#AppVersion}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoProductName=Nightgazer
VersionInfoDescription=Nightgazer installatie
DefaultDirName={localappdata}\Programs\Nightgazer
DefaultGroupName=Nightgazer
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\dist
OutputBaseFilename=Nightgazer-Setup-{#AppVersion}
SetupIconFile=nightgazer.ico
; Privacybeleid tijdens de installatie tonen (eis van SignPath Foundation)
InfoBeforeFile=..\PRIVACY.md
UninstallDisplayIcon={app}\nachtwacht.exe
UninstallDisplayName=Nightgazer
WizardStyle=modern
WizardImageFile=wizard\groot.bmp,wizard\groot-200.bmp
WizardSmallImageFile=wizard\klein.bmp,wizard\klein-200.bmp
Compression=lzma2/max
SolidCompression=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "dutch"; MessagesFile: "compiler:Languages\Dutch.isl"

[Messages]
dutch.WelcomeLabel2=Hiermee installeer je [name/ver] op deze computer.%n%nNightgazer plant je nacht, stuurt NINA aan en verwerkt je opnames. Sluit Nightgazer als het nog open staat.
dutch.FinishedLabel=Nightgazer is geïnstalleerd. Je vindt het in het Start-menu. Nieuwe versies haal je daarna binnen via Instellingen in de app.

[Tasks]
Name: "desktopicon"; Description: "Snelkoppeling op het bureaublad"; GroupDescription: "Snelkoppelingen:"

[Files]
Source: "..\PRIVACY.md"; DestDir: "{app}"; DestName: "Privacybeleid.txt"; Flags: ignoreversion
Source: "{#Bin}\nachtwacht.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Bin}\nachtwacht-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\rust\crates\nachtwacht-app\assets\fonts\Inter-OFL.txt"; DestDir: "{app}\licenties"; Flags: ignoreversion
Source: "..\rust\crates\nachtwacht-app\assets\fonts\JetBrainsMono-OFL.txt"; DestDir: "{app}\licenties"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Nightgazer"; Filename: "{app}\nachtwacht.exe"; Comment: "Plan je nacht, bestuur NINA en verwerk je opnames"
Name: "{autodesktop}\Nightgazer"; Filename: "{app}\nachtwacht.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\nachtwacht.exe"; Description: "Nightgazer nu starten"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Alleen de via de app gedownloade updates van deze Rust-app. Instellingen, cache en de
; Python-app (zelfde datamap) blijven staan.
Type: filesandordirs; Name: "{localappdata}\AstroAssistent\rust\versions"
Type: files; Name: "{localappdata}\AstroAssistent\rust\state.json"
