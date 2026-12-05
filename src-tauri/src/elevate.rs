use crate::error::{AppError, AppResult};
use crate::secrets::system32_exe;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 提权命名管道最大负载硬上限（1 MiB），防止恶意超大数据耗尽提权子进程内存
pub const MAX_ELEVATED_PAYLOAD_BYTES: usize = 1024 * 1024;
/// 握手令牌行读取上限（256 字节），防止恶意本地进程流式塞满内存
const MAX_HANDSHAKE_LINE_BYTES: u64 = 256;
/// UAC 提权子进程最大等待时间（90 秒），避免无人值守场景永久阻塞
const ELEVATED_WAIT_TIMEOUT_MS: u32 = 90_000;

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

fn validate_pipe_name(pipe_name: &str) -> AppResult<()> {
    let Some(suffix) = pipe_name.strip_prefix(r"\\.\pipe\rhinelink-elev-") else {
        return Err(AppError::Elevation("非法的提权命名管道名称".to_string()));
    };
    if suffix.is_empty()
        || suffix.len() > 80
        || !suffix
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(AppError::Elevation("提权命名管道后缀包含非法字符".to_string()));
    }
    Ok(())
}

/// 严格校验提权任务的敏感路径与参数（防管理员态任意文件写入与任意程序执行）
pub fn validate_elevated_task(task: &ElevatedTask) -> AppResult<()> {
    match task {
        ElevatedTask::WriteSunshineConf { conf_path, .. } => {
            let p = Path::new(conf_path);
            if conf_path.contains('\0')
                || !p.is_absolute()
                || p.components().any(|c| matches!(c, Component::ParentDir))
            {
                return Err(AppError::Elevation(
                    "拒绝提权写入非绝对或包含 .. 的配置路径".to_string(),
                ));
            }
            let file_name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if !file_name.eq_ignore_ascii_case("sunshine.conf") {
                return Err(AppError::Elevation(
                    "拒绝提权写入非 sunshine.conf 目标文件".to_string(),
                ));
            }
            let Some(parent) = p.parent() else {
                return Err(AppError::Elevation("sunshine.conf 缺少父目录".to_string()));
            };
            let parent_name = parent.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let sibling_sunshine = parent
                .parent()
                .map(|gp| gp.join("sunshine.exe").is_file())
                .unwrap_or(false)
                || parent.join("sunshine.exe").is_file();
            if !parent_name.eq_ignore_ascii_case("config") && !sibling_sunshine {
                return Err(AppError::Elevation(
                    "sunshine.conf 必须位于 Sunshine config 目录内".to_string(),
                ));
            }
            // 拒绝符号链接或目录联接防提权覆盖任意文件
            if let Ok(meta) = std::fs::symlink_metadata(p) {
                if meta.file_type().is_symlink() {
                    return Err(AppError::Elevation(
                        "拒绝提权写入符号链接目标 sunshine.conf".to_string(),
                    ));
                }
            }
            if let Ok(pmeta) = std::fs::symlink_metadata(parent) {
                if pmeta.file_type().is_symlink() {
                    return Err(AppError::Elevation(
                        "拒绝提权写入符号链接配置目录".to_string(),
                    ));
                }
            }
            Ok(())
        }
        ElevatedTask::TightenFirewall { agent_port, .. } => {
            if *agent_port < 1024 {
                return Err(AppError::Elevation(
                    "Agent 防火墙端口必须 >= 1024".to_string(),
                ));
            }
            Ok(())
        }
        ElevatedTask::RestartSunshineService => Ok(()),
        ElevatedTask::SetSunshineCreds {
            sunshine_exe,
            username,
            password,
        } => {
            let p = Path::new(sunshine_exe);
            if sunshine_exe.contains('\0')
                || !p.is_absolute()
                || p.components().any(|c| matches!(c, Component::ParentDir))
            {
                return Err(AppError::Elevation(
                    "拒绝提权执行非绝对或包含 .. 的 Sunshine 路径".to_string(),
                ));
            }
            let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if !fname.eq_ignore_ascii_case("sunshine.exe") {
                return Err(AppError::Elevation(
                    "SetSunshineCreds 仅允许执行名为 sunshine.exe 的程序".to_string(),
                ));
            }
            let meta = std::fs::symlink_metadata(p)
                .map_err(|_| AppError::Elevation(format!("Sunshine 程序不存在: {sunshine_exe}")))?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(AppError::Elevation(
                    "拒绝提权执行符号链接或非普通文件".to_string(),
                ));
            }
            if username.is_empty()
                || username.len() > 64
                || username.starts_with('-')
                || username.chars().any(|c| c.is_control())
            {
                return Err(AppError::Elevation("非法的 Sunshine 用户名".to_string()));
            }
            if password.len() < 8 || password.len() > 256 || password.chars().any(|c| c.is_control())
            {
                return Err(AppError::Elevation("非法的 Sunshine 密码格式".to_string()));
            }
            Ok(())
        }
    }
}

/// 当程序以 `rhinelink.exe --elevated-task-pipe <pipe_name> <handshake_token>` 启动时，
/// 校验命名管道服务端进程确为同镜像 `rhinelink.exe` 并完成握手令牌认证，再按 1 MiB 上限读取并校验任务后执行。
pub fn run_elevated_task_pipe(pipe_name: &str, handshake_token: &str) -> AppResult<()> {
    validate_pipe_name(pipe_name)?;
    if handshake_token.len() < 16
        || handshake_token.len() > 128
        || !handshake_token.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return Err(AppError::Elevation("非法的提权握手令牌".to_string()));
    }
    let payload = read_payload_from_pipe(pipe_name, handshake_token)?;
    let task: ElevatedTask = serde_json::from_slice(&payload)?;
    validate_elevated_task(&task)?;
    execute_task_direct(&task)
}

/// 判断当前进程是否已具备管理员提升权限（TokenElevation）
#[cfg(windows)]
pub fn is_current_process_elevated() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = windows::Win32::Foundation::HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elev = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_current_process_elevated() -> bool {
    false
}

#[cfg(windows)]
pub(crate) fn verify_pipe_server_is_rhinelink(file: &std::fs::File) -> AppResult<()> {
    use std::os::windows::io::AsRawHandle;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let mut server_pid: u32 = 0;
    let raw_handle = HANDLE(file.as_raw_handle() as *mut _);
    unsafe {
        GetNamedPipeServerProcessId(raw_handle, &mut server_pid)
            .map_err(|e| AppError::Elevation(format!("获取命名管道服务端 PID 失败: {e}")))?;
    }
    if server_pid == std::process::id() {
        return Ok(());
    }

    let current_exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|e| AppError::Elevation(format!("无法定位自身程序路径: {e}")))?;

    let server_exe = unsafe {
        let proc_h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, server_pid)
            .map_err(|e| AppError::Elevation(format!("无法校验管道服务端进程身份: {e}")))?;
        let mut buf = vec![0u16; 1024];
        let mut size = buf.len() as u32;
        let qres = QueryFullProcessImageNameW(
            proc_h,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(proc_h);
        qres.map_err(|e| AppError::Elevation(format!("查询管道服务端镜像路径失败: {e}")))?;
        PathBuf::from(String::from_utf16_lossy(&buf[..size as usize]))
    };

    let canon_server = std::fs::canonicalize(&server_exe).unwrap_or(server_exe);
    if !canon_server
        .to_string_lossy()
        .eq_ignore_ascii_case(&current_exe.to_string_lossy())
    {
        return Err(AppError::Elevation(
            "拒绝执行：提权命名管道服务端并非当前 RhineLink 进程".to_string(),
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn read_payload_from_pipe(pipe_name: &str, handshake_token: &str) -> AppResult<Vec<u8>> {
    use std::fs::OpenOptions;
    use std::io::{Read, Write};

    let mut last_err = None;
    for _ in 0..25 {
        match OpenOptions::new().read(true).write(true).open(pipe_name) {
            Ok(mut file) => {
                // 0. 校验对端命名管道确实由同路径 RhineLink 进程创建，防第三方本地进程劫持提权管道
                verify_pipe_server_is_rhinelink(&file)?;

                // 1. 发送一次性随机握手令牌证明身份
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

fn is_permission_denied_error(err: &AppError) -> bool {
    match err {
        AppError::Io(e) => {
            e.kind() == std::io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(5)
        }
        AppError::Sunshine(msg) | AppError::Elevation(msg) => {
            let lower = msg.to_ascii_lowercase();
            msg.contains("拒绝访问")
                || msg.contains("需要提升")
                || msg.contains("权限不足")
                || msg.contains("错误 5")
                || lower.contains("access is denied")
                || lower.contains("requires elevation")
                || lower.contains("error 5")
                || lower.contains("failed 5:")
        }
        _ => false,
    }
}

/// 尝试直接执行（如当前已是管理员或对便携目录有写权限）；仅在确属权限不足时通过 UAC 启动自身提权子进程。
pub fn run_or_elevate(task: &ElevatedTask) -> AppResult<()> {
    validate_elevated_task(task)?;
    match execute_task_direct(task) {
        Ok(()) => Ok(()),
        Err(err) if is_permission_denied_error(&err) => spawn_elevated_self(task),
        Err(err) => Err(err),
    }
}

pub fn execute_task_direct(task: &ElevatedTask) -> AppResult<()> {
    validate_elevated_task(task)?;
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
            let exe_path = Path::new(sunshine_exe);
            let sunshine_dir = exe_path
                .parent()
                .ok_or_else(|| AppError::Sunshine("无法解析 Sunshine 安装目录".to_string()))?;
            let config_dir = sunshine_dir.join("config");
            let _ = std::fs::create_dir_all(&config_dir);

            let mut cmd = Command::new(exe_path);
            // 必须将工作目录设为 Sunshine 根目录，否则首次运行时 Sunshine 查找相对路径 assets/apps.json 失败并静默退出
            cmd.current_dir(sunshine_dir)
                .args(["--creds", username, password]);
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);

            let out = cmd.output()?;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let stdout = String::from_utf8_lossy(&out.stdout);
                return Err(AppError::Sunshine(format!(
                    "设置 Sunshine 凭据失败（退出码 {:?}）: {} {}",
                    out.status.code(),
                    stdout.trim(),
                    stderr.trim()
                )));
            }
            let state_file = config_dir.join("sunshine_state.json");
            if !state_file.is_file() {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let stdout = String::from_utf8_lossy(&out.stdout);
                if stdout.to_ascii_lowercase().contains("access is denied")
                    || stderr.to_ascii_lowercase().contains("access is denied")
                    || stdout.contains("拒绝访问")
                    || stderr.contains("拒绝访问")
                {
                    return Err(AppError::Io(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "写入 Sunshine 凭据状态文件被拒绝访问",
                    )));
                }
                tracing::warn!(
                    "sunshine --creds 返回 0 但未检测到 {}（输出: {} {}）",
                    state_file.display(),
                    stdout.trim(),
                    stderr.trim()
                );
            }
            Ok(())
        }
    }
}

fn run_system_cmd(exe: &str, args: &[&str]) -> std::io::Result<std::process::Output> {
    let mut cmd = Command::new(system32_exe(exe));
    cmd.args(args);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.output()
}

fn restart_sunshine_service_cmd() -> AppResult<()> {
    let stop = run_system_cmd("sc.exe", &["stop", "SunshineService"]);
    tracing::info!(
        "sc stop SunshineService: {:?}",
        stop.as_ref().map(|o| o.status)
    );
    std::thread::sleep(std::time::Duration::from_millis(1200));
    let start = run_system_cmd("sc.exe", &["start", "SunshineService"])?;
    if !start.status.success() {
        let stderr = String::from_utf8_lossy(&start.stderr);
        let stdout = String::from_utf8_lossy(&start.stdout);
        // 1056 = 服务实例已在运行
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
    // 同时放行内置 EasyTier 虚拟子网 (10.126.0.0/16，含默认 DHCP 10.126.126.0/24) 与 Tailscale CGNAT (100.64.0.0/10)
    let remote_ip = if allow_lan {
        "10.126.0.0/16,100.64.0.0/10,LocalSubnet"
    } else {
        "10.126.0.0/16,100.64.0.0/10"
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
        (
            "RhineLink-EasyTier-P2P-UDP",
            "UDP",
            "11010".to_string(),
            "any",
        ),
        (
            "RhineLink-EasyTier-P2P-TCP",
            "TCP",
            "11010".to_string(),
            "any",
        ),
    ];

    for (name, proto, ports, remote) in rules {
        let name_arg = format!("name={name}");
        let _ = run_system_cmd(
            "netsh.exe",
            &["advfirewall", "firewall", "delete", "rule", &name_arg],
        );

        let proto_arg = format!("protocol={proto}");
        let port_arg = format!("localport={ports}");
        let remote_arg = format!("remoteip={remote}");
        let out = run_system_cmd(
            "netsh.exe",
            &[
                "advfirewall",
                "firewall",
                "add",
                "rule",
                &name_arg,
                "dir=in",
                "action=allow",
                &proto_arg,
                &port_arg,
                &remote_arg,
                "profile=any",
            ],
        )?;
        if !out.status.success() {
            return Err(AppError::Elevation(format!(
                "写入防火墙规则 {name} 失败: {} {}",
                String::from_utf8_lossy(&out.stdout).trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
    }

    let _ = run_system_cmd(
        "netsh.exe",
        &[
            "advfirewall",
            "firewall",
            "delete",
            "rule",
            "name=RhineLink-Block-Sunshine-WebUI",
        ],
    );
    let block_out = run_system_cmd(
        "netsh.exe",
        &[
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
        ],
    )?;
    if !block_out.status.success() {
        return Err(AppError::Elevation(format!(
            "写入 Sunshine WebUI 47990 阻断规则失败: {} {}",
            String::from_utf8_lossy(&block_out.stdout).trim(),
            String::from_utf8_lossy(&block_out.stderr).trim()
        )));
    }

    Ok(())
}

/// 构造仅允许管道创建者 (OW) 与本地管理员组 (BA) 本地访问的 Win32 Named Pipe（拒绝远程客户端）
#[cfg(windows)]
pub(crate) fn create_restricted_named_pipe(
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
    // D:P(A;;GA;;;OW)(A;;GA;;;BA) = 仅允许 Owner 与 Built-in Administrators，拒绝其他本地用户
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:P(A;;GA;;;OW)(A;;GA;;;BA)"),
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
            .reject_remote_clients(true)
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
fn flush_named_pipe_buffers(server: &tokio::net::windows::named_pipe::NamedPipeServer) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::FlushFileBuffers;
    unsafe {
        let _ = FlushFileBuffers(HANDLE(server.as_raw_handle() as *mut _));
    }
}

#[cfg(windows)]
fn spawn_elevated_self(task: &ElevatedTask) -> AppResult<()> {
    use std::sync::mpsc;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, TerminateProcess, WaitForSingleObject,
    };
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

    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
    let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel::<()>();

    let pipe_for_srv = pipe_name.clone();
    let expected_token = handshake_token.clone();
    let pipe_thread = std::thread::spawn(move || -> Result<(), String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        rt.block_on(async move {
            let server = match create_restricted_named_pipe(&pipe_for_srv) {
                Ok(s) => {
                    let _ = ready_tx.send(Ok(()));
                    s
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e.clone()));
                    return Err(e);
                }
            };

            tokio::select! {
                _ = &mut cancel_rx => {
                    return Err("UAC 提权已取消".to_string());
                }
                conn = tokio::time::timeout(std::time::Duration::from_secs(45), server.connect()) => {
                    conn.map_err(|_| "等待 UAC 子进程连接命名管道超时".to_string())?
                        .map_err(|e| e.to_string())?;
                }
            }

            // 验证子进程发回的一次性握手随机数（严格限制最大行长防 OOM）
            let mut reader = BufReader::new(server);
            let mut line = String::new();
            let read_res = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                (&mut reader).take(MAX_HANDSHAKE_LINE_BYTES).read_line(&mut line),
            )
            .await
            .map_err(|_| "等待子进程握手令牌超时".to_string())?
            .map_err(|e| e.to_string())?;
            if read_res == 0 || line.trim() != expected_token {
                return Err("提权命名管道握手令牌不匹配，已拒绝下发负载".to_string());
            }

            let mut server = reader.into_inner();
            server.write_all(&payload).await.map_err(|e| e.to_string())?;
            server.flush().await.map_err(|e| e.to_string())?;
            // 调用 Win32 FlushFileBuffers 确保子进程在管道关闭前完整读走全部字节
            flush_named_pipe_buffers(&server);
            Ok(())
        })
    });

    // 同步等待命名管道真正创建就绪后再拉起 UAC，避免盲目 sleep
    match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            let _ = pipe_thread.join();
            return Err(AppError::Elevation(e));
        }
        Err(_) => {
            let _ = cancel_tx.send(());
            let _ = pipe_thread.join();
            return Err(AppError::Elevation("初始化提权命名管道超时".to_string()));
        }
    }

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
        let _ = cancel_tx.send(());
        let _ = pipe_thread.join();
        return Err(AppError::Elevation("UAC 提权请求被用户取消或启动失败".to_string()));
    }

    let mut exit_code: u32 = 1;
    let mut timed_out = false;
    unsafe {
        if !sei.hProcess.is_invalid() {
            let wait_res = WaitForSingleObject(sei.hProcess, ELEVATED_WAIT_TIMEOUT_MS);
            if wait_res == WAIT_OBJECT_0 {
                let _ = GetExitCodeProcess(sei.hProcess, &mut exit_code);
            } else {
                timed_out = true;
                let _ = TerminateProcess(sei.hProcess, 1);
            }
            let _ = CloseHandle(sei.hProcess);
        }
    }

    let _ = cancel_tx.send(());
    let _ = pipe_thread.join();
    if timed_out {
        return Err(AppError::Elevation(
            "管理员提权任务执行超时（超过 90 秒）".to_string(),
        ));
    }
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
    fn rejects_invalid_pipe_names_tokens_and_dangerous_paths() {
        let ok_tok = "0123456789abcdef0123456789abcdef";
        assert!(run_elevated_task_pipe(r"C:\Windows\System32\cmd.exe", ok_tok).is_err());
        assert!(run_elevated_task_pipe(r"\\.\pipe\other-app", ok_tok).is_err());
        assert!(run_elevated_task_pipe(r"\\.\pipe\rhinelink-elev-foo\bar", ok_tok).is_err());
        assert!(run_elevated_task_pipe(r"\\.\pipe\rhinelink-elev-1234", "short").is_err());
        assert!(
            run_elevated_task_pipe(r"\\.\pipe\rhinelink-elev-1234", "bad token with spaces!")
                .is_err()
        );

        // 拒绝提权写入任意系统文件
        assert!(validate_elevated_task(&ElevatedTask::WriteSunshineConf {
            conf_path: r"C:\Windows\System32\drivers\etc\hosts".to_string(),
            updates: BTreeMap::new(),
            restart_service: false,
        })
        .is_err());

        // 拒绝提权执行非 sunshine.exe 的任意二进制
        assert!(validate_elevated_task(&ElevatedTask::SetSunshineCreds {
            sunshine_exe: r"C:\Windows\System32\cmd.exe".to_string(),
            username: "rhinelink".to_string(),
            password: "ValidPassword123!".to_string(),
        })
        .is_err());

        // 拒绝错误码 1060（服务不存在）触发 UAC
        assert!(!is_permission_denied_error(&AppError::Sunshine(
            "启动 SunshineService 失败: [SC] StartService FAILED 1060".to_string()
        )));
        assert!(is_permission_denied_error(&AppError::Io(
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied")
        )));
    }

    #[cfg(windows)]
    #[test]
    fn restricted_named_pipe_handshake_roundtrip() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let pipe = format!(
            r"\\.\pipe\rhinelink-elev-test-{}",
            uuid::Uuid::new_v4().simple()
        );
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
                flush_named_pipe_buffers(&s);
            });
        });

        std::thread::sleep(std::time::Duration::from_millis(60));
        let got = read_payload_from_pipe(&pipe, &tok).expect("read pipe");
        assert_eq!(got, br#"{"task":"restart_sunshine_service"}"#);
        srv_handle.join().unwrap();
    }
}
