#ifndef AppVersion
  #error Pass /DAppVersion=X.Y.Z
#endif

[Setup]
AppId={{2DC65CA7-6EEA-41DB-88AB-8BF337B8EABF}
AppName=CodePad
AppVersion={#AppVersion}
AppVerName=CodePad {#AppVersion}
AppPublisher=CodePad
VersionInfoVersion={#AppVersion}
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={autopf}\CodePad
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename=CodePad-{#AppVersion}-windows-x64-setup
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\CodePad.exe
UninstallDisplayName=CodePad
WizardStyle=modern
Compression=lzma2/ultra64
SolidCompression=yes
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "CodePad.exe"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\..\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\CodePad"; Filename: "{app}\CodePad.exe"; AppUserModelID: "CodePad.Launcher"
Name: "{autodesktop}\CodePad"; Filename: "{app}\CodePad.exe"; AppUserModelID: "CodePad.Launcher"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\CodePad.Launcher"; Flags: uninsdeletekey dontcreatekey

[UninstallDelete]
Type: files; Name: "{localappdata}\io.github.hunterbaird.codepad\notification-icon.png"
Type: dirifempty; Name: "{localappdata}\io.github.hunterbaird.codepad"

[Run]
Filename: "{app}\CodePad.exe"; Description: "{cm:LaunchProgram,CodePad}"; Flags: nowait postinstall skipifsilent

