use crate::elevate::{run_or_elevate, ElevatedTask};
use crate::error::{AppError, AppResult};
use crate::paths::sunshine_config_dir;
use crate::sunshine::api::SunshineClient;
use crate::sunshine::apps::sync_rhinelink_apps;
use crate::sunshine::conf::build_recommended_conf;
use crate::sunshine::store_sunshine_password;
use rand::distributions::Alphanumeric;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

/// 严格白名单：仅允许安装 RhineLink 依赖的三个官方软件包
pub const ALLOWED_WINGET_IDS: &[&str] = &[
    "Tailscale.Tailscale",
    "LizardByte.Sunshine",
    "MoonlightGameStreamingProject.Moonlight",
];

pub fn validate_winget_id(winget_id: &str) -> AppResult<&'static str> {
    ALLOWED_WINGET_IDS
        .iter()
        .copied()
        .find(|allowed| *allowed == winget_id)
        .ok_or_else(|| {
            AppError::InvalidInput(format!(
                "拒绝执行未在白名单中的 winget 包 ID: {winget_id}"
            ))
        })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SunshineServiceStatus {
    pub installed: bool,
    pub running: bool,
    pub state_text: String,
}

pub fn query_sunshine_service() -> SunshineServiceStatus {
    let out = Command::new("sc")
        .args(["query", "SunshineService"])
        .output();
    if let Ok(o) = out {
        if o.status.success() {
            let text = String::from_utf8_lossy(&o.stdout).to_string();
            let running = text.contains("RUNNING");
            if running {
                return SunshineServiceStatus {
                    installed: true,
                    running: true,
                    state_text: "系统服务运行中".to_string(),
                };
            }
            if is_sunshine_process_running() {
                return SunshineServiceStatus {
                    installed: true,
                    running: true,
                    state_text: "用户态进程运行中".to_string(),
                };
            }
            return SunshineServiceStatus {
                installed: true,
                running: false,
                state_text: if text.contains("STOPPED") {
                    "系统服务已停止".to_string()
                } else {
                    "状态未知".to_string()
                },
            };
        }
    }

    if is_sunshine_process_running() {
        SunshineServiceStatus {
            installed: true,
            running: true,
            state_text: "便携托管运行中".to_string(),
        }
    } else {
        SunshineServiceStatus {
            installed: false,
            running: false,
            state_text: "未运行（便携版可免管理员直接启动）".to_string(),
        }
    }
}

fn is_sunshine_process_running() -> bool {
    let mut sys = sysinfo::System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    sys.processes()
        .values()
        .any(|p| p.name().to_string_lossy().eq_ignore_ascii_case("sunshine.exe"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SunshineInitSummary {
    pub username: String,
    pub conf_path: String,
    pub firewall_tightened: bool,
    pub synced_apps: Vec<String>,
}

/// 一步完成 Sunshine 初始化（需 UAC 提权写入 Program Files 与防火墙）
pub async fn initialize_sunshine_host(
    sunshine_exe: &Path,
    username: &str,
    adapter_name: &str,
    output_name: &str,
    agent_port: u16,
    allow_lan: bool,
) -> AppResult<SunshineInitSummary> {
    if !sunshine_exe.is_file() {
        return Err(AppError::Sunshine(format!(
            "未找到 Sunshine 可执行文件: {}",
            sunshine_exe.display()
        )));
    }

    // 1. 生成 32 位随机强密码并存入 Windows Credential Manager
    let password: String = rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(32)
        .map(char::from)
        .collect();
    store_sunshine_password(&password)?;

    // 2. 设置 Sunshine 凭据（通过一次性内存命名管道传递给 UAC 子进程，密码不落盘）
    run_or_elevate(&ElevatedTask::SetSunshineCreds {
        sunshine_exe: sunshine_exe.to_string_lossy().to_string(),
        username: username.to_string(),
        password: password.clone(),
    })?;

    let has_service = query_sunshine_service().installed
        && Command::new("sc")
            .args(["query", "SunshineService"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);

    // 3. 写入推荐的 sunshine.conf（系统服务版自动重启服务，便携托管版直接用户态写入免提权）
    let conf_path = sunshine_config_dir(sunshine_exe).join("sunshine.conf");
    let updates = build_recommended_conf(adapter_name, output_name);
    run_or_elevate(&ElevatedTask::WriteSunshineConf {
        conf_path: conf_path.to_string_lossy().to_string(),
        updates,
        restart_service: has_service,
    })?;

    // 4. 收紧防火墙，仅允许 Tailscale CGNAT (100.64.0.0/10)
    let firewall_tightened = run_or_elevate(&ElevatedTask::TightenFirewall {
        allow_lan,
        agent_port,
    })
    .is_ok();

    // 5. 等待 Sunshine API 起来后同步 RL·* 应用
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let client = SunshineClient::new(sunshine_exe, username.to_string(), password)?;
    let exe = std::env::current_exe().unwrap_or_else(|_| Path::new("rhinelink.exe").to_path_buf());
    let synced_apps = match sync_rhinelink_apps(&client, &exe).await {
        Ok(list) => list,
        Err(e) => {
            tracing::warn!("初始化后同步 RL·* 应用失败（稍后可重试）: {e}");
            vec![]
        }
    };

    Ok(SunshineInitSummary {
        username: username.to_string(),
        conf_path: conf_path.to_string_lossy().to_string(),
        firewall_tightened,
        synced_apps,
    })
}

/// 直接调用 winget.exe 安装白名单中的外部依赖，不经过 PowerShell 或 cmd，杜绝命令注入
pub fn launch_winget_install(winget_id: &str) -> AppResult<()> {
    let safe_id = validate_winget_id(winget_id)?;
    #[cfg(windows)]
    {
        Command::new("winget")
            .args([
                "install",
                "--id",
                safe_id,
                "--exact",
                "--accept-source-agreements",
                "--accept-package-agreements",
            ])
            .spawn()
            .map_err(|e| AppError::Other(format!("启动 winget.exe 失败: {e}")))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = safe_id;
        Err(AppError::Other("仅 Windows 支持 winget 安装".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winget_whitelist_blocks_injection() {
        assert_eq!(
            validate_winget_id("Tailscale.Tailscale").unwrap(),
            "Tailscale.Tailscale"
        );
        assert_eq!(
            validate_winget_id("LizardByte.Sunshine").unwrap(),
            "LizardByte.Sunshine"
        );
        assert_eq!(
            validate_winget_id("MoonlightGameStreamingProject.Moonlight").unwrap(),
            "MoonlightGameStreamingProject.Moonlight"
        );

        // 注入与非白名单包 ID 必须全部拒绝
        assert!(validate_winget_id("Tailscale.Tailscale & calc.exe").is_err());
        assert!(validate_winget_id("LizardByte.Sunshine'; Start-Process calc; '").is_err());
        assert!(validate_winget_id("Evil.Package").is_err());
        assert!(validate_winget_id("").is_err());
    }
}
