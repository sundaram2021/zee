; ISCC /DSourceExe="<absolute path>" /DAppVersion=1.2.3 /O"<output dir>" zee.iss
[Setup]
AppId=Zee.Native
AppName=Zee
AppVersion={#AppVersion}
AppPublisher=Zee
AppPublisherURL=https://github.com/sundaram2021/zee
DefaultDirName={localappdata}\Programs\Zee
UsePreviousAppDir=no
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\Zee.exe
OutputBaseFilename=Zee-{#AppVersion}-windows-x64-setup
WizardStyle=modern
CloseApplications=no
RestartApplications=no

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "Zee.exe"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{tmp}\exe.sha256"; DestDir: "{app}"; DestName: ".zee-managed.sha256"; Flags: external ignoreversion
Source: "managed"; DestDir: "{app}"; DestName: ".zee-managed"; Flags: onlyifdoesntexist

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Icons]
Name: "{userprograms}\Zee"; Filename: "{app}\Zee.exe"
Name: "{userdesktop}\Zee"; Filename: "{app}\Zee.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Zee.Native\Ownership"; ValueType: string; ValueName: "MenuPath"; ValueData: "{userprograms}\Zee.lnk"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Zee.Native\Ownership"; ValueType: string; ValueName: "DesktopPath"; ValueData: "{userdesktop}\Zee.lnk"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Zee.Native\Ownership"; ValueType: string; ValueName: "License"; ValueData: "{code:LicenseHash}"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKCU; Subkey: "Software\Zee.Native\Ownership"; ValueType: string; ValueName: "Menu"; ValueData: "{code:MenuHash}"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Zee.Native\Ownership"; ValueType: string; ValueName: "Desktop"; ValueData: "{code:DesktopHash}"; Flags: uninsdeletevalue; Tasks: desktopicon

[Run]
Filename: "{app}\Zee.exe"; Description: "{cm:LaunchProgram,Zee}"; Flags: nowait postinstall skipifsilent

[Code]
function GetFileAttributes(Name: String): Cardinal;
  external 'GetFileAttributesW@kernel32.dll stdcall';

function IsLink(Path: String): Boolean;
var
  Attr: Cardinal;
begin
  Attr := GetFileAttributes(Path);
  Result := (Attr <> $FFFFFFFF) and ((Attr and $400) <> 0);
end;

function ManagedDirectory: Boolean;
var
  Path: String;
  Size: Integer;
  Marker: AnsiString;
begin
  Path := ExpandConstant('{app}\.zee-managed');
  Result := not IsLink(Path) and FileSize(Path, Size) and (Size = 7) and
    LoadStringFromFile(Path, Marker) and (Marker = 'zee-v1'#10);
end;

function SafePath: Boolean;
begin
  Result := (CompareText(ExpandConstant('{app}'), ExpandConstant('{localappdata}\Programs\Zee')) = 0)
    and not IsLink(ExpandConstant('{localappdata}\Programs'))
    and not IsLink(ExpandConstant('{app}'))
    and not IsLink(ExpandConstant('{app}\Zee.exe'))
    and not IsLink(ExpandConstant('{app}\LICENSE'));
end;

function LicenseHash(Param: String): String;
begin
  Result := GetSHA256OfFile(ExpandConstant('{app}\LICENSE'));
end;

function MenuHash(Param: String): String;
begin
  Result := GetSHA256OfFile(ExpandConstant('{userprograms}\Zee.lnk'));
end;

function DesktopHash(Param: String): String;
begin
  Result := GetSHA256OfFile(ExpandConstant('{userdesktop}\Zee.lnk'));
end;

function Owned(Path, Name: String; Existing: Boolean): Boolean;
var
  Hash: String;
begin
  Path := ExpandConstant(Path);
  Result := not IsLink(Path) and not DirExists(Path) and
    (not FileExists(Path) or (Existing and
    RegQueryStringValue(HKCU, 'Software\Zee.Native\Ownership', Name, Hash) and
    (Hash = GetSHA256OfFile(Path))));
end;

function OwnedExe: Boolean;
var
  Path: String;
  Size: Integer;
  Hash: AnsiString;
begin
  Path := ExpandConstant('{app}\.zee-managed.sha256');
  Result := not IsLink(Path) and FileSize(Path, Size) and (Size = 65) and
    LoadStringFromFile(Path, Hash) and FileExists(ExpandConstant('{app}\Zee.exe')) and
    (Hash = GetSHA256OfFile(ExpandConstant('{app}\Zee.exe')) + #10);
end;

function OriginalPaths(Existing: Boolean): Boolean;
var
  Menu, Desktop: String;
begin
  if Existing then
    Result := RegQueryStringValue(HKCU, 'Software\Zee.Native\Ownership', 'MenuPath', Menu) and
      RegQueryStringValue(HKCU, 'Software\Zee.Native\Ownership', 'DesktopPath', Desktop) and
      (Menu = ExpandConstant('{userprograms}\Zee.lnk')) and
      (Desktop = ExpandConstant('{userdesktop}\Zee.lnk'))
  else
    Result := not RegKeyExists(HKCU, 'Software\Zee.Native\Ownership') and
      not RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Zee.Native_is1');
end;

var
  MarkerHandle: THandle;

function OpenMarker(Name: String; Access, Share, Security, Creation, Flags, Template: Cardinal): THandle;
  external 'CreateFileW@kernel32.dll stdcall';
function LockFile(Handle: THandle; Offset, OffsetHigh, Length, LengthHigh: Cardinal): Integer;
  external 'LockFile@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Integer;
  external 'CloseHandle@kernel32.dll stdcall';

procedure ReleaseMarker;
begin
  if MarkerHandle <> 0 then begin
    CloseHandle(MarkerHandle);
    MarkerHandle := 0;
  end;
end;

function LockMarker: Boolean;
begin
  { Lock beyond buffered marker reads so reads still work. Rust locks the whole file. }
  MarkerHandle := OpenMarker(ExpandConstant('{app}\.zee-managed'), $80000000, 7, 0, 3, $00200000, 0);
  if MarkerHandle = THandle(-1) then MarkerHandle := 0;
  Result := (MarkerHandle <> 0) and (LockFile(MarkerHandle, $40000000, 0, 1, 0) <> 0);
  if not Result then ReleaseMarker;
end;

function Absent(Path: String): Boolean;
begin
  Result := (GetFileAttributes(Path) = $FFFFFFFF)
    and (DLLGetLastError = 2);
end;

procedure DeinitializeSetup;
begin
  ReleaseMarker;
end;

procedure DeinitializeUninstall;
begin
  ReleaseMarker;
end;

function Verified(Existing: Boolean): Boolean;
begin
  ReleaseMarker;
  Result := SafePath and OriginalPaths(Existing) and
    (not Existing or (LockMarker and Absent(ExpandConstant('{app}\.zee-managed.pending')) and
      ManagedDirectory and OwnedExe)) and
    Owned('{app}\LICENSE', 'License', Existing) and
    Owned('{userprograms}\Zee.lnk', 'Menu', Existing) and
    Owned('{userdesktop}\Zee.lnk', 'Desktop', Existing);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := 'Zee cannot verify ownership. Move any unrelated files or shortcuts first.';
  if Verified(DirExists(ExpandConstant('{app}'))) and
     SaveStringToFile(ExpandConstant('{tmp}\exe.sha256'), Lowercase('{#GetSHA256OfFile(SourceExe)}') + #10, False) then
    Result := '';
end;

function InitializeUninstall: Boolean;
begin
  Result := Verified(True);
  if not Result then
    SuppressibleMsgBox('Cannot verify this Zee installation. No files were removed.', mbError, MB_OK, IDOK);
end;
