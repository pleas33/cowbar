; cowbar installer (Inno Setup 6). Installs cowbar alone: cowbar keeps Windows 11's own Start
; menu away by itself (hotkey.rs masks the Win release, startguard.rs closes Start if it shows
; anyway). Versions up to 2.3.3 also installed Open-Shell for that; upgrading removes that copy
; (see RemoveBundledOpenShell), but leaves an Open-Shell the user set up themselves.
;
; Build:   iscc installer\cowbar.iss      (from the repo root, after `cargo build --release`)
; Output:  installer\output\cowbar-setup-<version>.exe

#define AppName "cowbar"
#define AppVersion "2.6.10"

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
; Elevated: cowbar goes in Program Files and starts at login for every user (HKLM Run), and
; removing an older bundled Open-Shell needs admin too.
PrivilegesRequired=admin
LicenseFile=license.txt
UninstallDisplayIcon={app}\cowbar.exe
; Setup stops cowbar itself (PrepareToInstall). Windows' Restart Manager would also close
; Explorer, which holds the old helper DLL, and leave it closed.
CloseApplications=no
RestartApplications=no
; .cowtheme files open with cowbar (installs the theme).
ChangesAssociations=yes

[Files]
Source: "..\target\release\cowbar.exe"; DestDir: "{app}"; Flags: ignoreversion
; Runs inside Explorer while cowbar blocks Start. Named after the version: Explorer keeps the old
; one loaded until it restarts, so an update never has to overwrite it.
Source: "..\target\release\cowbar_shellhook.dll"; DestDir: "{app}"; DestName: "cowbar-shellhook-{#AppVersion}.dll"; Flags: onlyifdoesntexist uninsrestartdelete
Source: "..\LICENSE"; DestDir: "{app}\licenses"; DestName: "cowbar-LICENSE.txt"

[InstallDelete]
; Helpers from older versions (any still loaded in Explorer go when it next restarts).
Type: files; Name: "{app}\cowbar-shellhook-*.dll"
; Left by versions that bundled Open-Shell.
Type: files; Name: "{app}\licenses\OpenShell-LICENSE.txt"

[Icons]
Name: "{group}\cowbar"; Filename: "{app}\cowbar.exe"
Name: "{group}\Uninstall cowbar"; Filename: "{uninstallexe}"

[Registry]
; Start cowbar at login, for every user on the machine (the installer runs elevated, so a
; per-user HKCU entry would only cover whoever happened to install it).
Root: HKLM; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; \
    ValueName: "cowbar"; ValueData: """{app}\cowbar.exe"""; Flags: uninsdeletevalue
; Remove the trial stamp older versions (2.0.6 - 2.0.9) wrote; cowbar is free now.
Root: HKLM; Subkey: "Software\cowbar"; Flags: deletekey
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

[Run]
Filename: "{app}\cowbar.exe"; Description: "Start cowbar now"; \
    Flags: nowait postinstall skipifsilent runasoriginaluser
; A silent install is cowbar updating itself: start the new version straight away.
Filename: "{app}\cowbar.exe"; Flags: nowait runasoriginaluser; Check: WizardSilent

[UninstallRun]
; Stop cowbar so it puts the Windows taskbar back.
Filename: "{sys}\taskkill.exe"; Parameters: "/IM cowbar.exe"; Flags: runhidden; \
    RunOnceId: "StopCowbar"
; Give back the user's own Windows accent color and light/dark mode (bar.match_windows).
Filename: "{app}\cowbar.exe"; Parameters: "--restore-colors"; \
    Flags: runhidden waituntilterminated; RunOnceId: "RestoreColors"

[UninstallDelete]
Type: filesandordirs; Name: "{app}"

[Code]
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

// cowbar 2.3.3 and older installed Open-Shell set to open NOTHING on the Win key (WinKey = 0 in
// its machine-wide key). Nobody sets that up on purpose, so it marks the copy as ours. An
// Open-Shell the user installed for its own menu has another value and is left alone.
function BundledOpenShell(var Code: String): Boolean;
var
  WinKey: Cardinal;
begin
  Result := FindOpenShellCode(Code)
    and RegQueryDWordValue(HKLM64, 'Software\OpenShell\StartMenu', 'WinKey', WinKey)
    and (WinKey = 0);
end;

procedure RemoveBundledOpenShell;
var
  Code: String;
  ResultCode: Integer;
begin
  if not BundledOpenShell(Code) then
    Exit;
  WizardForm.StatusLabel.Caption := 'Removing Open-Shell (cowbar no longer needs it)...';
  Exec(ExpandConstant('{sys}\msiexec.exe'), '/x ' + Code + ' /qn /norestart', '', SW_HIDE,
    ewWaitUntilTerminated, ResultCode);
  // The settings older setups wrote for it.
  RegDeleteKeyIncludingSubkeys(HKLM64, 'Software\OpenShell\StartMenu');
  RegDeleteKeyIncludingSubkeys(HKCU, 'Software\OpenShell\StartMenu\Settings');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    RemoveBundledOpenShell;
    // cowbar's own "start with Windows" toggle writes a per-user Run entry. The machine-wide one
    // above replaces it; leaving both would start cowbar twice at login. (Setup is elevated, so
    // HKCU is the account that approved the UAC prompt.)
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'cowbar');
  end;
end;
