; Built by build.ps1, which passes AppVersion, SourceExe and HelperExe.

#define AppName "Beadpoint"

[Setup]
; Never change this: it is how Windows recognises an update of the same app.
AppId={{7E0B6C52-3B0F-4C0E-9C55-6B1E0B7D4A21}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
VersionInfoVersion={#AppVersion}
; Installs for the current user, so it needs no administrator rights.
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#AppName}
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; When updating, offer to close the running app first.
CloseApplications=yes
; But not the helper, which Claude keeps running: see MoveHelperAside.
CloseApplicationsFilter=beadpoint.exe,cursor-editor.exe
RestartApplications=no
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\beadpoint.exe
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
OutputDir=..\dist
OutputBaseFilename=Beadpoint-{#AppVersion}-setup

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "beadpoint.exe"; Flags: ignoreversion
; What Claude talks to. The app looks for it beside itself.
Source: "{#HelperExe}"; DestDir: "{app}"; DestName: "beadpoint-mcp.exe"; Flags: ignoreversion
; Under its old name too for those who had it, as Claude Code may have been told to start that.
Source: "{#HelperExe}"; DestDir: "{app}"; DestName: "cursor-editor-mcp.exe"; Flags: ignoreversion; Check: HadOldHelper
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\THIRD_PARTY_LICENSES.md"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; What it was called up to 0.8.2.
Type: files; Name: "{app}\cursor-editor.exe"
Type: files; Name: "{app}\cursor-editor-mcp.old*"
Type: files; Name: "{autoprograms}\Cursor Editor.lnk"
Type: files; Name: "{autodesktop}\Cursor Editor.lnk"
Type: files; Name: "{app}\beadpoint-mcp.old*"

[UninstallDelete]
Type: files; Name: "{app}\cursor-editor-mcp.old*"
Type: files; Name: "{app}\beadpoint-mcp.old*"

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\beadpoint.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\beadpoint.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\beadpoint.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

; Packages and applied cursors live in %LOCALAPPDATA%\Beadpoint, or CursorEditor if they were
; there before the app was renamed. Uninstalling leaves
; them alone, because Windows may still be using the applied cursors.

[Code]
var
  OldHelper: Boolean;

function HadOldHelper: Boolean;
begin
  Result := OldHelper;
end;

{ A running program can't be replaced, but it can be renamed. Claude goes on with the old
  helper until it is restarted, and the next update deletes it. }
procedure MoveHelperAside(Name: String);
var
  Helper, Old: String;
  I: Integer;
begin
  Helper := ExpandConstant('{app}\' + Name + '.exe');
  if not FileExists(Helper) then
    exit;
  for I := 1 to 100 do
  begin
    Old := ExpandConstant('{app}\' + Name + '.old') + IntToStr(I);
    if not FileExists(Old) or DeleteFile(Old) then
    begin
      RenameFile(Helper, Old);
      exit;
    end;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
  begin
    OldHelper := FileExists(ExpandConstant('{app}\cursor-editor-mcp.exe'));
    MoveHelperAside('beadpoint-mcp');
    MoveHelperAside('cursor-editor-mcp');
  end;
end;
