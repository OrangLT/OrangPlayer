; made by build.sh with /DVersion=1.2.3 /DStage=<folder with everything>
#define Exe "orangplayer.exe"
#define Url "https://github.com/OrangLT/OrangPlayer"

[Setup]
; never change it, updates find the old version by this
AppId={{6E0C2C55-7A0B-4C2F-9E35-0B7C1A3F2D41}
AppName=OrangPlayer
AppVersion={#Version}
AppVerName=OrangPlayer {#Version}
AppPublisher=OrangLT
AppPublisherURL={#Url}
AppSupportURL={#Url}/issues
AppUpdatesURL={#Url}/releases
VersionInfoVersion={#Copy(Version, 1, Pos("-", Version + "-") - 1)}
DefaultDirName={autopf}\OrangPlayer
DisableDirPage=auto
DisableProgramGroupPage=yes
DisableReadyPage=yes
; asks just me or everyone, only everyone needs an admin
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputBaseFilename=OrangPlayer-{#Version}-setup
SetupIconFile=orangplayer.ico
UninstallDisplayIcon={app}\{#Exe}
UninstallDisplayName=OrangPlayer
WizardStyle=modern dynamic
WizardImageFile=wizard.png
WizardSmallImageFile=wizard-small.png
; without these a dark windows gets the pictures of inno setup
WizardImageFileDynamicDark=wizard.png
WizardSmallImageFileDynamicDark=wizard-small.png
DisableWelcomePage=no
ShowLanguageDialog=no
Compression=lzma2/ultra64
SolidCompression=yes
LZMAUseSeparateProcess=yes
CloseApplications=force
RestartApplications=no
ChangesAssociations=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "lt"; MessagesFile: "Lithuanian.isl"

[CustomMessages]
en.FileTypes=Offer OrangPlayer as an app for music and video files
lt.FileTypes=Siūlyti OrangPlayer muzikos ir vaizdo failams atidaryti
en.FileGroup=File types:
lt.FileGroup=Failų tipai:
en.About=Music and video from your files, YouTube, SoundCloud and Spotify
lt.About=Muzika ir vaizdo įrašai iš jūsų failų, YouTube, SoundCloud ir Spotify
en.AudioFile=Music
lt.AudioFile=Muzika
en.VideoFile=Video
lt.VideoFile=Vaizdo įrašas
en.ListFile=Playlist
lt.ListFile=Grojaraštis
en.RemoveData=Also delete your library, playlists, likes, settings and logins?%n%nMusic and downloads stay in either case.
lt.RemoveData=Ar ištrinti ir jūsų biblioteką, grojaraščius, pamėgtas dainas, nustatymus ir prisijungimus?%n%nMuzika ir atsisiuntimai bet kuriuo atveju liks.

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: filetypes; Description: "{cm:FileTypes}"; GroupDescription: "{cm:FileGroup}"

[InstallDelete]
; files older versions left behind
Type: files; Name: "{app}\Qt6*.dll"
Type: files; Name: "{app}\qt.conf"
Type: files; Name: "{app}\libc++.dll"
Type: files; Name: "{app}\libunwind.dll"
Type: files; Name: "{app}\libwinpthread-1.dll"
Type: files; Name: "{app}\libomp.dll"
Type: files; Name: "{app}\orangplayer.ico"
Type: files; Name: "{app}\yt-dlp.exe"
Type: filesandordirs; Name: "{app}\yt-dlp"
Type: filesandordirs; Name: "{app}\plugins"
Type: filesandordirs; Name: "{app}\qml"
Type: filesandordirs; Name: "{app}\skins"
; older versions had their own start menu folder
Type: files; Name: "{autoprograms}\OrangPlayer\OrangPlayer.lnk"
Type: dirifempty; Name: "{autoprograms}\OrangPlayer"

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\OrangPlayer"; Filename: "{app}\{#Exe}"; AppUserModelID: "OrangLT.OrangPlayer"
Name: "{autodesktop}\OrangPlayer"; Filename: "{app}\{#Exe}"; AppUserModelID: "OrangLT.OrangPlayer"; Tasks: desktopicon

[Registry]
; listen together links from the join page
Root: HKA; Subkey: "Software\Classes\orangplayer"; ValueType: string; ValueData: "URL:OrangPlayer"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\orangplayer"; ValueName: "URL Protocol"; ValueType: string; ValueData: ""
Root: HKA; Subkey: "Software\Classes\orangplayer\DefaultIcon"; ValueType: string; ValueData: "{app}\{#Exe},0"
Root: HKA; Subkey: "Software\Classes\orangplayer\shell\open\command"; ValueType: string; ValueData: """{app}\{#Exe}"" ""%1"""

; only the user can pick the default app, this adds us to the list
Root: HKA; Subkey: "Software\Classes\Applications\{#Exe}"; ValueName: "FriendlyAppName"; ValueType: string; ValueData: "OrangPlayer"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\{#Exe}\shell\open\command"; ValueType: string; ValueData: """{app}\{#Exe}"" ""%1"""
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueName: "OrangPlayer"; ValueType: string; ValueData: "Software\OrangLT\OrangPlayer\Capabilities"; Flags: uninsdeletevalue; Tasks: filetypes
Root: HKA; Subkey: "Software\OrangLT"; Flags: uninsdeletekeyifempty; Tasks: filetypes
Root: HKA; Subkey: "Software\OrangLT\OrangPlayer"; Flags: uninsdeletekey; Tasks: filetypes
Root: HKA; Subkey: "Software\OrangLT\OrangPlayer\Capabilities"; ValueName: "ApplicationName"; ValueType: string; ValueData: "OrangPlayer"; Tasks: filetypes
Root: HKA; Subkey: "Software\OrangLT\OrangPlayer\Capabilities"; ValueName: "ApplicationDescription"; ValueType: string; ValueData: "{cm:About}"; Tasks: filetypes
Root: HKA; Subkey: "Software\OrangLT\OrangPlayer\Capabilities\URLAssociations"; ValueName: "orangplayer"; ValueType: string; ValueData: "orangplayer"; Tasks: filetypes

; the lines for each file type are written by build.sh
#include FileTypes

[Run]
Filename: "{app}\{#Exe}"; Description: "{cm:LaunchProgram,OrangPlayer}"; Flags: nowait postinstall skipifsilent
; a silent update opens it again when it was open
Filename: "{app}\{#Exe}"; Flags: nowait runasoriginaluser skipifnotsilent; Check: WasRunning

[Code]
var
  Running: Boolean;

function WaitNamedPipe(Name: String; Timeout: DWORD): BOOL;
  external 'WaitNamedPipeW@kernel32.dll stdcall';

// the player listens on this pipe while it runs
function PlayerOpen: Boolean;
begin
  Result := WaitNamedPipe('\\.\pipe\orangplayer-' + GetEnv('USERNAME'), 1);
end;

// asks it to close first, so it saves
procedure ClosePlayer;
var
  Code, I: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/im {#Exe}', '', SW_HIDE, ewWaitUntilTerminated, Code);
  for I := 1 to 50 do
    if PlayerOpen then
      Sleep(100);
  // its helpers need a moment to end too
  Sleep(1000);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im {#Exe}', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Running := PlayerOpen;
  if Running then
    ClosePlayer;
  Result := '';
end;

function WasRunning: Boolean;
begin
  Result := Running;
end;

function InitializeUninstall: Boolean;
begin
  if PlayerOpen then
    ClosePlayer;
  Result := True;
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if (Step <> usPostUninstall) or UninstallSilent then
    Exit;
  if MsgBox(CustomMessage('RemoveData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
  begin
    DelTree(ExpandConstant('{localappdata}\orangplayer'), True, True, True);
    DelTree(ExpandConstant('{localappdata}\cache\orangplayer'), True, True, True);
    RemoveDir(ExpandConstant('{localappdata}\cache'));
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\orangplayer');
  end;
end;
