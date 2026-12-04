use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "task", rename_all = "snake_case")]
pub enum ElevatedTask {
    /// 写入 sunshine.conf 键值并重启 SunshineService
    WriteSunshineConf {
        conf_path: String,
        updates: BTreeMap<String, String>,
        restart_service: bool,
    },
    /// 收紧防火墙规则，仅允许 Tailscale CGNAT (100.64.0.0/10) 和可选 LAN 访问 Sunshine/Agent 端口
    TightenFirewall {
        allow_lan: bool,
        agent_port: u16,
    },
    /// 启动或重启 SunshineService
    RestartSunshineService,
    /// 设置 Sunshine 凭据（注意：Debug 实现已脱敏，绝不打印密码）
    SetSunshineCreds {
        sunshine_exe: String,
        username: String,
        password: String,
    },
}

impl fmt::Debug for ElevatedTask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ElevatedTask::WriteSunshineConf {
                conf_path,
                updates,
                restart_service,
            } => f
                .debug_struct("WriteSunshineConf")
                .field("conf_path", conf_path)
                .field("updates", updates)
                .field("restart_service", restart_service)
                .finish(),
            ElevatedTask::TightenFirewall {
                allow_lan,
                agent_port,
            } => f
                .debug_struct("TightenFirewall")
                .field("allow_lan", allow_lan)
                .field("agent_port", agent_port)
                .finish(),
            ElevatedTask::RestartSunshineService => write!(f, "RestartSunshineService"),
            ElevatedTask::SetSunshineCreds {
                sunshine_exe,
                username,
                ..
            } => f
                .debug_struct("SetSunshineCreds")
                .field("sunshine_exe", sunshine_exe)
                .field("username", username)
                .field("password", &"<REDACTED>")
                .finish(),
        }
    }
}

/// 当程序以 `rhinelink.exe --elevated-task-pipe <pipe_name>` 启动时，
/// 从父进程的一次性内存命名管道读取任务负载并执行（密码永不写入磁盘临时文件）。
pub fn run_elevated_task_pipe(pipe_name: &str) -> AppResult<()> {
    if !pipe_name.starts_with(r"\\.\pipe\rhinelink-elev-") {
        return Err(AppError::Elevation("非法的提权命名管道名称".to_string()));
    }
    let payload = read_payload_from_pipe(pipe_name)?;
    let task: ElevatedTask = serde_json::from_slice(&payload)?;
    execute_task_direct(&task)
}

#[cfg(windows)]
fn read_payload_from_pipe(pipe_name: &str) -> AppResult<Vec<u8>> {
    use std::fs::OpenOptions;
    use std::io::Read;

    let mut last_err = None;
    for _ in 0..20 {
        match OpenOptions::new().read(true).open(pipe_name) {
            Ok(mut file) => {
                let mut buf = Vec::new();
                file.read_to_end(&mut buf)?;
                return Ok(buf);
            }
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
    Err(AppError::Elevation(format!(
        "无法连接提权命名管道: {:?}",
        last_err
    )))
}

#[cfg(not(windows))]
fn read_payload_from_pipe(_pipe_name: &str) -> AppResult<Vec<u8>> {
    Err(AppError::Elevation("当前平台不支持 Windows 命名管道提权".to_string()))
}

/// 尝试直接执行（如当前已是管理员或有权限）；若权限不足则通过 UAC 启动自身提权子进程，
/// 并通过一次性内存命名管道传递任务负载（绝不将敏感密码写入 `%TEMP%`）。
pub fn run_or_elevate(task: &ElevatedTask) -> AppResult<()> {
    match execute_task_direct(task) {
        Ok(()) => Ok(()),
        Err(_) => spawn_elevated_self(task),
    }
}

pub fn execute_task_direct(task: &ElevatedTask) -> AppResult<()> {
    match task {
        ElevatedTask::WriteSunshineConf {
            conf_path,
            updates,
            restart_service,
        } => {
            crate::sunshine::conf::write_sunshine_conf_direct(
                PathBuf::from(conf_path).as_path(),
                updates,
            )?;
            if *restart_service {
                restart_sunshine_service_cmd()?;
            }
            Ok(())
        }
        ElevatedTask::TightenFirewall {
            allow_lan,
            agent_port,
        } => apply_firewall_rules(*allow_lan, *agent_port),
        ElevatedTask::RestartSunshineService => restart_sunshine_service_cmd(),
        ElevatedTask::SetSunshineCreds {
            sunshine_exe,
            username,
            password,
        } => {
            let status = Command::new(sunshine_exe)
                .args(["--creds", username, password])
                .status()?;
            if !status.success() {
                // 错误信息绝不回显密码
                return Err(AppError::Sunshine(format!(
                    "设置 Sunshine 凭据失败，退出码 {:?}",
                    status.code()
                )));
            }
            Ok(())
        }
    }
}

fn restart_sunshine_service_cmd() -> AppResult<()> {
    let stop = Command::new("sc").args(["stop", "SunshineService"]).output();
    tracing::info!("sc stop SunshineService: {:?}", stop.as_ref().map(|o| o.status));
    std::thread::sleep(std::time::Duration::from_millis(1200));
    let start = Command::new("sc").args(["start", "SunshineService"]).output()?;
    if !start.status.success() {
        let stderr = String::from_utf8_lossy(&start.stderr);
        let stdout = String::from_utf8_lossy(&start.stdout);
        if !stdout.contains("1056") && !stderr.contains("1056") {
            return Err(AppError::Sunshine(format!(
                "启动 SunshineService 失败: {} {}",
                stdout.trim(),
                stderr.trim()
            )));
        }
    }
    Ok(())
}

fn apply_firewall_rules(allow_lan: bool, agent_port: u16) -> AppResult<()> {
    let remote_ip = if allow_lan {
        "100.64.0.0/10,LocalSubnet"
    } else {
        "100.64.0.0/10"
    };

    let rules = [
        (
            "RhineLink-Agent-TCP",
            "TCP",
            agent_port.to_string(),
            remote_ip,
        ),
        (
            "RhineLink-Sunshine-TCP",
            "TCP",
            "47984,47989,48010".to_string(),
            remote_ip,
        ),
        (
            "RhineLink-Sunshine-UDP",
            "UDP",
            "47998-48000".to_string(),
            remote_ip,
        ),
    ];

    for (name, proto, ports, remote) in rules {
        let _ = Command::new("netsh")
            .args([
                "advfirewall",
                "firewall",
                "delete",
                "rule",
                &format!("name={name}"),
            ])
            .output();

        let out = Command::new("netsh")
            .args([
                "advfirewall",
                "firewall",
                "add",
                "rule",
                &format!("name={name}"),
                "dir=in",
                "action=allow",
                &format!("protocol={proto}"),
                &format!("localport={ports}"),
                &format!("remoteip={remote}"),
                "profile=any",
            ])
            .output()?;
        if !out.status.success() {
            return Err(AppError::Elevation(format!(
                "写入防火墙规则 {name} 失败: {}",
                String::from_utf8_lossy(&out.stdout)
            )));
        }
    }

    let _ = Command::new("netsh")
        .args([
            "advfirewall",
            "firewall",
            "delete",
            "rule",
            "name=RhineLink-Block-Sunshine-WebUI",
        ])
        .output();
    let _ = Command::new("netsh")
        .args([
            "advfirewall",
            "firewall",
            "add",
            "rule",
            "name=RhineLink-Block-Sunshine-WebUI",
            "dir=in",
            "action=block",
            "protocol=TCP",
            "localport=47990",
            "profile=any",
        ])
        .output();

    Ok(())
}

#[cfg(windows)]
fn spawn_elevated_self(task: &ElevatedTask) -> AppResult<()> {
    use tokio::io::AsyncWriteExt;
    use tokio::net::windows::named_pipe::ServerOptions;
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let exe = std::env::current_exe()?;
    let pipe_name = format!(r"\\.\pipe\rhinelink-elev-{}", uuid::Uuid::new_v4().simple());
    let payload = serde_json::to_vec(task)?;

    // 在独立线程中开启单实例一次性命名管道（max_instances=1，发送完即关闭，绝不写磁盘）
    let pipe_for_srv = pipe_name.clone();
    let pipe_thread = std::thread::spawn(move || -> Result<(), String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        rt.block_on(async move {
            let mut server = ServerOptions::new()
                .first_pipe_instance(true)
                .max_instances(1)
                .access_inbound(false)
                .access_outbound(true)
                .create(&pipe_for_srv)
                .map_err(|e| e.to_string())?;

            tokio::time::timeout(std::time::Duration::from_secs(45), server.connect())
                .await
                .map_err(|_| "等待 UAC 子进程连接命名管道超时".to_string())?
                .map_err(|e| e.to_string())?;

            server.write_all(&payload).await.map_err(|e| e.to_string())?;
            server.flush().await.map_err(|e| e.to_string())?;
            Ok(())
        })
    });

    // 短暂等待管道创建完成
    std::thread::sleep(std::time::Duration::from_millis(80));

    // 使用 Win32 ShellExecuteExW("runas") 直接拉起自身，彻底避免 PowerShell 字符串拼接
    let file_h = HSTRING::from(exe.as_os_str());
    let params_h = HSTRING::from(format!("--elevated-task-pipe {pipe_name}"));
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: windows::core::PCWSTR(file_h.as_ptr()),
        lpParameters: windows::core::PCWSTR(params_h.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };

    let launched = unsafe { ShellExecuteExW(&mut sei) };
    if launched.is_err() {
        return Err(AppError::Elevation("UAC 提权请求被用户取消或启动失败".to_string()));
    }

    let mut exit_code: u32 = 1;
    unsafe {
        if !sei.hProcess.is_invalid() {
            WaitForSingleObject(sei.hProcess, INFINITE);
            let _ = GetExitCodeProcess(sei.hProcess, &mut exit_code);
            let _ = CloseHandle(sei.hProcess);
        }
    }

    let _ = pipe_thread.join();
    if exit_code != 0 {
        return Err(AppError::Elevation(format!(
            "管理员提权任务执行失败（退出码 {exit_code}）"
        )));
    }
    Ok(())
}

#[cfg(not(windows))]
fn spawn_elevated_self(_task: &ElevatedTask) -> AppResult<()> {
    Err(AppError::Elevation("当前平台不支持 Windows UAC 提权".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_sunshine_password() {
        let task = ElevatedTask::SetSunshineCreds {
            sunshine_exe: "D:\\Sunshine\\Sunshine.exe".to_string(),
            username: "rhinelink".to_string(),
            password: "SuperSecretPassword123!".to_string(),
        };
        let rendered = format!("{task:?}");
        assert!(!rendered.contains("SuperSecretPassword123!"));
        assert!(rendered.contains("<REDACTED>"));
    }

    #[test]
    fn rejects_invalid_pipe_names() {
        assert!(run_elevated_task_pipe(r"C:\Windows\System32\cmd.exe").is_err());
        assert!(run_elevated_task_pipe(r"\\.\pipe\other-app").is_err());
    }
}
