; SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
; SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>
;
; The Windows installer (Inno Setup 6). Built by .github/workflows/release.yml:
;   ISCC /DAppVersion=1.4.0 /DNumVersion=1.4.0 /DSourceDir=<package folder>
;        /DOutputDir=<folder> /DOutputName=<file name without .exe> bageo.iss
;
; Installs for the signed-in user only (no administrator needed) into
; %LOCALAPPDATA%\Programs\Bageo, with a "Bageo" shortcut on the desktop and in
; the Start menu. The shortcut opens Bageo Status, which starts Bageo in the
; background. Bageo keeps its data in the "data" folder there; removing the
; program leaves that folder alone.
;
; Windows Firewall: Bageo opens its console to the local network
; (http://bageo.local/). Adding a firewall rule needs an administrator, which
; this per-user install does not ask for, so Windows asks once ("Allow
; access") when Bageo first starts: choose Private networks (see the
; troubleshooting guide, "bageo.local does not open").

#ifndef AppVersion
  #error Pass /DAppVersion=...
#endif
#ifndef NumVersion
  #define NumVersion "0.0.0"
#endif

[Setup]
AppId={{6B1E3C52-8A4D-4F7B-9C2E-5D0A7B3F1E84}
AppName=Bageo
AppVersion={#AppVersion}
AppVerName=Bageo {#AppVersion}
AppPublisher=h4lo-void
AppPublisherURL=https://github.com/h4lo-void/bageo-call
VersionInfoVersion={#NumVersion}
DefaultDirName={localappdata}\Programs\Bageo
DisableDirPage=yes
DefaultGroupName=Bageo
DisableProgramGroupPage=yes
DisableWelcomePage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename={#OutputName}
SetupIconFile=..\icons\icon.ico
UninstallDisplayIcon={app}\bageo-status.exe
UninstallDisplayName=Bageo
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
; Bageo and Bageo Status may be running during an update or removal. The
; update Bageo starts itself (/NOCLOSEAPPLICATIONS /BAGEORELAUNCH=1) closes
; nothing: Bageo closes itself and Bageo Status with it, and Setup waits for
; both before it replaces a file (PrepareToInstall below). Run by hand, Setup
; offers to close them (Restart Manager) and stops them when they do not
; answer: Bageo Status only hides when asked to close and Bageo has no
; window, and Bageo Status stops Bageo the same way when it quits. There is
; no AppMutex: with one, the silent setup would stop at once because Bageo
; is still running when it starts.
CloseApplications=force
RestartApplications=no
ShowLanguageDialog=no
LanguageDetectionMethod=uilanguage

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
#if FileExists(CompilerPath + "Languages\ChineseTraditional.isl")
Name: "zhtw"; MessagesFile: "compiler:Languages\ChineseTraditional.isl"
#endif
#if FileExists(CompilerPath + "Languages\ChineseSimplified.isl")
Name: "zhcn"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
#endif
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "pt"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autodesktop}\Bageo"; Filename: "{app}\bageo-status.exe"; WorkingDir: "{app}"
Name: "{autoprograms}\Bageo"; Filename: "{app}\bageo-status.exe"; WorkingDir: "{app}"

[CustomMessages]
en.SetConsolePassword=Open Bageo and set the console password
#if FileExists(CompilerPath + "Languages\ChineseTraditional.isl")
zhtw.SetConsolePassword=開啟 Bageo 並設定控制台密碼
#endif
#if FileExists(CompilerPath + "Languages\ChineseSimplified.isl")
zhcn.SetConsolePassword=打开 Bageo 并设置控制台密码
#endif
ja.SetConsolePassword=Bageo を開いてコンソールのパスワードを設定する
ko.SetConsolePassword=Bageo를 열고 콘솔 비밀번호 정하기
es.SetConsolePassword=Abrir Bageo y poner la contraseña de la consola
fr.SetConsolePassword=Ouvrir Bageo et définir le mot de passe de la console
de.SetConsolePassword=Bageo öffnen und das Konsolen-Passwort festlegen
pt.SetConsolePassword=Abrir o Bageo e definir a senha do console

[Run]
; Bageo works only once its console has a password: while it has none, the last
; page offers to set it. Bageo Status then opens its window, where the password
; is set with the setup code Bageo writes to its data folder (never shown here).
Filename: "{app}\bageo-status.exe"; Parameters: "--set-password"; WorkingDir: "{app}"; Description: "{cm:SetConsolePassword}"; Flags: nowait postinstall skipifsilent; Check: NeedsConsolePassword
Filename: "{app}\bageo-status.exe"; WorkingDir: "{app}"; Description: "{cm:LaunchProgram,Bageo}"; Flags: nowait postinstall skipifsilent; Check: not NeedsConsolePassword
; The update Bageo starts itself (/VERYSILENT /BAGEORELAUNCH=1): Bageo Status
; comes back and checks that Bageo answers as the new version, or offers to
; put the previous one back. A failed setup gets here not at all; it starts
; Bageo Status again from DeinitializeSetup below.
Filename: "{app}\bageo-status.exe"; Parameters: "--after-update"; WorkingDir: "{app}"; Flags: nowait runasoriginaluser; Check: RelaunchRequested

[Code]
{ Started by Bageo's own update: /BAGEORELAUNCH=1. }
function RelaunchRequested(): Boolean;
begin
  Result := ExpandConstant('{param:BAGEORELAUNCH|0}') = '1';
end;

{ The value of Key in Bageo's .env, without quotes; empty when it is not set. }
function EnvValue(const Key: String): String;
var
  Lines: TArrayOfString;
  I: Integer;
  Line: String;
begin
  Result := '';
  if not LoadStringsFromFile(ExpandConstant('{app}\.env'), Lines) then
    Exit;
  for I := 0 to GetArrayLength(Lines) - 1 do
  begin
    Line := Trim(Lines[I]);
    if Pos(Key + '=', Line) = 1 then
    begin
      Result := Trim(Copy(Line, Length(Key) + 2, MaxInt));
      if (Length(Result) >= 2) and ((Result[1] = '"') or (Result[1] = '''')) then
        Result := Copy(Result, 2, Length(Result) - 2);
    end;
  end;
end;

{ Bageo's data folder: CALLS_DATA_DIR (relative to the program folder), else data\calls. }
function DataDir(): String;
begin
  Result := EnvValue('CALLS_DATA_DIR');
  if Result = '' then
    Result := ExpandConstant('{app}\data\calls')
  else if not ((Pos(':', Result) = 2) or (Pos('\', Result) = 1) or (Pos('/', Result) = 1)) then
    Result := ExpandConstant('{app}\') + Result;
end;

{ True while this Bageo has no console password: none in .env (CALLS_UI_TOKEN)
  and none saved in its settings (config\settings.json keeps it sealed). }
function NeedsConsolePassword(): Boolean;
var
  Raw: AnsiString;
  Text: String;
  P: Integer;
begin
  Result := EnvValue('CALLS_UI_TOKEN') = '';
  if not Result then
    Exit;
  if not LoadStringFromFile(AddBackslash(DataDir()) + 'config\settings.json', Raw) then
    Exit;
  Text := String(Raw);
  StringChangeEx(Text, ' ', '', True);
  StringChangeEx(Text, #9, '', True);
  StringChangeEx(Text, #13, '', True);
  StringChangeEx(Text, #10, '', True);
  P := Pos('"ui_password":"', Text);
  if (P > 0) and (Copy(Text, P + 15, 1) <> '"') then
    Result := False;
end;

const
  { How long Bageo's own update waits for Bageo and Bageo Status to close. }
  CloseWaitSeconds = 120;

var
  { Set once Bageo's own update has waited for Bageo: the program folder. }
  UpdateAppDir: String;
  UpdateInstalled: Boolean;

{ True while Path is a running program: Windows does not let a program file
  that runs be opened for writing, whatever others share. Opening it shared
  with everyone, a scanner that only reads it does not count. }
function InUse(const Path: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if not FileExists(Path) then
    Exit;
  try
    Stream := TFileStream.Create(Path, fmOpenReadWrite or fmShareDenyNone);
    Stream.Free;
  except
    Result := True;
  end;
end;

function BageoRunning(const AppDir: String): Boolean;
begin
  Result := InUse(AppDir + '\agent.exe') or InUse(AppDir + '\bageo-status.exe');
end;

{ Bageo's own update: Bageo closes itself and Bageo Status with it; nothing
  is closed from here. Setup waits for both, at most CloseWaitSeconds, before
  it replaces a file. Still running after that: Setup stops with nothing
  replaced and the reason in its log (/LOG=, in Bageo's data folder). }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Waited: Integer;
  Updates: String;
begin
  Result := '';
  if not RelaunchRequested() then
    Exit;
  UpdateAppDir := ExpandConstant('{app}');
  Updates := AddBackslash(DataDir()) + 'updates\';
  Waited := 0;
  while BageoRunning(UpdateAppDir) and (Waited < CloseWaitSeconds) do
  begin
    Sleep(1000);
    Waited := Waited + 1;
  end;
  { Bageo's note to Bageo Status: one started from now on must not close. }
  DeleteFile(Updates + 'closing.json');
  if BageoRunning(UpdateAppDir) then
  begin
    Result := 'Bageo did not close within ' + IntToStr(CloseWaitSeconds) + ' seconds; nothing was replaced.';
    Log('Bageo update stopped: ' + Result);
    { Nothing changed: there is no new version to check or to put back. }
    DeleteFile(Updates + 'pending.json');
  end
  else
    Log('Bageo update: Bageo and Bageo Status closed after ' + IntToStr(Waited) + ' s; replacing the program files.');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    UpdateInstalled := True;
end;

{ Bageo's own update that did not get to the end, that is any exit code but
  0 (stopped above, a file that could not be replaced, an error before):
  Bageo Status comes back unless it still runs. It starts Bageo and, while
  the update's pending.json is there, checks the version and offers to put
  the previous one back. Only a setup that is killed gets here not at all:
  the next start of Bageo Status does the same. }
procedure DeinitializeSetup();
var
  ResultCode: Integer;
  AppDir: String;
begin
  if (not RelaunchRequested()) or UpdateInstalled then
    Exit;
  AppDir := UpdateAppDir;
  if AppDir = '' then
    try
      AppDir := ExpandConstant('{app}');
    except
      AppDir := ExpandConstant('{localappdata}\Programs\Bageo');
    end;
  if (not FileExists(AppDir + '\bageo-status.exe')) or InUse(AppDir + '\bageo-status.exe') then
    Exit;
  Log('Bageo update: starting Bageo Status again');
  ExecAsOriginalUser(AppDir + '\bageo-status.exe', '', AppDir, SW_SHOWNORMAL, ewNoWait, ResultCode);
end;
