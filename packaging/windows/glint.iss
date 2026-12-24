; The Windows installer (REL-003), for Inno Setup 6. For the user who runs it:
; no elevation, nothing outside the user's own folders and registry.
;
;   iscc /DAppVersion=0.0.0 /DPrograms=DIR /DDocuments=DIR /ODIR glint.iss
;
; Programs holds glint.exe, glint-daemon.exe and glint-desktop.exe, Documents
; the licence texts and the SBOM. The result is not signed (REL-007).

[Setup]
AppId={{8A6B7C0E-6C1B-4C53-9B5A-3D0C1B8C5E21}
AppName=Glint
AppVersion={#AppVersion}
AppPublisher=Astraive
AppPublisherURL=https://github.com/Astraive/Glint
AppSupportURL=https://github.com/Astraive/Glint/blob/main/SUPPORT.md
DefaultDirName={localappdata}\Programs\Glint
DisableProgramGroupPage=yes
DisableDirPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 11, the only version Glint is tried on (ADR 0002).
MinVersion=10.0.22000
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no
SetupIconFile=..\..\apps\desktop\src-tauri\icons\icon.ico
UninstallDisplayIcon={app}\glint-desktop.exe
OutputBaseFilename=glint-setup-{#AppVersion}
WizardStyle=modern

[Files]
Source: "{#Programs}\glint.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Programs}\glint-daemon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Programs}\glint-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Documents}\THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Documents}\glint.cdx.json"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Glint"; Filename: "{app}\glint-daemon.exe"; Parameters: "--manager"; IconFilename: "{app}\glint-desktop.exe"

[Registry]
; Opening a .glint file shows it in the manager, which asks before it installs.
Root: HKCU; Subkey: "Software\Classes\Astraive.Glint.Package"; ValueType: string; ValueData: "Glint theme"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Astraive.Glint.Package\DefaultIcon"; ValueType: string; ValueData: "{app}\glint-desktop.exe,0"
Root: HKCU; Subkey: "Software\Classes\Astraive.Glint.Package\shell\open\command"; ValueType: string; ValueData: """{app}\glint-desktop.exe"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\.glint\OpenWithProgids"; ValueType: string; ValueName: "Astraive.Glint.Package"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Classes\.glint"; Flags: uninsdeletekeyifempty
; The core writes this value itself. Even if it cannot run any more when Glint
; is removed, the value goes.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Glint"; Flags: uninsdeletevalue dontcreatekey

[Run]
Filename: "{app}\glint-daemon.exe"; Parameters: "--manager"; Description: "Open Glint"; Flags: nowait postinstall skipifsilent

[Code]
const
  WebView2 = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}';
  WebView2Page = 'https://developer.microsoft.com/microsoft-edge/webview2/consumer/';

function RunsWebView2(Root: Integer; Key: String): Boolean;
var
  Version: String;
begin
  Result := RegQueryStringValue(Root, Key, 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0');
  if Result then
    Log('WebView2 Runtime: ' + Version);
end;

{ Runs a program of Glint and waits. False when it failed. }
function RunGlint(Name, Parameters: String): Boolean;
var
  Code: Integer;
begin
  Result := Exec(ExpandConstant('{app}\' + Name), Parameters, '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
  Log(Format('%s %s: exit code %d', [Name, Parameters, Code]));
end;

{ An update replaces programs that may be running. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if FileExists(ExpandConstant('{app}\glint-daemon.exe')) and not RunGlint('glint-daemon.exe', '--stop') then
    Result := 'Glint is still running and did not stop. Restart the computer and try again.';
end;

{ The manager's window needs the WebView2 Runtime, which Windows 11 brings
  along. The installer downloads nothing itself. }
procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
begin
  if (CurStep <> ssPostInstall)
    or RunsWebView2(HKLM, 'SOFTWARE\WOW6432Node\' + WebView2)
    or RunsWebView2(HKCU, 'Software\' + WebView2) then
    Exit;
  Log('WebView2 Runtime: missing');
  if SuppressibleMsgBox('Glint needs the Microsoft Edge WebView2 Runtime to show its window, and this '
    + 'computer does not have it. Open Microsoft''s download page?', mbConfirmation, MB_YESNO, IDNO) = IDYES then
    ShellExecAsOriginalUser('open', WebView2Page, '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
begin
  if CurUninstallStep <> usUninstall then
    Exit;
  { Ask the manager's window to close, then make sure that it is gone. }
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM glint-desktop.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  if Code = 0 then begin
    Sleep(2000);
    Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM glint-desktop.exe', '', SW_HIDE, ewWaitUntilTerminated, Code);
  end;
  if not RunGlint('glint-daemon.exe', '--uninstall') then
    SuppressibleMsgBox('Glint could not undo everything it changed on this desktop. A wallpaper that it set '
      + 'may stay; you can choose another in Windows'' settings.', mbInformation, MB_OK, IDOK);
end;
