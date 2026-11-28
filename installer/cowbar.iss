; cowbar installer (Inno Setup 6). One setup for the buyer: it installs cowbar and, silently,
; the Start Menu part of Open-Shell, configured so that Open-Shell opens NOTHING on the Win key or
; the Start button. Open-Shell is what keeps Windows 11's own Start from appearing; cowbar's
; keyboard hook then owns the Win key and opens cowbar's menu.
;
; Build:   iscc installer\cowbar.iss      (from the repo root, after `cargo build --release`)
; Output:  installer\output\cowbar-setup-<version>.exe
;
; Open-Shell is MIT licensed; its license ships in {app}\licenses and is shown on the license page.

#define AppName "cowbar"
#define AppVersion "2.0.8"
#define OpenShellSetup "OpenShellSetup_4_4_198.exe"

[Setup]
AppId={{ECE7EBDC-7117-429A-B1F3-09AFF576C6CC}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=cowbar
DefaultDirName={autopf}\cowbar
DefaultGroupName=cowbar
DisableProgramGroupPage=yes
OutputDir=output
OutputBaseFilename=cowbar-setup-{#AppVersion}
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Open-Shell's installer needs admin rights, so the whole setup runs elevated.
PrivilegesRequired=admin
LicenseFile=license.txt
UninstallDisplayIcon={app}\cowbar.exe
CloseApplications=yes
RestartApplications=no
; .cowtheme files open with cowbar (installs the theme).
ChangesAssociations=yes

[Files]
Source: "..\target\release\cowbar.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}\licenses"; DestName: "cowbar-LICENSE.txt"
Source: "vendor\OpenShell-LICENSE.txt"; DestDir: "{app}\licenses"
Source: "vendor\{#OpenShellSetup}"; DestDir: "{tmp}"; Flags: deleteafterinstall

[Icons]
Name: "{group}\cowbar"; Filename: "{app}\cowbar.exe"
Name: "{group}\Uninstall cowbar"; Filename: "{uninstallexe}"

[Registry]
; Start cowbar at login, for every user on the machine (the installer runs elevated, so a
; per-user HKCU entry would only cover whoever happened to install it).
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; \
    ValueName: "cowbar"; ValueData: """{app}\cowbar.exe"""; Flags: uninsdeletevalue
; Each install gets a new stamp, and cowbar restarts the 14-day trial when the stamp changes.
Root: HKLM; Subkey: "Software\cowbar"; ValueType: string; ValueName: "InstallStamp"; \
    ValueData: "{code:InstallStamp}"; Flags: uninsdeletekey
; Double-clicking a .cowtheme file (from the theme gallery, a chat, ...) installs it and switches
; to it. HKA is HKLM here, since Setup runs elevated.
Root: HKA; Subkey: "Software\Classes\.cowtheme"; ValueType: string; ValueName: ""; \
    ValueData: "cowbar.theme"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\cowbar.theme"; ValueType: string; ValueName: ""; \
    ValueData: "cowbar theme"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\cowbar.theme\DefaultIcon"; ValueType: string; \
    ValueName: ""; ValueData: "{app}\cowbar.exe,0"
Root: HKA; Subkey: "Software\Classes\cowbar.theme\shell\open\command"; ValueType: string; \
    ValueName: ""; ValueData: """{app}\cowbar.exe"" --install-theme ""%1"""
; Open-Shell must open NOTHING: that is what keeps Windows 11's own Start menu from appearing,
; and cowbar's keyboard hook then owns the Win key. 0 = Nothing, 1 = Open-Shell's own menu,
; 2 = Windows' Start (from Open-Shell's SettingsUI.cpp radio order).
;
; HKLM\SOFTWARE\OpenShell\StartMenu is Open-Shell's machine-wide key (confirmed by its
; maintainer in Open-Shell-Menu issue #175); the "_Default" suffix for defaults is only a user
; report, so both spellings are written. The per-user copy below covers the account that runs
; the installer, whose settings would otherwise override these defaults.
Root: HKLM; Subkey: "Software\OpenShell\StartMenu"; ValueType: dword; ValueName: "WinKey"; \
    ValueData: 0; Flags: uninsdeletevalue
Root: HKLM; Subkey: "Software\OpenShell\StartMenu"; ValueType: dword; ValueName: "WinKey_Default"; \
    ValueData: 0; Flags: uninsdeletevalue
Root: HKLM; Subkey: "Software\OpenShell\StartMenu"; ValueType: dword; ValueName: "MouseClick"; \
    ValueData: 0; Flags: uninsdeletevalue
Root: HKLM; Subkey: "Software\OpenShell\StartMenu"; ValueType: dword; \
    ValueName: "MouseClick_Default"; ValueData: 0; Flags: uninsdeletevalue
Root: HKLM; Subkey: "Software\OpenShell\StartMenu"; ValueType: dword; ValueName: "ShiftWin"; \
    ValueData: 0; Flags: uninsdeletevalue
Root: HKLM; Subkey: "Software\OpenShell\StartMenu"; ValueType: dword; ValueName: "ShiftClick"; \
    ValueData: 0; Flags: uninsdeletevalue

[Run]
; Open-Shell first, silently, Start Menu component only.
Filename: "{tmp}\{#OpenShellSetup}"; Parameters: "/qn ADDLOCAL=StartMenu"; \
    StatusMsg: "Installing the Start menu blocker (Open-Shell)..."; Flags: waituntilterminated
Filename: "{app}\cowbar.exe"; Description: "Start cowbar now"; \
    Flags: nowait postinstall skipifsilent runasoriginaluser
; A silent install is cowbar updating itself: start the new version straight away.
Filename: "{app}\cowbar.exe"; Flags: nowait runasoriginaluser; Check: WizardSilent

[UninstallRun]
; Stop cowbar so it puts the Windows taskbar back, then remove Open-Shell.
Filename: "{sys}\taskkill.exe"; Parameters: "/IM cowbar.exe"; Flags: runhidden; \
    RunOnceId: "StopCowbar"
Filename: "{sys}\msiexec.exe"; Parameters: "/x {code:OpenShellProductCode} /qn"; \
    Flags: runhidden waituntilterminated; Check: OpenShellInstalled; RunOnceId: "RemoveOpenShell"

[UninstallDelete]
Type: filesandordirs; Name: "{app}"

[Code]
// A new stamp on every install: cowbar starts a fresh trial when it sees one it hasn't seen.
function InstallStamp(Param: String): String;
begin
  Result := GetDateTimeString('yyyymmddhhnnss', #0, #0);
end;

// Stop every running cowbar first (an older install, or a copy started from somewhere else),
// so the new one isn't fighting a second bar over the Win key. Its watchdog puts the Windows
// taskbar back in the meantime.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM cowbar.exe', '', SW_HIDE,
    ewWaitUntilTerminated, ResultCode);
  Sleep(1500);
  Result := '';
end;
// Open-Shell registers itself as an MSI product; find its product code in the uninstall list.
function FindOpenShellCode(var Code: String): Boolean;
var
  Keys: TArrayOfString;
  I: Integer;
  Name: String;
begin
  Result := False;
  if RegGetSubkeyNames(HKLM64, 'Software\Microsoft\Windows\CurrentVersion\Uninstall', Keys) then
    for I := 0 to GetArrayLength(Keys) - 1 do
      if RegQueryStringValue(HKLM64,
          'Software\Microsoft\Windows\CurrentVersion\Uninstall\' + Keys[I], 'DisplayName', Name)
        and (Pos('Open-Shell', Name) = 1) and (Copy(Keys[I], 1, 1) = '{') then
      begin
        Code := Keys[I];
        Result := True;
        Exit;
      end;
end;

function OpenShellInstalled: Boolean;
var
  Code: String;
begin
  Result := FindOpenShellCode(Code);
end;

function OpenShellProductCode(Param: String): String;
begin
  if not FindOpenShellCode(Result) then
    Result := '';
end;

// Per-user Open-Shell settings for the account running Setup (a user's own settings override the
// machine-wide defaults above). Setup is elevated, so HKCU here is the hive of the account that
// approved the UAC prompt, which is the buyer in the normal case.
procedure SetOpenShellUserSettings;
var
  Key: String;
begin
  Key := 'Software\OpenShell\StartMenu\Settings';
  RegWriteDWordValue(HKCU, Key, 'WinKey', 0);
  RegWriteDWordValue(HKCU, Key, 'MouseClick', 0);
  RegWriteDWordValue(HKCU, Key, 'ShiftWin', 0);
  RegWriteDWordValue(HKCU, Key, 'ShiftClick', 0);
  // cowbar's own "start with Windows" toggle writes a per-user Run entry. The machine-wide one
  // above replaces it; leaving both would start cowbar twice at login.
  RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'cowbar');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    SetOpenShellUserSettings;
end;

// Leave Open-Shell's settings alone on uninstall unless we're also removing Open-Shell.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\OpenShell\StartMenu\Settings');
end;
