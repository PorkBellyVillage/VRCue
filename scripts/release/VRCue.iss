[Setup]
AppId=app.vrcue.desktop
AppName=VRCue
AppVersion={#AppVer}
AppPublisher=PorkBellyVillage
AppPublisherURL=https://github.com/PorkBellyVillage/VRCue
VersionInfoVersion={#AppVer}.0
SetupIconFile=..\..\apps\desktop\src-tauri\icons\icon.ico
UninstallDisplayIcon={app}\VRCue.exe
UninstallDisplayName=VRCue
DefaultDirName={localappdata}\Programs\VRCue
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
WizardStyle=modern
DisableDirPage=auto
DisableProgramGroupPage=yes
AllowRootDirectory=no
AllowNetworkDrive=no
DirExistsWarning=no
UsePreviousAppDir=yes
UsePreviousTasks=yes
CloseApplications=no
Compression=lzma2/fast
SolidCompression=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "zh"; MessagesFile: "{#Chinese}"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{userprograms}\VRCue"; Filename: "{app}\VRCue.exe"; WorkingDir: "{app}"
Name: "{userdesktop}\VRCue"; Filename: "{app}\VRCue.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\VRCue.exe"; WorkingDir: "{app}"; Description: "{cm:LaunchProgram,VRCue}"; Flags: nowait postinstall skipifsilent

[Messages]
zh.ConfirmUninstall=确认卸载 VRCue 吗？%n%n如果已接入 VRChat，请先退出 VRChat，并在 VRCue 的「设置 → VRChat 接入」中点击「还原原版」。
en.ConfirmUninstall=Uninstall VRCue?%n%nIf you connected VRCue to VRChat, close VRChat and select Settings → VRChat integration → Restore original in VRCue first.

[CustomMessages]
zh.FolderInUse=请选择空文件夹或原来的 VRCue 目录。
en.FolderInUse=Select an empty folder or an existing VRCue folder.
zh.AppBusy=请先退出 VRChat，从系统托盘退出 VRCue，并等待后台服务停止后重试。
en.AppBusy=Close VRChat, quit VRCue from the system tray and wait for its background service to stop before trying again.
zh.DataQuestion=要保留 VRCue 的设置和缓存吗？
en.DataQuestion=Keep your VRCue settings and cache?
zh.DataInfo=安装目录为 %1%n%n两种方式都会保留 Exports 文件夹和安装目录外的缓存。
en.DataInfo=VRCue is installed in %1%n%nBoth options keep the Exports folder and caches outside the installation folder.
zh.Keep=保留数据（推荐）%n重新安装到此目录后可继续使用原有设置和缓存。
en.Keep=Keep my data (recommended)%nReinstall in this folder to reuse your settings and cache.
zh.Delete=删除数据…%n清除设置、登录信息、缓存视频、运行数据和日志。
en.Delete=Delete my data…%nRemove settings, sign-in data, cached videos, runtime files and logs.
zh.ConfirmDelete=确定永久删除以下文件夹中的所有内容吗？%n%n%1%n%n此操作无法撤销。
en.ConfirmDelete=Permanently delete all contents of the following folders?%n%n%1%n%nThis cannot be undone.
zh.Remaining=部分文件受保护、正在使用或包含链接，已保留在 %1。
en.Remaining=Some files were protected, in use or linked and were left in %1.

[Code]
var
  DeleteData: Boolean;
  DataDirs: TArrayOfString;

function OpenExisting(Name: String; Access, Share, Security, Disposition, Flags, Template: DWORD): THandle;
  external 'CreateFileW@kernel32.dll stdcall';
function CloseFileHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';
function Attributes(Name: String): DWORD;
  external 'GetFileAttributesW@kernel32.dll stdcall';

function Busy(const Name: String): Boolean;
var
  Handle: THandle;
begin
  Result := False;
  if not FileExists(Name) then Exit;
  { Open for writing without changing the file. A running image denies write access. }
  Handle := OpenExisting(Name, $40000000, 7, 0, 3, 0, 0);
  Result := Handle = $FFFFFFFF;
  if not Result then CloseFileHandle(Handle);
end;

function AppBusy: Boolean;
begin
  Result := Busy(ExpandConstant('{app}\VRCue.exe')) or
    Busy(ExpandConstant('{app}\Tools\VRCueHost.exe')) or
    Busy(ExpandConstant('{app}\Tools\VRCueBridge.exe')) or
    Busy(ExpandConstant('{app}\Tools\VRCueBrowser.exe')) or
    Busy(ExpandConstant('{app}\Tools\yt-dlp.exe')) or
    Busy(ExpandConstant('{app}\Tools\deno.exe'));
end;

function IsLink(const Name: String): Boolean;
var
  Attr: DWORD;
begin
  Attr := Attributes(Name);
  Result := (Attr <> $FFFFFFFF) and ((Attr and $400) <> 0);
end;

function DirIsEmpty(const Dir: String): Boolean;
var
  Entry: TFindRec;
begin
  Result := True;
  if FindFirst(AddBackslash(Dir) + '*', Entry) then begin
    try
      repeat
        if (Entry.Name <> '.') and (Entry.Name <> '..') then begin
          Result := False;
          Exit;
        end;
      until not FindNext(Entry);
    finally
      FindClose(Entry);
    end;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Dir: String;
begin
  Dir := AddBackslash(ExpandConstant('{app}'));
  Result := CustomMessage('FolderInUse');
  if IsLink(RemoveBackslashUnlessRoot(Dir)) or IsLink(Dir + 'Tools') or
    IsLink(Dir + 'Extensions') or IsLink(Dir + 'Extensions\YouTube') or
    IsLink(Dir + 'Licenses') then Exit;
  { Only adopt a portable copy or the data left by an earlier uninstall. }
  if DirExists(Dir) and not DirIsEmpty(Dir) and
    not (FileExists(Dir + 'VRCue.exe') and FileExists(Dir + 'Tools\VRCueHost.exe')) and
    not FileExists(Dir + 'Data\VRCue.sqlite3') and
    not FileExists(Dir + '.vrcue-data') then Exit;
  Result := '';
  if AppBusy then Result := CustomMessage('AppBusy');
end;

function InitializeUninstall: Boolean;
var
  Choice, I: Integer;
  Paths: String;
begin
  Result := False;
  if AppBusy then begin
    SuppressibleMsgBox(CustomMessage('AppBusy'), mbError, MB_OK, IDOK);
    Exit;
  end;
  DataDirs := ['Data', 'Cache', 'Runtime', 'Logs'];
  DeleteData := False;
  if not UninstallSilent then begin
    Choice := TaskDialogMsgBox(CustomMessage('DataQuestion'),
      FmtMessage(CustomMessage('DataInfo'), [ExpandConstant('{app}')]),
      mbConfirmation, MB_YESNOCANCEL, [CustomMessage('Keep'), CustomMessage('Delete')], 0);
    if Choice = IDCANCEL then Exit;
    if Choice = IDNO then begin
      Paths := '';
      for I := 0 to GetArrayLength(DataDirs) - 1 do begin
        if I > 0 then Paths := Paths + #13#10;
        Paths := Paths + ExpandConstant('{app}\') + DataDirs[I];
      end;
      if MsgBox(FmtMessage(CustomMessage('ConfirmDelete'), [Paths]),
        mbConfirmation, MB_YESNO or MB_DEFBUTTON2) <> IDYES then Exit;
      DeleteData := True;
    end;
  end;
  Result := True;
end;

{ Never follow a cache junction or remove an external/custom cache root. }
procedure RemoveDataTree(const Dir: String);
var
  Entry: TFindRec;
  Item: String;
begin
  if IsLink(Dir) or not DirExists(Dir) then Exit;
  if FindFirst(AddBackslash(Dir) + '*', Entry) then begin
    try
      repeat
        if (Entry.Name <> '.') and (Entry.Name <> '..') and ((Entry.Attributes and $400) = 0) then begin
          Item := AddBackslash(Dir) + Entry.Name;
          if (Entry.Attributes and FILE_ATTRIBUTE_DIRECTORY) <> 0 then
            RemoveDataTree(Item)
          else
            DeleteFile(Item);
        end;
      until not FindNext(Entry);
    finally
      FindClose(Entry);
    end;
  end;
  RemoveDir(Dir);
end;

procedure RemoveRegistration(const Key, Name, Expected: String);
var
  Value: String;
begin
  if RegQueryStringValue(HKCU, Key, Name, Value) and (CompareText(Value, Expected) = 0) then begin
    RegDeleteValue(HKCU, Key, Name);
    if Name = '' then RegDeleteKeyIfEmpty(HKCU, Key);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  I: Integer;
  Dir, Manifest, Marker: String;
  Remaining: Boolean;
begin
  if CurUninstallStep <> usPostUninstall then Exit;
  Manifest := ExpandConstant('{app}\Data\BrowserHost.json');
  RemoveRegistration('Software\Google\Chrome\NativeMessagingHosts\com.vrcue.youtube', '', Manifest);
  RemoveRegistration('Software\Microsoft\Edge\NativeMessagingHosts\com.vrcue.youtube', '', Manifest);
  RemoveRegistration('Software\Microsoft\Windows\CurrentVersion\Run', 'VRCue',
    ExpandConstant('"{app}\VRCue.exe" --tray'));
  if IsLink(ExpandConstant('{app}')) then Exit;
  Marker := ExpandConstant('{app}\.vrcue-data');
  Remaining := False;
  for I := 0 to GetArrayLength(DataDirs) - 1 do begin
    Dir := ExpandConstant('{app}\') + DataDirs[I];
    if DeleteData then RemoveDataTree(Dir);
    if DirExists(Dir) then Remaining := True;
  end;
  if Remaining and DeleteData then
    MsgBox(FmtMessage(CustomMessage('Remaining'), [ExpandConstant('{app}')]), mbInformation, MB_OK);
  { A partial profile may have no database yet. Allow reinstalls in this directory. }
  Dir := ExpandConstant('{app}\Exports');
  if DeleteData and not IsLink(Dir) then RemoveDir(Dir); { empty only }
  if Remaining or DirExists(Dir) then begin
    if not FileExists(Marker) and not IsLink(Marker) then
      SaveStringToFile(Marker, 'VRCue', False);
  end else begin
    if FileExists(Marker) and not IsLink(Marker) then DeleteFile(Marker);
    if DeleteData then RemoveDir(ExpandConstant('{app}'));
  end;
end;
