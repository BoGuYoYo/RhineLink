use crate::error::{AppError, AppResult};
use std::net::IpAddr;
use std::path::Path;
use std::time::Duration;
use tokio::process::Command;

fn sanitize_taildrop_target(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim().trim_end_matches(':');
    if trimmed.is_empty()
        || trimmed.len() > 253
        || trimmed.starts_with('-')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(AppError::Transfer(format!(
            "非法的 Taildrop 目标设备标识: {raw:?}"
        )));
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Ok(match ip {
            IpAddr::V4(v4) => format!("{v4}:"),
            IpAddr::V6(v6) => format!("[{v6}]:"),
        });
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
    {
        return Err(AppError::Transfer(format!(
            "Taildrop 主机名包含非法字符: {trimmed}"
        )));
    }
    Ok(format!("{trimmed}:"))
}

/// Taildrop 兜底发送文件：`tailscale file cp -- <file> <host>:`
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
    let target = sanitize_taildrop_target(target_host_or_ip)?;

    let mut cmd = Command::new(tailscale_exe);
    cmd.args(["file", "cp", "--"])
        .arg(file_path)
        .arg(&target)
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(Duration::from_secs(300), cmd.output())
        .await
        .map_err(|_| AppError::Transfer("Taildrop 发送超时（>5 分钟）".to_string()))?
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
    cmd.args(["file", "get", "--conflict=rename", "--"])
        .arg(target_dir)
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(Duration::from_secs(120), cmd.output())
        .await
        .map_err(|_| AppError::Transfer("收取 Taildrop 文件超时".to_string()))?
        .map_err(|e| AppError::Transfer(format!("调用 tailscale file get 失败: {e}")))?;

    if !output.status.success() {
        return Err(AppError::Transfer(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}
