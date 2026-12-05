; RhineLink All-in-One Offline NSIS Installer Hooks
; 1. Pre-install / Pre-uninstall: stop bundled portable EasyTier/Sunshine/Moonlight running from $INSTDIR so upgrades/uninstalls do not hit locked files.
; 2. Post-install: only install bundled Tailscale MSI if this installer edition actually includes it (skipped automatically in the Zero-Tailscale EasyTier edition).

!macro RL_STOP_BUNDLED_PROCS
  IfFileExists "$INSTDIR\bundled-runtime\*.*" 0 rl_stop_done
    nsExec::ExecToLog '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -WindowStyle Hidden -Command "Get-CimInstance Win32_Process | Where-Object { $$_.ExecutablePath -and $$_.ExecutablePath.StartsWith(\"$INSTDIR\\bundled-runtime\", [System.StringComparison]::OrdinalIgnoreCase) } | ForEach-Object { Stop-Process -Id $$_.ProcessId -Force -ErrorAction SilentlyContinue }"'
  rl_stop_done:
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro RL_STOP_BUNDLED_PROCS
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro RL_STOP_BUNDLED_PROCS
!macroend

!macro NSIS_HOOK_POSTINSTALL
  IfFileExists "$INSTDIR\bundled-runtime\installers\tailscale-setup-amd64.msi" 0 rl_ts_done
  IfFileExists "$PROGRAMFILES64\Tailscale\tailscale.exe" rl_ts_done 0
  IfFileExists "$PROGRAMFILES64\Tailscale IPN\tailscale.exe" rl_ts_done 0
  IfFileExists "$PROGRAMFILES\Tailscale\tailscale.exe" rl_ts_done 0
    DetailPrint "Installing bundled offline Tailscale client..."
    ExecWait '"$SYSDIR\msiexec.exe" /i "$INSTDIR\bundled-runtime\installers\tailscale-setup-amd64.msi" /qb /norestart' $0
    IntCmp $0 0 rl_ts_done rl_ts_warn rl_ts_check_reboot
  rl_ts_check_reboot:
    IntCmp $0 3010 rl_ts_done rl_ts_warn rl_ts_warn
  rl_ts_warn:
    DetailPrint "Bundled Tailscale MSI exited with code $0; you can install it later inside RhineLink."
  rl_ts_done:
!macroend
