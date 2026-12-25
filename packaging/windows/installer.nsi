; Open Skydive — Pure-Rust Windows x64 NSIS Installer (GUI + skydive CLI + Optional PATH)
; Invoked via: makensis /DVERSION=0.7.9 /DOUTFILE=release-win\Open-Skydive_0.7.9_x64-setup.exe packaging\windows\installer.nsi

Unicode true
!include "MUI2.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !define VERSION "0.7.9"
!endif
!ifndef OUTFILE
  !define OUTFILE "Open-Skydive_${VERSION}_x64-setup.exe"
!endif

Name "Open Skydive ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\Open Skydive"
InstallDirRegKey HKCU "Software\Open Skydive" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!define MUI_ICON "..\..\icons\icon.ico"
!define MUI_UNICON "..\..\icons\icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\open-skydive.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch Open Skydive"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\..\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Open Skydive Desktop GUI & CLI (Required)" SecCore
  SectionIn RO
  SetOutPath "$INSTDIR"

  File "..\..\target\release\open-skydive.exe"
  File "..\..\target\release\skydive.exe"
  File "..\..\icons\icon.ico"
  File "..\..\LICENSE"

  WriteRegStr HKCU "Software\Open Skydive" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenSkydive" "DisplayName" "Open Skydive"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenSkydive" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenSkydive" "Publisher" "Open Skydive Contributors"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenSkydive" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenSkydive" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenSkydive" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenSkydive" "NoRepair" 1

  CreateDirectory "$SMPROGRAMS\Open Skydive"
  CreateShortCut "$SMPROGRAMS\Open Skydive\Open Skydive.lnk" "$INSTDIR\open-skydive.exe" "" "$INSTDIR\icon.ico"
  CreateShortCut "$SMPROGRAMS\Open Skydive\Uninstall Open Skydive.lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\icon.ico"

  WriteUninstaller "$INSTDIR\Uninstall.exe"
SectionEnd

Section "Add skydive CLI to User PATH" SecPath
  ; Delegates PATH registration to skydive.exe (Win32 REG_EXPAND_SZ + WM_SETTINGCHANGE)
  ; to avoid NSIS's 1024-byte string truncation limit on long Windows PATH variables.
  nsExec::ExecToLog '"$INSTDIR\skydive.exe" path install --dir "$INSTDIR"'
  Pop $0
SectionEnd

Section "Desktop Shortcut" SecDesktop
  CreateShortCut "$DESKTOP\Open Skydive.lnk" "$INSTDIR\open-skydive.exe" "" "$INSTDIR\icon.ico"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "Installs the pure-Rust Open Skydive desktop GUI (open-skydive.exe) and terminal CLI (skydive.exe)."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecPath} "Adds the install folder to your User PATH so you can run 'skydive' from PowerShell or Command Prompt."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Places a launch shortcut for Open Skydive on your Desktop."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  IfFileExists "$INSTDIR\skydive.exe" 0 skip_rm_path
    nsExec::ExecToLog '"$INSTDIR\skydive.exe" path uninstall --dir "$INSTDIR"'
    Pop $0
  skip_rm_path:

  Delete "$DESKTOP\Open Skydive.lnk"
  Delete "$SMPROGRAMS\Open Skydive\Open Skydive.lnk"
  Delete "$SMPROGRAMS\Open Skydive\Uninstall Open Skydive.lnk"
  RMDir "$SMPROGRAMS\Open Skydive"

  Delete "$INSTDIR\open-skydive.exe"
  Delete "$INSTDIR\skydive.exe"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenSkydive"
  DeleteRegKey HKCU "Software\Open Skydive"
SectionEnd
