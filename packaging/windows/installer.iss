; Compile with: ISCC /DVersion=x.y.z packaging\windows\installer.iss
[Setup]
AppId={{6F1B0B2E-6D0C-4E55-9B8A-3C3C7D0F5A21}
AppName=Shenava Dictation
AppVersion={#Version}
AppPublisherURL=https://github.com/MohammadMD1383/shenava-dict
DefaultDirName={autopf}\ShenavaDict
DefaultGroupName=Shenava Dictation
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile=..\..\LICENSE
OutputDir=..\..\dist
OutputBaseFilename=shenava-dict-{#Version}-windows-x86_64-setup
Compression=lzma2
SolidCompression=yes

[Files]
Source: "..\..\target\release\shenava-dict.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\target\release\shenava-dict-gui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"

[Tasks]
Name: "autostart"; Description: "Start dictation when I sign in"

[Icons]
Name: "{group}\Shenava Dictation Settings"; Filename: "{app}\shenava-dict-gui.exe"
Name: "{group}\Start dictation"; Filename: "{app}\shenava-dict.exe"; Parameters: "daemon"; Flags: runminimized
Name: "{userstartup}\Shenava Dictation"; Filename: "{app}\shenava-dict.exe"; Parameters: "daemon"; Flags: runminimized; Tasks: autostart

[Run]
Filename: "{app}\shenava-dict.exe"; Parameters: "setup"; Description: "Download the speech model (about 36 MB)"; Flags: postinstall skipifsilent
