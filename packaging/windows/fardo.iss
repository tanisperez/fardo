; Inno Setup 6 script for Fardo. Compile with ISCC, defines on the command line:
;   ISCC.exe /DAppVersion=0.1.0-rc.1 /DSourceExe=C:\path\fardo.exe /DOutputDir=C:\out fardo.iss
;   AppVersion  full version, may carry a pre-release suffix (X.Y.Z or X.Y.Z-rc.1)
;   SourceExe   path to the release fardo.exe
;   OutputDir   folder for fardo-<version>-windows-x86_64-setup.exe (default: .\Output)
; The LICENSE and the icon are found relative to this file (repo root and crates/fardo-app).

#ifndef AppVersion
  #error Pass /DAppVersion=<version>
#endif
#ifndef SourceExe
  #error Pass /DSourceExe=<path to fardo.exe>
#endif
#ifndef OutputDir
  #define OutputDir "Output"
#endif

; VersionInfoVersion must be numeric: keep X.Y.Z, drop any "-prerelease", append ".0".
#define NumericVersion Copy(AppVersion, 1, Pos("-", AppVersion + "-") - 1)

#define AppName "Fardo"
#define AppExe "fardo.exe"
#define AppId "codes.tanis.fardo"
#define Publisher "Estanislao Pérez Nartallo"
#define AppURL "https://github.com/tanisperez/fardo"
#define ProgId "codes.tanis.fardo.archive"

; What Fardo opens. The same list as crates/fardo-app/src/state/associations.rs.
#dim Extensions[17]
#define Extensions[0] "zip"
#define Extensions[1] "7z"
#define Extensions[2] "tar"
#define Extensions[3] "gz"
#define Extensions[4] "tgz"
#define Extensions[5] "xz"
#define Extensions[6] "txz"
#define Extensions[7] "zst"
#define Extensions[8] "tzst"
#define Extensions[9] "bz2"
#define Extensions[10] "tbz"
#define Extensions[11] "tbz2"
#define Extensions[12] "rar"
#define Extensions[13] "iso"
#define Extensions[14] "cab"
#define Extensions[15] "deb"
#define Extensions[16] "rpm"
; The files and the folders.
#dim Kinds[2]
#define Kinds[0] "*"
#define Kinds[1] "Directory"

[Setup]
; Never change this GUID, it identifies the installed app for upgrades and the uninstaller.
; The doubled brace is Inno's escape for a literal one.
AppId={{9AAA1B5E-DC83-4D9A-BABE-92ECD77B6B7C}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#Publisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}
AppUpdatesURL={#AppURL}
VersionInfoVersion={#NumericVersion}.0
VersionInfoProductVersion={#NumericVersion}.0
VersionInfoCompany={#Publisher}
VersionInfoDescription={#AppName} setup
VersionInfoProductName={#AppName}
; Per user install, no UAC.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#AppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; The updater runs the installer silently while Fardo may be open: close it through the
; Restart Manager, never ask for a reboot, and relaunch from [Run].
CloseApplications=yes
RestartApplications=no
; Explorer and the open terminals read the "Open with" lists and the PATH again.
ChangesAssociations=yes
ChangesEnvironment=yes
SetupIconFile=..\..\crates\fardo-app\assets\fardo.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
OutputDir={#OutputDir}
OutputBaseFilename=fardo-{#AppVersion}-windows-x86_64-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

; Galician has no official Inno Setup translation; the installer speaks English to it.
[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"

[CustomMessages]
english.AddToPath=Add Fardo to the PATH (run "fardo photos.zip" from a terminal)
spanish.AddToPath=Añadir Fardo al PATH (ejecutar "fardo fotos.zip" desde una terminal)
italian.AddToPath=Aggiungi Fardo al PATH (esegui "fardo foto.zip" da un terminale)
english.Integration=Integration:
spanish.Integration=Integración:
italian.Integration=Integrazione:
english.AddToMenu=Add "Extract here" and "Compress with Fardo" to the menus of the Explorer
spanish.AddToMenu=Añadir "Extraer aquí" y "Comprimir con Fardo" a los menús del Explorador
italian.AddToMenu=Aggiungi "Estrai qui" e "Comprimi con Fardo" ai menu di Esplora file
english.ExtractHere=Extract here
spanish.ExtractHere=Extraer aquí
italian.ExtractHere=Estrai qui
english.CompressWith=Compress with Fardo
spanish.CompressWith=Comprimir con Fardo
italian.CompressWith=Comprimi con Fardo
english.Archive=Archive
spanish.Archive=Archivo comprimido
italian.Archive=Archivio compresso
english.About=Open, extract, make and change archives
spanish.About=Abre, extrae, crea y cambia archivos comprimidos
italian.About=Apri, estrai, crea e modifica archivi compressi
english.CloseFirst=Fardo is open. Close its windows to uninstall it.
spanish.CloseFirst=Fardo está abierto. Cierre sus ventanas para desinstalarlo.
italian.CloseFirst=Fardo è aperto. Chiudi le sue finestre per disinstallarlo.

[Tasks]
Name: "addtopath"; Description: "{cm:AddToPath}"; GroupDescription: "{cm:Integration}"
Name: "filemenu"; Description: "{cm:AddToMenu}"; GroupDescription: "{cm:Integration}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "{#AppExe}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\NOTICE"; DestDir: "{app}"; Flags: ignoreversion

; The app sets the explicit AppUserModelID codes.tanis.fardo, so the shortcuts must carry the
; same one or taskbar pinning and grouping break.
[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "{#AppId}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "{#AppId}"; Tasks: desktopicon
; "Send to" gives every selected file to one Fardo.
Name: "{usersendto}\{#AppName}"; Filename: "{app}\{#AppExe}"; Parameters: "--compress"; Tasks: filemenu

; HKA is HKCU here (lowest privileges), so nothing needs admin.
[Registry]
; The user PATH, only when Fardo is not on it yet; [Code] removes it on uninstall.
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: addtopath; Check: NeedsAddPath(ExpandConstant('{app}'))
; Fardo in the "Open with" list and in the default apps of Windows, for the archives. It never takes
; an extension by itself.
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""
Root: HKA; Subkey: "Software\Classes\{#ProgId}"; ValueType: string; ValueName: ""; ValueData: "{cm:Archive}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\{#ProgId}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"
Root: HKA; Subkey: "Software\Classes\{#ProgId}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""
; The key that holds the next ones goes too, unless something else is in it.
Root: HKA; Subkey: "Software\{#AppName}"; Flags: uninsdeletekeyifempty
Root: HKA; Subkey: "Software\{#AppName}\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\{#AppName}\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "{cm:About}"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{#AppName}"; ValueData: "Software\{#AppName}\Capabilities"; Flags: uninsdeletevalue
#sub Extension
  #define Ext Extensions[Index]
Root: HKA; Subkey: "Software\{#AppName}\Capabilities\FileAssociations"; ValueType: string; ValueName: ".{#Ext}"; ValueData: "{#ProgId}"
Root: HKA; Subkey: "Software\Classes\.{#Ext}\OpenWithProgids"; ValueType: string; ValueName: "{#ProgId}"; ValueData: ""; Flags: uninsdeletevalue
; "Extract here" in the menu of the archives, whatever opens them.
Root: HKA; Subkey: "Software\Classes\SystemFileAssociations\.{#Ext}\shell\{#AppId}.extract"; ValueType: string; ValueName: ""; ValueData: "{cm:ExtractHere}"; Flags: uninsdeletekey; Tasks: filemenu
Root: HKA; Subkey: "Software\Classes\SystemFileAssociations\.{#Ext}\shell\{#AppId}.extract"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\{#AppExe},0"; Tasks: filemenu
Root: HKA; Subkey: "Software\Classes\SystemFileAssociations\.{#Ext}\shell\{#AppId}.extract\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" --extract-here ""%1"""; Tasks: filemenu
#endsub
#define Index
#for {Index = 0; Index < DimOf(Extensions); Index++} Extension
; "Compress with Fardo" in the menu of one file or folder. Windows starts the program once for each
; one that is selected, so for several there is "Send to".
#sub Compress
  #define Kind Kinds[Index]
Root: HKA; Subkey: "Software\Classes\{#Kind}\shell\{#AppId}.compress"; ValueType: string; ValueName: ""; ValueData: "{cm:CompressWith}"; Flags: uninsdeletekey; Tasks: filemenu
Root: HKA; Subkey: "Software\Classes\{#Kind}\shell\{#AppId}.compress"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\{#AppExe},0"; Tasks: filemenu
Root: HKA; Subkey: "Software\Classes\{#Kind}\shell\{#AppId}.compress"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: filemenu
Root: HKA; Subkey: "Software\Classes\{#Kind}\shell\{#AppId}.compress\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" --compress ""%1"""; Tasks: filemenu
#endsub
#for {Index = 0; Index < DimOf(Kinds); Index++} Compress

; Interactively, a checkbox on the last page. Silent installs do not launch Fardo, except when
; the in-app updater asks for it with /relaunch=1.
[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\{#AppExe}"; Flags: nowait; Check: RelaunchRequested

[Code]
function RelaunchRequested: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:relaunch|0}') = '1');
end;

const
  EnvironmentKey = 'Environment';

{ Whether Dir is missing from the user PATH, compared without case and trailing backslash. }
function NeedsAddPath(Dir: string): Boolean;
var
  Path: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, EnvironmentKey, 'Path', Path) then
  begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + Uppercase(RemoveBackslashUnlessRoot(Dir)) + ';',
    ';' + Uppercase(Path) + ';') = 0;
end;

{ Removes the install folder from the user PATH when Fardo is uninstalled. }
procedure RemovePath(Dir: string);
var
  Path, Upper, Entry: string;
  Index: Integer;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, EnvironmentKey, 'Path', Path) then
    exit;
  { Upper is Path with a ';' in front, so a match at Index there starts at Index - 1 in Path:
    the ';' before the folder, or nothing when the folder is the first entry. }
  Entry := ';' + Uppercase(RemoveBackslashUnlessRoot(Dir));
  Upper := ';' + Uppercase(Path);
  Index := Pos(Entry + ';', Upper + ';');
  if Index = 0 then
    exit;
  if Index > 1 then
    Delete(Path, Index - 1, Length(Entry))
  else
  begin
    { The first entry: the folder without a ';' before it, then the ';' after it, if any. }
    Delete(Path, 1, Length(Entry) - 1);
    if (Length(Path) > 0) and (Path[1] = ';') then
      Delete(Path, 1, 1);
  end;
  RegWriteExpandStringValue(HKEY_CURRENT_USER, EnvironmentKey, 'Path', Path);
end;

{ Whether Fardo is running: Windows lets nobody write in the file of an open program. }
function IsOpen: Boolean;
var
  Exe: string;
  Stream: TFileStream;
begin
  Result := False;
  Exe := ExpandConstant('{app}\{#AppExe}');
  if not FileExists(Exe) then
    exit;
  try
    Stream := TFileStream.Create(Exe, fmOpenReadWrite or fmShareDenyNone);
    Stream.Free;
  except
    Result := True;
  end;
end;

{ An open Fardo would leave its file behind, and it may have changes that nobody saved: it asks to
  close it instead of doing it. }
function InitializeUninstall: Boolean;
begin
  Result := True;
  while Result and not UninstallSilent and IsOpen do
    Result := MsgBox(CustomMessage('CloseFirst'), mbError, MB_RETRYCANCEL) = IDRETRY;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemovePath(ExpandConstant('{app}'));
end;
