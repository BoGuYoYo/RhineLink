use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::process::Command;

/// 提权命名管道最大负载硬上限（1 MiB），防止恶意超大数据耗尽提权子进程内存
pub const MAX_ELEVATED_PAYLOAD_BYTES: usize = 1024 * 1024;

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

/// 当程序以 `rhinelink.exe --elevated-task-pipe <pipe_name> <handshake_token>` 启动时，
/// 向父进程的一次性受限 DACL 内存命名管道完成握手令牌认证，再按 1 MiB 上限读取任务并执行。
pub fn run_elevated_task_pipe(pipe_name: &str, handshake_token: &str) -> AppResult<()> {
    if !pipe_name.starts_with(r"\\.\pipe\rhinelink-elev-") {
        return Err(AppError::Elevation("非法的提权命名管道名称".to_string()));
    }
    if handshake_token.len() < 16
        || handshake_token.len() > 128
        || !handshake_token.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return Err(AppError::Elevation("非法的提权握手令牌".to_string()));
    }
    let payload = read_payload_from_pipe(pipe_name, handshake_token)?;
    let task: ElevatedTask = serde_json::from_slice(&payload)?;
    execute_task_direct(&task)
}

#[cfg(windows)]
fn read_payload_from_pipe(pipe_name: &str, handshake_token: &str) -> AppResult<Vec<u8>> {
    use std::fs::OpenOptions;
    use std::io::{Read, Write};

    let mut last_err = None;
    for _ in 0..25 {
        match OpenOptions::new().read(true).write(true).open(pipe_name) {
            Ok(mut file) => {
                // 1. 先发送一次性随机握手令牌证明身份
                file.write_all(format!("{handshake_token}\n").as_bytes())?;
                file.flush()?;

                // 2. 严格限制读取上限为 MAX_ELEVATED_PAYLOAD_BYTES + 1
                let mut buf = Vec::new();
                file.take((MAX_ELEVATED_PAYLOAD_BYTES as u64) + 1)
                    .read_to_end(&mut buf)?;
                if buf.len() > MAX_ELEVATED_PAYLOAD_BYTES {
                    return Err(AppError::Elevation(
                        "提权任务负载超过 1 MiB 安全上限，已拒绝执行".to_string(),
                    ));
                }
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
fn read_payload_from_pipe(_pipe_name: &str, _handshake_token: &str) -> AppResult<Vec<u8>> {
    Err(AppError::Elevation("当前平台不支持 Windows 命名管道提权".to_string()))
}

/// 尝试直接执行（如当前已是管理员或有权限）；若权限不足则通过 UAC 启动自身提权子进程，
/// 并通过仅限 Owner + Administrators DACL 的一次性内存命名管道传递任务负载。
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

/// 构造仅允许管道创建者 (OW) 与本地管理员组 (BA) 访问的 Win32 Named Pipe（内核 DACL 约束）
#[cfg(windows)]
fn create_restricted_named_pipe(
    pipe_name: &str,
) -> Result<tokio::net::windows::named_pipe::NamedPipeServer, String> {
    use std::ffi::c_void;
    use tokio::net::windows::named_pipe::ServerOptions;
    use windows::core::w;
    use windows::Win32::Foundation::{LocalFree, FALSE, HLOCAL};
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};

    let mut sd = PSECURITY_DESCRIPTOR::default();
    // D:(A;;GA;;;OW)(A;;GA;;;BA) = 仅允许 Owner 与 Built-in Administrators，拒绝其他本地用户
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:(A;;GA;;;OW)(A;;GA;;;BA)"),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
    };
    if let Err(e) = ok {
        return Err(format!("构造命名管道 SDDL 安全描述符失败: {e}"));
    }

    let mut sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: FALSE,
    };

    let server_res = unsafe {
        ServerOptions::new()
            .first_pipe_instance(true)
            .max_instances(1)
            .access_inbound(true)
            .access_outbound(true)
            .create_with_security_attributes_raw(pipe_name, &mut sa as *mut _ as *mut c_void)
    };

    unsafe {
        let _ = LocalFree(HLOCAL(sd.0));
    }

    server_res.map_err(|e| format!("创建受限 DACL 命名管道失败: {e}"))
}

#[cfg(windows)]
fn spawn_elevated_self(task: &ElevatedTask) -> AppResult<()> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let payload = serde_json::to_vec(task)?;
    if payload.len() > MAX_ELEVATED_PAYLOAD_BYTES {
        return Err(AppError::Elevation("提权任务负载超出 1 MiB 上限".to_string()));
    }

    let exe = std::env::current_exe()?;
    let pipe_name = format!(r"\\.\pipe\rhinelink-elev-{}", uuid::Uuid::new_v4().simple());
    let handshake_token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );

    let pipe_for_srv = pipe_name.clone();
    let expected_token = handshake_token.clone();
    let pipe_thread = std::thread::spawn(move || -> Result<(), String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        rt.block_on(async move {
            let server = create_restricted_named_pipe(&pipe_for_srv)?;

            tokio::time::timeout(std::time::Duration::from_secs(45), server.connect())
                .await
                .map_err(|_| "等待 UAC 子进程连接命名管道超时".to_string())?
                .map_err(|e| e.to_string())?;

            // 验证子进程发回的一次性握手随机数，通过后再发送敏感任务负载
            let mut reader = BufReader::new(server);
            let mut line = String::new();
            tokio::time::timeout(std::time::Duration::from_secs(5), reader.read_line(&mut line))
                .await
                .map_err(|_| "等待子进程握手令牌超时".to_string())?
                .map_err(|e| e.to_string())?;

            if line.trim() != expected_token {
                return Err("提权命名管道握手令牌不匹配，已拒绝下发负载".to_string());
            }

            let mut server = reader.into_inner();
            server.write_all(&payload).await.map_err(|e| e.to_string())?;
            server.flush().await.map_err(|e| e.to_string())?;
            Ok(())
        })
    });

    std::thread::sleep(std::time::Duration::from_millis(80));

    let file_h = HSTRING::from(exe.as_os_str());
    let params_h = HSTRING::from(format!("--elevated-task-pipe {pipe_name} {handshake_token}"));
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
    fn rejects_invalid_pipe_names_and_tokens() {
        let ok_tok = "0123456789abcdef0123456789abcdef";
        assert!(run_elevated_task_pipe(r"C:\Windows\System32\cmd.exe", ok_tok).is_err());
        assert!(run_elevated_task_pipe(r"\\.\pipe\other-app", ok_tok).is_err());
        assert!(run_elevated_task_pipe(r"\\.\pipe\rhinelink-elev-1234", "short").is_err());
        assert!(run_elevated_task_pipe(r"\\.\pipe\rhinelink-elev-1234", "bad token with spaces!").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn restricted_named_pipe_handshake_roundtrip() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let pipe = format!(r"\\.\pipe\rhinelink-elev-test-{}", uuid::Uuid::new_v4().simple());
        let tok = format!("{}", uuid::Uuid::new_v4().simple());
        let pipe_srv = pipe.clone();
        let tok_srv = tok.clone();

        let srv_handle = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let server = create_restricted_named_pipe(&pipe_srv).expect("create DACL pipe");
                server.connect().await.unwrap();
                let mut reader = BufReader::new(server);
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                assert_eq!(line.trim(), tok_srv);
                let mut s = reader.into_inner();
                s.write_all(br#"{"task":"restart_sunshine_service"}"#)
                    .await
                    .unwrap();
                s.flush().await.unwrap();
            });
        });

        std::thread::sleep(std::time::Duration::from_millis(60));
        let got = read_payload_from_pipe(&pipe, &tok).expect("read pipe");
        assert_eq!(got, br#"{"task":"restart_sunshine_service"}"#);
        srv_handle.join().unwrap();
    }
}
