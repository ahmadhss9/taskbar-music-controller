#define AppVersion "0.1.0"
#define Exe "taskbar-music.exe"

[Setup]
AppId={{11623B75-80F3-44DE-8C66-8493448015D4}
AppName=Taskbar Music
AppVersion={#AppVersion}
AppPublisher=Taskbar Music
AppPublisherURL=https://github.com/ahmadhss9/taskbar-music-controller
DefaultDirName={localappdata}\Programs\Taskbar Music
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0.17763
SetupIconFile=..\assets\taskbar-music.ico
UninstallDisplayIcon={app}\{#Exe}
OutputDir=..\dist
OutputBaseFilename=TaskbarMusic-Setup-{#AppVersion}-x64
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "autostart"; Description: "Start Taskbar Music when I sign in"; GroupDescription: "Startup"

[Files]
Source: "..\target\x86_64-pc-windows-msvc\release\{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Taskbar Music Settings"; Filename: "{app}\{#Exe}"; Parameters: "--settings"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "TaskbarMusic"; ValueData: """{app}\{#Exe}"" --startup"; Tasks: autostart; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "TaskbarMusic"; Tasks: not autostart; Flags: deletevalue uninsdeletevalue

[Run]
Filename: "{app}\{#Exe}"; Parameters: "--startup"; Flags: nowait

[UninstallDelete]
Type: files; Name: "{localappdata}\TaskbarMusic\settings.json"
Type: files; Name: "{localappdata}\TaskbarMusic\settings.tmp"
Type: dirifempty; Name: "{localappdata}\TaskbarMusic"

[Code]
const
  WidgetMutex = 'TaskbarMusic.11623B75-80F3-44DE-8C66-8493448015D4';

function CloseWidget(): Boolean;
var
  ResultCode, Attempt: Integer;
  ExePath: String;
begin
  ExePath := ExpandConstant('{app}\{#Exe}');
  if CheckForMutexes(WidgetMutex) and FileExists(ExePath) then
  begin
    Exec(ExePath, '--exit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    for Attempt := 1 to 25 do
    begin
      if not CheckForMutexes(WidgetMutex) then
        Break;
      Sleep(100);
    end;
  end;
  Result := not CheckForMutexes(WidgetMutex);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not CloseWidget() then
    Result := 'Exit Taskbar Music from the widget menu or close its portable copy before continuing.';
end;

function InitializeUninstall(): Boolean;
begin
  Result := CloseWidget();
  if not Result then
    MsgBox('Exit Taskbar Music from the widget menu before uninstalling.', mbInformation, MB_OK);
end;

procedure InitializeWizard();
begin
  if RegKeyExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{11623B75-80F3-44DE-8C66-8493448015D4}_is1') then
  begin
    if RegValueExists(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'TaskbarMusic') then
      WizardSelectTasks('autostart')
    else
      WizardSelectTasks('!autostart');
  end;
end;
