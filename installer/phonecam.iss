; Builds the Windows installer; run build.ps1, which collects the files first and sets Version.
#define Files "..\target\installer\files"

[Setup]
AppId={{5E0A3F0B-6C0E-4D1C-9A55-2C1B6B1D7C11}
AppName=PhoneCam
AppVersion={#Version}
VersionInfoVersion={#Version}
AppPublisher=PhoneCam contributors
DefaultDirName={autopf}\PhoneCam
DisableProgramGroupPage=yes
DisableDirPage=yes
LicenseFile={#Files}\LICENSE.txt
OutputDir=..\target\installer
OutputBaseFilename=PhoneCam-setup
SetupIconFile=phonecam.ico
UninstallDisplayIcon={app}\phonecam.ico
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
; Windows' camera service and OBS load their parts from places only administrators should change.
PrivilegesRequired=admin
; Asks before closing the app or OBS if they hold a file that has to be replaced.
CloseApplications=yes
RestartApplications=no

[Components]
Name: app; Description: "PhoneCam"; Types: full compact custom; Flags: fixed
Name: obs; Description: "OBS plugin (PhoneCam Live)"; Types: full custom
Name: webcam; Description: "Webcam for Zoom, Teams and browsers (Windows 11)"; Types: full custom; MinVersion: 10.0.22000

[Files]
Source: "{#Files}\phonecam.exe"; DestDir: "{app}"; Components: app
Source: "{#Files}\*.dll"; Excludes: "phonecam_vcam.dll,phonecam-obs.dll"; DestDir: "{app}"; Components: app
Source: "{#Files}\*.txt"; DestDir: "{app}"; Components: app
Source: "phonecam.ico"; DestDir: "{app}"; Components: app
Source: "{#Files}\phonecam-obs.dll"; DestDir: "{commonappdata}\obs-studio\plugins\phonecam-obs\bin\64bit"; Components: obs; Check: Changed('phonecam-obs.dll', '{commonappdata}\obs-studio\plugins\phonecam-obs\bin\64bit')
; The camera service may hold the old one for a while, so it can be replaced at the next start.
Source: "{#Files}\phonecam_vcam.dll"; DestDir: "{app}"; Components: webcam; Flags: restartreplace uninsrestartdelete; Check: Changed('phonecam_vcam.dll', '{app}')

[Registry]
; frames::CLASS in vcam/src/frames.rs
Root: HKLM; Subkey: "Software\Classes\CLSID\{{8C2C13AB-5FC4-4A2F-A70F-5BB7814A096E}"; ValueType: string; ValueData: "PhoneCam webcam"; Components: webcam; Flags: uninsdeletekey
Root: HKLM; Subkey: "Software\Classes\CLSID\{{8C2C13AB-5FC4-4A2F-A70F-5BB7814A096E}\InprocServer32"; ValueType: string; ValueData: "{app}\phonecam_vcam.dll"; Components: webcam
Root: HKLM; Subkey: "Software\Classes\CLSID\{{8C2C13AB-5FC4-4A2F-A70F-5BB7814A096E}\InprocServer32"; ValueType: string; ValueName: "ThreadingModel"; ValueData: "Both"; Components: webcam

[Icons]
Name: "{autoprograms}\PhoneCam"; Filename: "{app}\phonecam.exe"; IconFilename: "{app}\phonecam.ico"

[Run]
Filename: "{app}\phonecam.exe"; Description: "Start PhoneCam"; Flags: postinstall nowait skipifsilent

[Code]
// OBS and the camera service hold their files open, so an update leaves identical ones alone
// and needn't close anything.
function Changed(Name, Folder: String): Boolean;
var
  Installed: String;
begin
  Installed := ExpandConstant(Folder) + '\' + Name;
  Result := True;
  if FileExists(Installed) then begin
    ExtractTemporaryFile(Name);
    Result := GetSHA256OfFile(Installed) <> GetSHA256OfFile(ExpandConstant('{tmp}\') + Name);
  end;
end;
