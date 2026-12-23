; SPDX-License-Identifier: GPL-3.0-or-later
; Inno Setup script for the Glintova Windows installer.
; Build with scripts\package-installer.ps1 (runs package-windows.ps1 first).
; Requires Inno Setup 6 (ISCC.exe); output: dist\Glintova-Setup-<version>-x64.exe

#ifndef MyAppVersion
  #define MyAppVersion "0.0.0"
#endif
#define MyAppName "Glintova"
#define MyAppExeName "glintova.exe"
#define MyAppPublisher "Glintova"
#define MyAppURL "https://github.com/SmoneX/glintova"

[Setup]
AppId={{8E1B2F5A-4C2D-4A77-9F1E-6C3B7D2A9E41}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=dialog commandline
OutputDir=..\dist
OutputBaseFilename=Glintova-Setup-{#MyAppVersion}-x64
SetupIconFile=..\assets\glintova.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
VersionInfoVersion={#MyAppVersion}.0
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription=Glintova Setup
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#MyAppVersion}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\dist\glintova-win-x64\glintova.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\glintova-win-x64\libmpv-2.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\glintova-win-x64\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\glintova-win-x64\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\glintova-win-x64\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\glintova-win-x64\CONTRIBUTING.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\glintova-win-x64\SECURITY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\glintova-win-x64\assets\logo.png"; DestDir: "{app}\assets"; Flags: ignoreversion
Source: "..\dist\glintova-win-x64\docs\screenshots\*.png"; DestDir: "{app}\docs\screenshots"; Flags: ignoreversion

[Registry]
; "Set as default player" writes HKCU association data at runtime; the uninstaller removes it.
Root: HKCU; Subkey: "Software\Classes\Glintova.Media"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\glintova.exe"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Glintova"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: none; ValueName: "Glintova"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mp4\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mkv\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mov\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.m4v\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.avi\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.webm\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.ts\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.m2ts\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mts\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.flv\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.wmv\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mpg\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mpeg\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.vob\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.ogv\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.3gp\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mxf\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.rmvb\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.rm\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.asf\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.f4v\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mp3\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.flac\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.wav\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.aac\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.m4a\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.ogg\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.oga\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.opus\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.wma\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.ape\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.alac\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.aiff\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.aif\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.dsf\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.dff\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.ac3\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.dts\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mka\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.jpg\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.jpeg\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.jpe\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.jfif\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.png\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.apng\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.gif\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.webp\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.bmp\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.tif\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.tiff\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.tga\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.ico\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.psd\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.qoi\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.avif\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.heic\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.heif\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.jxl\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.pcx\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.ppm\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.pgm\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.pbm\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.pnm\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.sgi\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.dds\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.cr2\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.cr3\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.crw\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.nef\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.nrw\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.nefx\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.arw\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.sr2\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.srf\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.raf\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.orf\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.rw2\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.raw\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.pef\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.srw\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.dng\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.rwl\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.3fr\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.fff\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.iiq\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.x3f\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.erf\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.kdc\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mef\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mos\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "GlintovaQuickPreview"; ValueData: """{app}\{#MyAppExeName}"" --agent"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.mrw\OpenWithProgids"; ValueType: none; ValueName: "Glintova.Media"; Flags: uninsdeletevalue
[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
; Start the forced quick-preview agent right away so Explorer Space works
; without opening Glintova first (also runs on silent install).
Filename: "{app}\{#MyAppExeName}"; Parameters: "--agent"; Flags: nowait runasoriginaluser; StatusMsg: "Starting Glintova quick preview agent..."
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Stop the resident agent before its files are deleted.
Filename: "{app}\{#MyAppExeName}"; Parameters: "--quit-agent"; Flags: runhidden; RunOnceId: "GlintovaQuitQuickPreview"
