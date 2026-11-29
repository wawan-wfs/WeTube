#define AppName "WeTube Desktop by WFS Project"
#define AppVersion "0.8.0"
[Setup]
AppId={{0F9A10D4-4D59-4CB5-9299-A6984FCF4AC0}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=WFS Project
VersionInfoCompany=WFS Project
VersionInfoDescription=WeTube Desktop by WFS Project
VersionInfoProductName=WeTube Desktop by WFS Project
VersionInfoVersion=0.8.0.0
DefaultDirName={localappdata}\Programs\WFS Project\WeTube Desktop
DefaultGroupName=WFS Project\WeTube Desktop
; Preserve the uninstall log on in-place upgrades; relocation is explicit.
UsePreviousAppDir=yes
DisableDirPage=no
SetupMutex=WeTubeDesktopNativeSetup
UsePreviousGroup=no
DisableProgramGroupPage=yes
AllowNoIcons=no
AllowRootDirectory=no
AllowUNCPath=no
AllowNetworkDrive=no
CloseApplications=yes
RestartApplications=no
SetupLogging=yes
UninstallDisplayName={#AppName}
AppPublisherURL=https://github.com/wawan-wfs/WeTube
AppSupportURL=https://github.com/wawan-wfs/WeTube/issues
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17134
OutputDir=..\dist
OutputBaseFilename=WeTube-Desktop-Native-x64-online-setup
SetupIconFile=..\assets\streamtube.ico
LicenseFile=..\LICENSE
InfoBeforeFile=runtime-notice.txt
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
UninstallDisplayIcon={app}\wetube.exe
[Files]
Source: "..\target\release\wetube.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{tmp}\wetube-runtime\libmpv-2.dll"; DestDir: "{app}"; Flags: external ignoreversion; ExternalSize: 0
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "UPSTREAM-LICENSE.txt"; Flags: ignoreversion
Source: "runtime-notice.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion
[Icons]
Name: "{group}\WeTube Desktop"; Filename: "{app}\wetube.exe"; WorkingDir: "{app}"; Comment: "WeTube Desktop by WFS Project"
Name: "{group}\Uninstall WeTube Desktop"; Filename: "{uninstallexe}"; Comment: "Uninstall WeTube Desktop only"
Name: "{userdesktop}\WeTube Desktop"; Filename: "{app}\wetube.exe"; WorkingDir: "{app}"; Comment: "WeTube Desktop by WFS Project"; Tasks: desktopicon
[Tasks]
Name: "desktopicon"; Description: "Create desktop shortcut"; Flags: unchecked

[Run]
Filename: "{app}\wetube.exe"; WorkingDir: "{app}"; Description: "Launch WeTube Desktop by WFS Project"; Flags: postinstall nowait skipifsilent unchecked

[Code]
const
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{0F9A10D4-4D59-4CB5-9299-A6984FCF4AC0}_is1';
  RuntimeURL = 'https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261111/mpv-dev-x86_64-20261111-git-bcde6b93cc.7z';
  ArchiveSHA = '273c079b11ea5575822f972756f4c9a71149a5c10130353abeb8586738938452';
  DllSHA = '88504ee5560942a955405e99dfb5971368e4cf851321f36565bf2a667271db1b';

{ Reject reparse points in the destination and existing ancestors. }
function GetFileAttributesW(lpFileName: String): LongWord;
  external 'GetFileAttributesW@kernel32.dll stdcall';

function SafePath(const Path: String): Boolean;
var
  Current, Parent: String;
  Attr: LongWord;
begin
  Result := False;
  Current := RemoveBackslashUnlessRoot(ExpandFileName(Path));
  while Current <> '' do begin
    Attr := GetFileAttributesW(Current);
    if (Attr <> $FFFFFFFF) and ((Attr and $400) <> 0) then Exit;
    Parent := ExtractFileDir(Current);
    if (Parent = '') or (CompareText(Current, Parent) = 0) then Break;
    Current := Parent;
  end;
  Result := True;
end;

function NormalizeDir(const Dir: String): String;
begin
  Result := RemoveBackslashUnlessRoot(ExpandFileName(Dir));
end;

function HasDirectoryContents(const Dir: String): Boolean;
var
  Entry: TFindRec;
begin
  Result := False;
  if FindFirst(Dir + '\*', Entry) then begin
    try
      repeat
        if (Entry.Name <> '.') and (Entry.Name <> '..') then begin
          Result := True;
          Break;
        end;
      until not FindNext(Entry);
    finally
      FindClose(Entry);
    end;
  end;
end;

function DestinationError(): String;
var
  Dest, Previous: String;
begin
  Result := '';
  Dest := NormalizeDir(WizardDirValue);
  if not SafePath(Dest) or not SafePath(Dest + '\wetube.exe') or
     not SafePath(Dest + '\libmpv-2.dll') or not SafePath(Dest + '\licenses') or
     not SafePath(Dest + '\licenses\runtime-notice.txt') or
     not SafePath(Dest + '\UPSTREAM-LICENSE.txt') or
     not SafePath(Dest + '\unins000.exe') or not SafePath(Dest + '\unins000.dat') then begin
    Result := 'WeTube cannot install through a junction or symbolic link. Choose an ordinary dedicated folder.';
    Exit;
  end;
  if (CompareText(ExtractFileName(Dest), 'WFS Project') = 0) or
     (CompareText(Dest, ExtractFileDrive(Dest) + '\') = 0) then begin
    Result := 'Select the WeTube Desktop child folder, never the shared WFS Project folder or a drive root.';
    Exit;
  end;
  if RegKeyExists(HKCU, UninstallKey) then begin
    if not RegQueryStringValue(HKCU, UninstallKey, 'InstallLocation', Previous) then begin
      Result := 'An existing WeTube installation has no recorded location. Repair or uninstall it before continuing.';
      Exit;
    end;
    if Previous = '' then begin
      Result := 'An existing WeTube installation has an empty recorded location. Repair or uninstall it first.';
      Exit;
    end;
    if CompareText(Dest, NormalizeDir(Previous)) <> 0 then begin
      Result := 'WeTube is already installed elsewhere. Uninstall that copy before relocating; your separate profile is retained.';
      Exit;
    end;
    Log('WeTube: in-place upgrade of the registered application folder.');
  end else begin
    if (CompareText(ExtractFileName(Dest), 'WeTube Desktop') <> 0) or
       (CompareText(ExtractFileName(ExtractFileDir(Dest)), 'WFS Project') <> 0) then begin
      Result := 'New installations must use a WFS Project\WeTube Desktop child folder.';
      Exit;
    end;
    if DirExists(Dest) and HasDirectoryContents(Dest) then begin
      Result := 'The selected unregistered WeTube folder is not empty. Select an empty WeTube Desktop folder or repair the old installation.';
      Exit;
    end;
    Log('WeTube: fresh installation in a dedicated WFS Project child folder.');
  end;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  Problem: String;
begin
  Result := True;
  if (CurPageID = wpSelectDir) and not WizardSilent then begin
    Problem := DestinationError();
    if Problem <> '' then begin
      MsgBox(Problem, mbError, MB_OK);
      Result := False;
    end;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ArchivePath, RuntimeDir, DllPath, TarPath, InstalledDll: String;
  ExitCode: Integer;
begin
  Result := DestinationError();
  if Result <> '' then begin
    Log('WeTube: destination rejected: ' + Result);
    Exit;
  end;
  ArchivePath := ExpandConstant('{tmp}\wetube-mpv.7z');
  RuntimeDir := ExpandConstant('{tmp}\wetube-runtime');
  DllPath := RuntimeDir + '\libmpv-2.dll';
  TarPath := ExpandConstant('{sys}\tar.exe');
  try
    ForceDirectories(RuntimeDir);
    if FileExists(DllPath) and not DeleteFile(DllPath) then
      RaiseException('Cannot clear temporary runtime file.');
    InstalledDll := ExpandConstant('{app}\libmpv-2.dll');
    { A previously installed pinned DLL can be reused for an in-place upgrade. }
    if RegKeyExists(HKCU, UninstallKey) and FileExists(InstalledDll) then begin
      if CompareText(GetSHA256OfFile(InstalledDll), DllSHA) = 0 then begin
        if FileCopy(InstalledDll, DllPath, True) then begin
          if CompareText(GetSHA256OfFile(DllPath), DllSHA) = 0 then begin
            Log('WeTube: reused verified installed libmpv runtime.');
            Exit;
          end;
        end;
        if FileExists(DllPath) and not DeleteFile(DllPath) then
          RaiseException('Cannot clear temporary runtime file.');
      end;
    end;
    if not FileExists(TarPath) then
      RaiseException('Windows tar.exe is missing. Windows 10 version 1803 or later is required.');
    DownloadTemporaryFile(RuntimeURL, 'wetube-mpv.7z', ArchiveSHA, nil);
    if CompareText(GetSHA256OfFile(ArchivePath), ArchiveSHA) <> 0 then
      RaiseException('Downloaded libmpv archive SHA-256 mismatch.');
    if not Exec(TarPath, '-xf "' + ArchivePath + '" -C "' + RuntimeDir + '" libmpv-2.dll',
      RuntimeDir, SW_HIDE, ewWaitUntilTerminated, ExitCode) then
      RaiseException('Windows could not start tar.exe.');
    if ExitCode <> 0 then
      RaiseException('Windows could not extract the verified libmpv archive. tar exit: ' + IntToStr(ExitCode));
    if not FileExists(DllPath) then
      RaiseException('Verified archive did not contain the required libmpv-2.dll.');
    if CompareText(GetSHA256OfFile(DllPath), DllSHA) <> 0 then
      RaiseException('Extracted libmpv DLL SHA-256 mismatch.');
    Log('WeTube: upstream runtime archive and DLL both verified.');
  except
    Result := 'WeTube runtime installation stopped: ' + GetExceptionMessage;
  end;
end;
