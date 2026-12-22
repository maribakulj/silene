; The installer for one person: no administrator, no question but the language
; Windows already knows. iscc /DBinaries=<folder> /DOut=<folder> /DVersion=<x.y.z>

[Setup]
AppId={{5B0C5E0B-6C0F-4E0B-9C1C-7A3D1D7F7453}
AppName=Silene
AppVersion={#Version}
AppPublisher=Silene
AppPublisherURL=https://github.com/maribakulj/silene-r
AppSupportURL=https://github.com/maribakulj/silene-r/issues
VersionInfoVersion={#Version}
DefaultDirName={localappdata}\Programs\Silene
PrivilegesRequired=lowest
DisableDirPage=yes
DisableProgramGroupPage=yes
ShowLanguageDialog=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
; Silene is asked to stop, below: it finishes what it is writing.
CloseApplications=no
SetupIconFile=..\icons\silene.ico
UninstallDisplayIcon={app}\silene.exe
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir={#Out}
OutputBaseFilename=silene-{#Version}-windows-x64

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[CustomMessages]
en.Running=Silene is still running. Quit it with its icon near the clock, then try again.
fr.Running=Silene fonctionne encore. Quittez-le avec son icône près de l'horloge, puis recommencez.
en.EraseData=Also erase the data that Silene keeps on this computer (settings, records, backups)?%n%nAnswer No to find them again if you reinstall Silene.
fr.EraseData=Effacer aussi les données que Silene garde sur cet ordinateur (réglages, notices, sauvegardes) ?%n%nRépondez Non pour les retrouver si vous réinstallez Silene.

[Files]
Source: "{#Binaries}\silene.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Binaries}\silene-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\..\NOTICE"; DestDir: "{app}"; DestName: "NOTICE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Silene"; Filename: "{app}\silene-desktop.exe"; IconFilename: "{app}\silene.exe"

[Registry]
; Written by Silene when asked to start at login (crates/silene/src/login.rs).
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Silene"; Flags: uninsdeletevalue dontcreatekey

[Run]
Filename: "{app}\silene-desktop.exe"; Description: "{cm:LaunchProgram,Silene}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\silene-desktop.exe"; Flags: nowait; Check: AskedBySilene

[UninstallDelete]
Type: files; Name: "{app}\*.old"
Type: files; Name: "{app}\*.new"

[Code]
function Given(Parameter: String): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), Parameter) = 0 then
      Result := True;
end;

{ An update started from Silene opens it again. }
function AskedBySilene: Boolean;
begin
  Result := Given('/RELAUNCH');
end;

{ Windows lets nobody write in a program that runs. }
function Runs(Path: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if FileExists(Path) then
    try
      Stream := TFileStream.Create(Path, fmOpenReadWrite or fmShareExclusive);
      Stream.Free;
    except
      Result := True;
    end;
end;

function Stopped: Boolean;
var
  Path: String;
  Code, Tries: Integer;
begin
  Path := ExpandConstant('{app}\silene.exe');
  if Runs(Path) then
    Exec(Path, 'quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Tries := 0;
  while Runs(Path) and (Tries < 100) do
  begin
    Sleep(100);
    Tries := Tries + 1;
  end;
  Result := not Runs(Path);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  if Stopped then
    Result := ''
  else begin
    Result := CustomMessage('Running');
    { Nothing was replaced, and nobody sees this message: the version before,
      or the page of the one that still runs, opens. }
    if AskedBySilene then
      Exec(ExpandConstant('{app}\silene-desktop.exe'), '', '', SW_SHOWNORMAL, ewNoWait, Code);
  end;
end;

function InitializeUninstall: Boolean;
begin
  Result := Stopped;
  if not Result then
    SuppressibleMsgBox(CustomMessage('Running'), mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Code: Integer;
  Erase: Boolean;
begin
  if Step <> usUninstall then
    exit;
  if UninstallSilent then
    Erase := Given('/ERASEDATA')
  else
    Erase := MsgBox(CustomMessage('EraseData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
  if Erase then
    Exec(ExpandConstant('{app}\silene.exe'), 'uninstall-data --yes', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;
