; Inno Setup 6.7 or newer. package.ps1 supplies version and build paths.
[Setup]
AppId=Audnext.Desktop
AppName=Audnext Desktop
AppVersion={#AppVersion}
AppVerName=Audnext Desktop {#AppVersion}
AppPublisher=Audnext
AppPublisherURL=https://github.com/hicocos/Audnext-Desktop
AppUpdatesURL=https://github.com/hicocos/Audnext-Desktop/releases/latest
VersionInfoVersion={#FileVersion}
VersionInfoProductName=Audnext Desktop
VersionInfoDescription=Audnext Desktop 安装程序
DefaultDirName={localappdata}\Programs\Audnext
DisableDirPage=auto
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
WizardStyle=modern
SetupIconFile=Audnext.ico
UninstallDisplayIcon={app}\Audnext.exe
OutputDir={#BuildDir}\packages
OutputBaseFilename=Audnext-Desktop-{#AppVersion}-Windows-x64-Setup
Compression=lzma2
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
ChangesAssociations=no

[Languages]
Name: "zhcn"; MessagesFile: "{#BuildDir}\installer\ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; Flags: unchecked

[Files]
Source: "{#BuildDir}\installer\portable\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[INI]
Filename: "{app}\Audnext.install"; Section: "Audnext"; Key: "Version"; String: "{#AppVersion}"

[UninstallDelete]
Type: files; Name: "{app}\Audnext.install"

[Icons]
Name: "{userprograms}\Audnext"; Filename: "{app}\Audnext.exe"; WorkingDir: "{app}"
Name: "{userdesktop}\Audnext"; Filename: "{app}\Audnext.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\Audnext.exe"; WorkingDir: "{app}"; Description: "启动 Audnext"; Flags: postinstall nowait skipifsilent
Filename: "{app}\Audnext.exe"; WorkingDir: "{app}"; Flags: nowait; Check: RestartAfterUpdate
Filename: "https://developer.microsoft.com/microsoft-edge/webview2/"; Description: "使用极验登录时需要 WebView2，打开微软下载页"; Flags: shellexec postinstall nowait unchecked skipifsilent; Check: NeedsWebView

[Code]
function RestartAfterUpdate: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:AUDNEXTUPDATE|0}') = '1');
end;

function HasWebView(Root: Integer): Boolean;
var
  Version: String;
begin
  Result := RegQueryStringValue(Root,
    'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
    'pv', Version) and (Version <> '') and (Version <> '0.0.0.0');
end;

function NeedsWebView: Boolean;
begin
  Result := not (HasWebView(HKLM32) or HasWebView(HKCU));
end;

// Only wait for the process that initiated this upgrade. Never force it to
// terminate while it is saving playback state or closing the site session.
function OpenProcess(Access, Inherit, ProcessId: Cardinal): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Time: Cardinal): Cardinal;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Integer;
  external 'CloseHandle@kernel32.dll stdcall';

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Installed, Candidate: Int64;
  ProcessId: Integer;
  Handle: THandle;
begin
  Result := '';
  ProcessId := StrToIntDef(ExpandConstant('{param:AUDNEXTWAIT|0}'), 0);
  if ProcessId > 0 then begin
    Handle := OpenProcess($00100000, 0, ProcessId);
    if Handle <> 0 then begin
      if WaitForSingleObject(Handle, 30000) <> 0 then
        Result := 'Audnext 仍在关闭，请等待退出后重试。';
      CloseHandle(Handle);
      if Result <> '' then exit;
    end;
  end;
  if GetPackedVersion(ExpandConstant('{app}\Audnext.exe'), Installed) and
     StrToVersion('{#FileVersion}', Candidate) and
     (ComparePackedVersion(Installed, Candidate) > 0) then
    Result := '已经安装了更高版本的 Audnext。请从正式发布页下载最新安装程序。';
end;
