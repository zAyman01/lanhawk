; Lanhawk installer hooks: install, upgrade and remove the helper service.
; The installer runs elevated (perMachine), so the helper's install and
; uninstall commands have the rights they need.

!macro NSIS_HOOK_PREINSTALL
  ; On upgrade, stop and unregister the running helper so its exe can be
  ; replaced. `uninstall` waits for the service to stop; data is kept.
  IfFileExists "$INSTDIR\lanhawk-helper.exe" 0 +2
    ExecWait '"$INSTDIR\lanhawk-helper.exe" uninstall'
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ExecWait '"$INSTDIR\lanhawk-helper.exe" install' $0
  ${If} $0 != 0
    DetailPrint "Warning: Lanhawk Helper setup exited with code $0."
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ExecWait '"$INSTDIR\lanhawk-helper.exe" uninstall'
!macroend
