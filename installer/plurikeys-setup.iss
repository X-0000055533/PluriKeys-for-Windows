; PluriKeys for Windows — 36-Language Modern Inno Setup Script
; SPDX-License-Identifier: MIT
; Copyright (c) 2026 PluriKeys Project

#define MyAppName "PluriKeys"
#define MyAppVersion "1.3.4"
#define MyAppPublisher "PluriKeys Project"
#define MyAppExeName "plurikeys_settings.exe"
#define TipClsid "{{6D3A8F12-4E7B-4C91-9A2D-1F8B5C3E7A01}"

[Setup]
AppId={{F6C312AB-D704-452A-A3B6-A81E45C70D0A}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={autopf64}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
LicenseFile=mit-license.rtf
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\build
OutputBaseFilename=PluriKeys-Windows-Setup
UninstallDisplayName={#MyAppName}
UninstallDisplayIcon={app}\{#MyAppExeName}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ShowLanguageDialog=yes
UsePreviousLanguage=no

[Languages]
Name: "en_US"; MessagesFile: "compiler:Default.isl,languages\en-US.isl"
Name: "en_GB"; MessagesFile: "compiler:Default.isl,languages\base\EnglishBritish.isl,languages\en-GB.isl"
Name: "zh_Hans"; MessagesFile: "compiler:Default.isl,languages\base\ChineseSimplified.isl,languages\zh-Hans.isl"
Name: "zh_Hant"; MessagesFile: "compiler:Default.isl,languages\base\ChineseTraditional.isl,languages\zh-Hant.isl"
Name: "be_BY"; MessagesFile: "compiler:Default.isl,languages\base\Belarusian.isl,languages\be-BY.isl"
Name: "bg_BG"; MessagesFile: "compiler:Languages\Bulgarian.isl,languages\bg-BG.isl"
Name: "cs_CZ"; MessagesFile: "compiler:Languages\Czech.isl,languages\cs-CZ.isl"
Name: "da_DK"; MessagesFile: "compiler:Languages\Danish.isl,languages\da-DK.isl"
Name: "de_DE"; MessagesFile: "compiler:Languages\German.isl,languages\de-DE.isl"
Name: "de_AT"; MessagesFile: "compiler:Languages\German.isl,languages\de-AT.isl"
Name: "de_CH"; MessagesFile: "compiler:Languages\German.isl,languages\de-CH.isl"
Name: "es_ES"; MessagesFile: "compiler:Languages\Spanish.isl,languages\es-ES.isl"
Name: "es_419"; MessagesFile: "compiler:Languages\Spanish.isl,languages\es-419.isl"
Name: "et_EE"; MessagesFile: "compiler:Default.isl,languages\base\Estonian.isl,languages\et-EE.isl"
Name: "fi_FI"; MessagesFile: "compiler:Languages\Finnish.isl,languages\fi-FI.isl"
Name: "fr_FR"; MessagesFile: "compiler:Languages\French.isl,languages\fr-FR.isl"
Name: "fr_CA"; MessagesFile: "compiler:Languages\French.isl,languages\fr-CA.isl"
Name: "hr_HR"; MessagesFile: "compiler:Default.isl,languages\base\Croatian.isl,languages\hr-HR.isl"
Name: "hu_HU"; MessagesFile: "compiler:Languages\Hungarian.isl,languages\hu-HU.isl"
Name: "is_IS"; MessagesFile: "compiler:Default.isl,languages\base\Icelandic.isl,languages\is-IS.isl"
Name: "it_IT"; MessagesFile: "compiler:Languages\Italian.isl,languages\it-IT.isl"
Name: "lt_LT"; MessagesFile: "compiler:Default.isl,languages\base\Lithuanian.isl,languages\lt-LT.isl"
Name: "lv_LV"; MessagesFile: "compiler:Default.isl,languages\base\Latvian.isl,languages\lv-LV.isl"
Name: "nb_NO"; MessagesFile: "compiler:Languages\Norwegian.isl,languages\nb-NO.isl"
Name: "nl_NL"; MessagesFile: "compiler:Languages\Dutch.isl,languages\nl-NL.isl"
Name: "pl_PL"; MessagesFile: "compiler:Languages\Polish.isl,languages\pl-PL.isl"
Name: "pt_PT"; MessagesFile: "compiler:Languages\Portuguese.isl,languages\pt-PT.isl"
Name: "pt_BR"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl,languages\pt-BR.isl"
Name: "ro_RO"; MessagesFile: "compiler:Default.isl,languages\base\Romanian.isl,languages\ro-RO.isl"
Name: "ru_RU"; MessagesFile: "compiler:Languages\Russian.isl,languages\ru-RU.isl"
Name: "sk_SK"; MessagesFile: "compiler:Languages\Slovak.isl,languages\sk-SK.isl"
Name: "sl_SI"; MessagesFile: "compiler:Languages\Slovenian.isl,languages\sl-SI.isl"
Name: "sr_Cyrl_RS"; MessagesFile: "compiler:Default.isl,languages\base\SerbianCyrillic.isl,languages\sr-Cyrl-RS.isl"
Name: "sr_Latn_RS"; MessagesFile: "compiler:Default.isl,languages\base\SerbianLatin.isl,languages\sr-Latn-RS.isl"
Name: "sv_SE"; MessagesFile: "compiler:Default.isl,languages\base\Swedish.isl,languages\sv-SE.isl"
Name: "uk_UA"; MessagesFile: "compiler:Languages\Ukrainian.isl,languages\uk-UA.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopShortcut}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
; 64-bit TSF TIP DLL, registration helper, Settings Center, and MIT license
Source: "..\build\x64\plurikeys_tip.dll"; DestDir: "{app}"; Flags: ignoreversion restartreplace uninsrestartdelete
Source: "..\build\tsfreg.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\build\plurikeys_settings.exe"; DestDir: "{app}"; Flags: ignoreversion restartreplace uninsrestartdelete
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
; Bundled FiraGO / IBM Plex Sans TC & JP / Frex Sans GB / Noto Sans Math & Symbols fonts (loaded privately in-process)
Source: "..\build\fonts\*"; DestDir: "{app}\fonts"; Flags: ignoreversion recursesubdirs createallsubdirs
; 32-bit TSF TIP DLL for 32-bit Windows applications
Source: "..\build\x86\plurikeys_tip.dll"; DestDir: "{commonpf32}\{#MyAppName}"; Flags: ignoreversion restartreplace uninsrestartdelete

[Registry]
; Shared install root discovery for both 64-bit and 32-bit WOW64 processes (fonts/ & plurikeys_settings.exe)
Root: HKLM64; Subkey: "Software\{#MyAppName}"; ValueType: string; ValueName: "InstallDir"; ValueData: "{app}"; Flags: uninsdeletekey
Root: HKLM32; Subkey: "Software\{#MyAppName}"; ValueType: string; ValueName: "InstallDir"; ValueData: "{app}"; Flags: uninsdeletekey
; 64-bit COM InprocServer32 registration
Root: HKLM64; Subkey: "Software\Classes\CLSID\{#TipClsid}"; ValueType: string; ValueName: ""; ValueData: "{#MyAppName}"; Flags: uninsdeletekey
Root: HKLM64; Subkey: "Software\Classes\CLSID\{#TipClsid}\InprocServer32"; ValueType: string; ValueName: ""; ValueData: "{app}\plurikeys_tip.dll"; Flags: uninsdeletekey
Root: HKLM64; Subkey: "Software\Classes\CLSID\{#TipClsid}\InprocServer32"; ValueType: string; ValueName: "ThreadingModel"; ValueData: "apartment"
; 32-bit COM InprocServer32 registration (WOW6432Node)
Root: HKLM32; Subkey: "Software\Classes\CLSID\{#TipClsid}"; ValueType: string; ValueName: ""; ValueData: "{#MyAppName}"; Flags: uninsdeletekey
Root: HKLM32; Subkey: "Software\Classes\CLSID\{#TipClsid}\InprocServer32"; ValueType: string; ValueName: ""; ValueData: "{commonpf32}\{#MyAppName}\plurikeys_tip.dll"; Flags: uninsdeletekey
Root: HKLM32; Subkey: "Software\Classes\CLSID\{#TipClsid}\InprocServer32"; ValueType: string; ValueName: "ThreadingModel"; ValueData: "apartment"

[Icons]
Name: "{commonprograms}\{cm:SettingsShortcut}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"
Name: "{autodesktop}\{cm:SettingsShortcut}"; Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\tsfreg.exe"; Parameters: "register --profile-only --dll-path ""{app}\plurikeys_tip.dll"" --x86-dll-path ""{commonpf32}\{#MyAppName}\plurikeys_tip.dll"""; StatusMsg: "{cm:RegisteringTip}"; Flags: runhidden waituntilterminated
Filename: "{app}\tsfreg.exe"; Parameters: "enable"; StatusMsg: "{cm:RegisteringTip}"; Flags: runhidden waituntilterminated runasoriginaluser
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchSettings}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[UninstallRun]
Filename: "{app}\tsfreg.exe"; Parameters: "unregister"; RunOnceId: "UnregisterPluriKeysTSF"; StatusMsg: "{cm:UnregisteringTip}"; Flags: runhidden waituntilterminated

[UninstallDelete]
Type: files; Name: "{app}\plurikeys_tip.dll.old*"
Type: files; Name: "{commonpf32}\{#MyAppName}\plurikeys_tip.dll.old*"

[Code]
procedure CleanupOldTipDlls(const Dir: String);
var
  FindRec: TFindRec;
begin
  if FindFirst(Dir + '\plurikeys_tip.dll.old*', FindRec) then
  begin
    try
      repeat
        if (FindRec.Attributes and FILE_ATTRIBUTE_DIRECTORY) = 0 then
          DeleteFile(Dir + '\' + FindRec.Name);
      until not FindNext(FindRec);
    finally
      FindClose(FindRec);
    end;
  end;
end;

procedure StageLockedTipDll(const DllPath: String);
var
  Stamp: String;
  BackupPath: String;
  Attempt: Integer;
begin
  if not FileExists(DllPath) then
    Exit;

  // If the DLL is not locked by any running process, remove it cleanly.
  if DeleteFile(DllPath) then
    Exit;

  // Windows allows renaming a loaded DLL in place. Moving it aside lets the
  // new DLL install immediately so newly launched apps pick it up without a reboot,
  // while scheduling the old copy for automatic deletion on the next restart.
  try
    Stamp := GetDateTimeString('yyyymmddhhnnss', '-', '-');
    BackupPath := DllPath + '.old.' + Stamp;
    Attempt := 0;
    while FileExists(BackupPath) and (Attempt < 100) do
    begin
      Attempt := Attempt + 1;
      BackupPath := DllPath + '.old.' + Stamp + '.' + IntToStr(Attempt);
    end;

    if RenameFile(DllPath, BackupPath) then
      RestartReplace(BackupPath, '');
  except
    // Fall back gracefully to Inno Setup's built-in restartreplace flag.
  end;
end;

procedure CloseRunningSettingsWindow;
var
  Wnd: HWND;
  Attempt: Integer;
begin
  Wnd := FindWindowByClassName('PluriKeysSettingsWindow');
  if Wnd = 0 then
    Exit;

  PostMessage(Wnd, $0010, 0, 0); // WM_CLOSE
  Attempt := 0;
  while (FindWindowByClassName('PluriKeysSettingsWindow') <> 0) and (Attempt < 20) do
  begin
    Sleep(100);
    Attempt := Attempt + 1;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  AppDir: String;
  AppDir32: String;
begin
  if CurStep = ssInstall then
  begin
    CloseRunningSettingsWindow;
    AppDir := ExpandConstant('{app}');
    AppDir32 := ExpandConstant('{commonpf32}\{#MyAppName}');
    CleanupOldTipDlls(AppDir);
    CleanupOldTipDlls(AppDir32);
    StageLockedTipDll(AppDir + '\plurikeys_tip.dll');
    StageLockedTipDll(AppDir32 + '\plurikeys_tip.dll');
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    CloseRunningSettingsWindow;
end;
