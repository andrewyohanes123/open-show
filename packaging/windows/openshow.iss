; Inno Setup script: iscc /DVersion=1.2.3 /DSource=<bundle folder> openshow.iss

[Setup]
AppId={{6E1B7E1C-5D0E-4C55-9B0D-0C1E7A5B8F42}
AppName=OpenShow
AppVersion={#Version}
AppPublisherURL=https://github.com/andrewyohanes123/open-show
DefaultDirName={autopf}\OpenShow
DefaultGroupName=OpenShow
DisableProgramGroupPage=yes
; Works without an administrator; the user may still choose all users.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputBaseFilename=OpenShow-{#Version}-windows-x86_64-setup
; Tells Windows at once that .openshow files belong to OpenShow.
ChangesAssociations=yes
SetupIconFile=openshow.ico
UninstallDisplayIcon={app}\bin\OpenShow.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[InstallDelete]
; GStreamer loads whatever is here, so plugins of an older version must go.
Type: filesandordirs; Name: "{app}\lib\gstreamer-1.0"

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Registry]
Root: HKA; Subkey: "Software\Classes\.openshow"; ValueType: string; ValueName: ""; ValueData: "OpenShow.Schedule"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Classes\.openshow\OpenWithProgids"; ValueType: string; ValueName: "OpenShow.Schedule"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Classes\OpenShow.Schedule"; ValueType: string; ValueName: ""; ValueData: "OpenShow schedule"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\OpenShow.Schedule\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\bin\OpenShow.exe,0"
Root: HKA; Subkey: "Software\Classes\OpenShow.Schedule\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\bin\OpenShow.exe"" ""%1"""

[Icons]
Name: "{group}\OpenShow"; Filename: "{app}\bin\OpenShow.exe"
Name: "{autodesktop}\OpenShow"; Filename: "{app}\bin\OpenShow.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\bin\OpenShow.exe"; Description: "{cm:LaunchProgram,OpenShow}"; Flags: nowait postinstall skipifsilent
