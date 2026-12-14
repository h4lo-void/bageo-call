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
; update Bageo starts itself (/NOCLOSEAPPLICATIONS /BAGEOSTAGE=1) closes and
; replaces nothing: as VS Code's background update does, it writes the new
; version into {app}\_ while Bageo runs on, and marks it whole last
; (.bageo-staged). Bageo then closes itself and a copy of it renames the
; staged files into place, putting the old ones back when a rename fails
; (crates/agent/src/update_swap.rs). Setup stopped or failing at any point
; leaves only {app}\_, which Bageo never uses and removes at its next start.
; Run by hand, Setup offers to close them (Restart Manager) and stops them
; when they do not answer: Bageo Status only hides when asked to close and
; Bageo has no window, and Bageo Status stops Bageo the same way when it
; quits. There is no AppMutex: with one, the silent setup would stop at once
; because Bageo is still running when it starts.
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
Source: "{#SourceDir}\*"; DestDir: "{code:GetDestDir}"; Flags: ignoreversion recursesubdirs createallsubdirs

; The setup Bageo starts logs its files under {app}\_; once they are in place
; the swap points the uninstaller's log at {app} (as VS Code's inno_updater
; did), so that removing Bageo removes them there. What the update itself
; makes in the program folder goes too.
[UninstallDelete]
Type: filesandordirs; Name: "{app}\_"
Type: filesandordirs; Name: "{app}\_old"
Type: files; Name: "{app}\_swap.json"
Type: filesandordirs; Name: "{app}\rollback"
Type: filesandordirs; Name: "{app}\rollback.new"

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

[Code]
{ Started by Bageo's own update: /BAGEOSTAGE=1 (VS Code: /update). }
function Staging(): Boolean;
begin
  Result := ExpandConstant('{param:BAGEOSTAGE|0}') = '1';
end;

{ Where the files go: beside the running Bageo while staging (VS Code's
  GetDestDir), else the program folder. }
function GetDestDir(Value: String): String;
begin
  if Staging() then
    Result := ExpandConstant('{app}\_')
  else
    Result := ExpandConstant('{app}');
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

var
  { Set by Bageo's own update: the stage, and whether it was written whole. }
  StageDir: String;
  StageDone: Boolean;

{ Bageo's own update: a stage left by a setup that was stopped goes first.
  Nothing Bageo runs from is touched and nothing is closed or waited for. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not Staging() then
    Exit;
  StageDir := ExpandConstant('{app}\_');
  if DirExists(StageDir) and not DelTree(StageDir, True, True, True) then
  begin
    Result := 'A stage from before could not be removed: ' + StageDir;
    Log('Bageo update stopped: ' + Result);
  end
  else
    Log('Bageo update: writing Bageo {#NumVersion} to ' + StageDir + '; Bageo keeps running.');
end;

{ Every file is in the stage: the mark says so, and which version it holds
  (VS Code: updating_version). Bageo uses a stage only with this mark. }
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and Staging() then
  begin
    StageDone := SaveStringToFile(StageDir + '\.bageo-staged', '{#NumVersion}', False);
    if StageDone then
      Log('Bageo update: the stage is whole; Bageo puts it in place once it closes.')
    else
      Log('Bageo update: the stage could not be marked whole; it will not be used.');
  end;
end;

{ Bageo's own update that did not get to the end: what it wrote goes. Bageo
  never stopped. A setup that is killed gets here not at all: Bageo removes
  the stage at its next start. }
procedure DeinitializeSetup();
begin
  if Staging() and (not StageDone) and (StageDir <> '') and DirExists(StageDir) then
  begin
    Log('Bageo update: removing the unfinished stage');
    DelTree(StageDir, True, True, True);
  end;
end;
