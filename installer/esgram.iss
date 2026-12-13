; Instalador de ESGRAM (Inno Setup 6). Se compila con scripts\release.ps1 o a mano:
;   ISCC.exe /DAppVersion=1.1.0 installer\esgram.iss
; Instala por usuario, sin permisos de administrador. No toca %APPDATA%\esgram (config y
; lo aprendido se conservan al actualizar y al desinstalar).

#ifndef AppVersion
  #define AppVersion "1.1.0"
#endif
#define AppName "ESGRAM"
#define Root ".."

[Setup]
AppId={{5184F17D-EBFC-4627-A95B-D1E37DC546C2}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Deury Ferreira
AppCopyright=© Deury Ferreira
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir={#Root}\dist
OutputBaseFilename=ESGRAM-{#AppVersion}-setup
SetupIconFile={#Root}\brand\icons\icon.ico
UninstallDisplayIcon={app}\esgram.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Cierra también la ventana de configuración (bloquea esgram-settings.exe) y no relanza nada
; por su cuenta: ESGRAM se vuelve a abrir en [Run] solo si estaba abierto.
CloseApplications=yes
RestartApplications=no
UsePreviousAppDir=yes
VersionInfoVersion={#AppVersion}

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Components]
Name: "main"; Description: "ESGRAM"; Types: full compact custom; Flags: fixed
Name: "english"; Description: "Diccionario de inglés (en-US)"; Types: full
Name: "cli"; Description: "Herramienta de línea de comandos (esgram-cli)"; Types: full

[Files]
Source: "{#Root}\target\release\esgram.exe"; DestDir: "{app}"; Components: main; Flags: ignoreversion
Source: "{#Root}\target\release\esgram-settings.exe"; DestDir: "{app}"; Components: main; Flags: ignoreversion
Source: "{#Root}\data\build\es-419.esgdict"; DestDir: "{app}"; Components: main; Flags: ignoreversion
Source: "{#Root}\LICENSE"; DestDir: "{app}"; Components: main; Flags: ignoreversion
Source: "{#Root}\data\es-419\LICENSES.md"; DestDir: "{app}"; Components: main; Flags: ignoreversion
Source: "{#Root}\data\build\en-US.esgdict"; DestDir: "{app}"; Components: english; Flags: ignoreversion
Source: "{#Root}\data\en-US\LICENSES.md"; DestDir: "{app}"; DestName: "LICENSES-en-US.md"; Components: english; Flags: ignoreversion
Source: "{#Root}\data\build\en-US\LICENSE-scowl.txt"; DestDir: "{app}"; Components: english; Flags: ignoreversion
Source: "{#Root}\target\release\esgram-cli.exe"; DestDir: "{app}"; Components: cli; Flags: ignoreversion

[Tasks]
Name: "autostart"; Description: "Iniciar ESGRAM con Windows"; Flags: unchecked

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\esgram.exe"
Name: "{autoprograms}\Configuración de {#AppName}"; Filename: "{app}\esgram-settings.exe"

[Run]
; Solo deja «iniciar con Windows» en la configuración; la clave Run la escribe ESGRAM al arrancar.
Filename: "{app}\esgram.exe"; Parameters: "--autostart-on"; Tasks: autostart; Flags: runhidden
; Actualización: si ESGRAM estaba abierto, se vuelve a abrir solo (también en modo silencioso).
Filename: "{app}\esgram.exe"; Flags: nowait; Check: WasRunning
Filename: "{app}\esgram.exe"; Description: "Iniciar ESGRAM ahora"; Flags: nowait postinstall skipifsilent; Check: not WasRunning

[Code]
var
  RanBefore: Boolean;

function WasRunning: Boolean;
begin
  Result := RanBefore;
end;

// Pide al corrector en ejecución que termine (libera los archivos y la clave de instancia).
procedure QuitRunning;
var
  Code: Integer;
  Exe: String;
begin
  Exe := ExpandConstant('{app}\esgram.exe');
  if FileExists(Exe) then
    Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  // La instancia única de ESGRAM es este mutex: si existe, el corrector está abierto.
  RanBefore := CheckForMutexes('Local\ESGRAM-instancia');
  QuitRunning;
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  QuitRunning;
  Result := True;
end;
