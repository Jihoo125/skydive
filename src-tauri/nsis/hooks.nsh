; Open Skydive NSIS Installer Hooks — Optional Add CLI (skydive.exe) to User PATH
; Delegates PATH updates to skydive.exe (Win32 REG_EXPAND_SZ Registry API + WM_SETTINGCHANGE)
; to avoid NSIS's 1024-byte string truncation limit on long Windows PATH variables.

!macro NSIS_HOOK_POSTINSTALL
  ${If} $UpdateMode <> 1
    ${If} ${Silent}
    ${OrIf} $PassiveMode = 1
      Var /GLOBAL SkydiveAddPathOpt
      ${GetOptions} $InstallerArgs "/ADDTOPATH" $SkydiveAddPathOpt
      ${IfNot} ${Errors}
        nsExec::ExecToLog '"$INSTDIR\skydive.exe" path install --dir "$INSTDIR"'
        Pop $0
      ${EndIf}
    ${Else}
      MessageBox MB_YESNO|MB_ICONQUESTION "Add Open Skydive CLI (skydive.exe) to your Windows PATH?$\r$\n$\r$\nChoose Yes to run 'skydive' directly from PowerShell or Command Prompt." IDNO skydive_skip_add_path
      nsExec::ExecToLog '"$INSTDIR\skydive.exe" path install --dir "$INSTDIR"'
      Pop $0
      skydive_skip_add_path:
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    IfFileExists "$INSTDIR\skydive.exe" 0 skydive_skip_rm_path
    nsExec::ExecToLog '"$INSTDIR\skydive.exe" path uninstall --dir "$INSTDIR"'
    Pop $0
    skydive_skip_rm_path:
  ${EndIf}
!macroend
