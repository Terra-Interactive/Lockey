; Lockey NSIS installer hooks (Tauri v2 `bundle.windows.nsis.installerHooks`).

!macro NSIS_HOOK_PREUNINSTALL
  ; Skip the question for silent uninstalls (e.g. during an update).
  IfSilent lockey_uninstall_go
  MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 \
    "Heads up from Lockey:$\r$\n$\r$\nYour .lockey files will NOT be deleted, but they can't be opened while Lockey is uninstalled.$\r$\nKeep this installer (and your passwords) so you can get back in.$\r$\n$\r$\nUninstall Lockey anyway?" \
    IDYES lockey_uninstall_go
  Abort "Uninstall cancelled. Lockey stays. For now."
  lockey_uninstall_go:
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Entries Lockey may have written itself (Settings > "Set up double-click").
  DeleteRegKey HKCU "Software\Classes\Directory\shell\Lockey"
  ReadRegStr $0 HKCU "Software\Classes\.lockey" ""
  StrCmp $0 "Lockey.Vault" 0 +2
    DeleteRegKey HKCU "Software\Classes\.lockey"
  DeleteRegKey HKCU "Software\Classes\Lockey.Vault"
!macroend
