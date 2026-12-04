use crate::elevate::{run_or_elevate, ElevatedTask};
use crate::error::{AppError, AppResult};
use crate::paths::sunshine_config_dir;
use crate::runtime::ManagedSunshineRunner;
use crate::secrets::system32_exe;
use crate::sunshine::api::SunshineClient;
use crate::sunshine::apps::sync_rhinelink_apps;
use crate::sunshine::conf::build_recommended_conf;
use crate::sunshine::store_sunshine_password;
use rand::distributions::Alphanumeric;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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

pub fn has_windows_sunshine_service() -> bool {
    let mut cmd = Command::new(system32_exe("sc.exe"));
    cmd.args(["query", "SunshineService"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.output().map(|o| o.status.success()).unwrap_or(false)
}

pub fn query_sunshine_service() -> SunshineServiceStatus {
    let mut cmd = Command::new(system32_exe("sc.exe"));
    cmd.args(["query", "SunshineService"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    if let Ok(o) = cmd.output() {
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
            installed: false,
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

/// 一步完成 Sunshine 初始化（同时兼容系统服务版与方案 B 内嵌/托管便携版）
#[allow(clippy::too_many_arguments)]
pub async fn initialize_sunshine_host(
    sunshine_exe: &Path,
    username: &str,
    adapter_name: &str,
    output_name: &str,
    agent_port: u16,
    allow_lan: bool,
    managed_sunshine: Option<&Arc<ManagedSunshineRunner>>,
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

    let exe_owned = sunshine_exe.to_path_buf();
    let user_owned = username.to_string();
    let pass_owned = password.clone();
    let adapter_owned = adapter_name.to_string();
    let output_owned = output_name.to_string();
    let runner_opt = managed_sunshine.cloned();

    // 2-4. 在阻塞线程池中完成 --creds、写入 sunshine.conf、重启服务或拉起便携版与防火墙收紧
    let (conf_path_str, firewall_tightened) = tokio::task::spawn_blocking(move || -> AppResult<(String, bool)> {
        let has_service = has_windows_sunshine_service();

        // 若是便携版且已在运行，先停止旧进程以便干净写入凭据与配置
        if !has_service {
            if let Some(runner) = &runner_opt {
                runner.stop();
            }
        }

        // 设置 Sunshine 凭据（自动绑定 Sunshine 根目录为 CWD，并仅在权限不足时触发 UAC）
        run_or_elevate(&ElevatedTask::SetSunshineCreds {
            sunshine_exe: exe_owned.to_string_lossy().to_string(),
            username: user_owned,
            password: pass_owned,
        })?;

        // 写入推荐的 sunshine.conf
        let conf_path = sunshine_config_dir(&exe_owned).join("sunshine.conf");
        let updates = build_recommended_conf(&adapter_owned, &output_owned);
        run_or_elevate(&ElevatedTask::WriteSunshineConf {
            conf_path: conf_path.to_string_lossy().to_string(),
            updates,
            restart_service: has_service,
        })?;

        // 便携版没有 SunshineService，必须主动以用户态启动以便生成 credentials/cacert.pem 并响应本地 API
        if !has_service {
            if let Some(runner) = &runner_opt {
                runner.start(&exe_owned)?;
            }
        }

        // 收紧防火墙（允许失败降级，不影响用户态便携版初始化）
        let fw_ok = run_or_elevate(&ElevatedTask::TightenFirewall {
            allow_lan,
            agent_port,
        })
        .is_ok();

        Ok((conf_path.to_string_lossy().to_string(), fw_ok))
    })
    .await
    .map_err(|e| AppError::Sunshine(format!("初始化 Sunshine 后台任务异常: {e}")))??;

    // 5. 轮询等待 Sunshine 生成本地证书并拉起 API（最长 10 秒）后同步 RL·* 应用
    let mut synced_apps = Vec::new();
    let exe_self =
        std::env::current_exe().unwrap_or_else(|_| Path::new("rhinelink.exe").to_path_buf());
    let mut ready_client: Option<SunshineClient> = None;

    for _ in 0..20 {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        if let Ok(c) = SunshineClient::new(sunshine_exe, username.to_string(), password.clone()) {
            if c.is_reachable().await {
                ready_client = Some(c);
                break;
            }
        }
    }

    if let Some(client) = ready_client {
        match sync_rhinelink_apps(&client, &exe_self).await {
            Ok(list) => synced_apps = list,
            Err(e) => {
                tracing::warn!("初始化后同步 RL·* 应用失败（稍后可重试）: {e}");
            }
        }
    } else {
        tracing::warn!("等待 Sunshine API 就绪超时，请确认 Sunshine 已启动后再点击同步应用");
    }

    Ok(SunshineInitSummary {
        username: username.to_string(),
        conf_path: conf_path_str,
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
