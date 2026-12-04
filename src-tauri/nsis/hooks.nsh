; RhineLink All-in-One Offline NSIS Installer Hooks
; Automatically installs the bundled offline Tailscale MSI if Tailscale is not yet present.

!macro NSIS_HOOK_POSTINSTALL
  IfFileExists "$PROGRAMFILES64\Tailscale\tailscale.exe" rl_ts_done 0
  IfFileExists "$PROGRAMFILES\Tailscale\tailscale.exe" rl_ts_done 0
  IfFileExists "$INSTDIR\bundled-runtime\installers\tailscale-setup-amd64.msi" 0 rl_ts_done
    DetailPrint "正在离线安装内嵌的 Tailscale 组网客户端..."
    ExecWait 'msiexec.exe /i "$INSTDIR\bundled-runtime\installers\tailscale-setup-amd64.msi" /qb /norestart'
  rl_ts_done:
!macroend
