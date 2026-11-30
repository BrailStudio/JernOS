; Extra steps for the Jern OS Windows installer and uninstaller.
; Tauri runs these macros at the matching moment.

!macro NSIS_HOOK_PREINSTALL
!macroend

!macro NSIS_HOOK_POSTINSTALL
!macroend

!macro NSIS_HOOK_PREUNINSTALL
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; remove "start with Windows" and shortcuts created by the in-app setup wizard
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Jern OS"
  Delete "$DESKTOP\Jern OS.lnk"
  Delete "$SMPROGRAMS\Jern OS.lnk"
!macroend
