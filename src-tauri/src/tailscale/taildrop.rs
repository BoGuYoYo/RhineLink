use crate::error::{AppError, AppResult};
use std::path::Path;
use tokio::process::Command;

/// Taildrop 兜底发送文件：`tailscale file cp <file> <host>:`
pub async fn send_file_via_taildrop(
    tailscale_exe: &Path,
    file_path: &Path,
    target_host_or_ip: &str,
) -> AppResult<String> {
    if !file_path.is_file() {
        return Err(AppError::Transfer(format!(
            "待发送文件不存在: {}",
            file_path.display()
        )));
    }
    let target = if target_host_or_ip.ends_with(':') {
        target_host_or_ip.to_string()
    } else {
        format!("{target_host_or_ip}:")
    };

    let mut cmd = Command::new(tailscale_exe);
    cmd.args(["file", "cp"])
        .arg(file_path)
        .arg(&target);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = cmd
        .output()
        .await
        .map_err(|e| AppError::Transfer(format!("调用 Taildrop 失败: {e}")))?;

    if !output.status.success() {
        return Err(AppError::Transfer(format!(
            "Taildrop 发送失败: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }

    Ok(format!("已通过 Taildrop 发送至 {target}"))
}

/// 在被控端收取待接收的 Taildrop 文件
pub async fn pull_taildrop_files(tailscale_exe: &Path, target_dir: &Path) -> AppResult<String> {
    std::fs::create_dir_all(target_dir)?;
    let mut cmd = Command::new(tailscale_exe);
    cmd.args(["file", "get", "--conflict=rename"]).arg(target_dir);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = cmd
        .output()
        .await
        .map_err(|e| AppError::Transfer(format!("调用 tailscale file get 失败: {e}")))?;

    if !output.status.success() {
        return Err(AppError::Transfer(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}
