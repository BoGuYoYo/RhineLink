use crate::config::EasyTierConfig;
use crate::easytier::{
    load_network_secret, load_or_create_machine_id, render_easytier_toml, runtime_config_path,
};
use crate::error::{AppError, AppResult};
use crate::secrets::{secure_wipe_and_remove, write_restricted_secret_file};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EasyTierSupervisorLaunch {
    pub exe_path: String,
    pub config_path: String,
    pub machine_id: String,
    pub rpc_port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SupervisorAck {
    ok: bool,
    pid: Option<u32>,
    error: Option<String>,
}

fn validate_supervisor_pipe_name(pipe_name: &str) -> AppResult<()> {
    let Some(suffix) = pipe_name.strip_prefix(r"\\.\pipe\rhinelink-et-") else {
        return Err(AppError::Elevation("非法的 EasyTier 托管命名管道名".to_string()));
    };
    if suffix.is_empty()
        || suffix.len() > 80
        || !suffix.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(AppError::Elevation("EasyTier 托管管道后缀非法".to_string()));
    }
    Ok(())
}

pub fn validate_supervisor_launch(req: &EasyTierSupervisorLaunch) -> AppResult<()> {
    let exe = Path::new(&req.exe_path);
    if req.exe_path.contains('\0')
        || !exe.is_absolute()
        || exe.components().any(|c| matches!(c, Component::ParentDir))
    {
        return Err(AppError::Elevation("非法的 easytier-core.exe 路径".to_string()));
    }
    let fname = exe.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if !fname.eq_ignore_ascii_case("easytier-core.exe") {
        return Err(AppError::Elevation(
            "EasyTier 托管器仅允许启动 easytier-core.exe".to_string(),
        ));
    }
    let exe_meta = std::fs::symlink_metadata(exe)
        .map_err(|_| AppError::Elevation(format!("easytier-core.exe 不存在: {}", req.exe_path)))?;
    if exe_meta.file_type().is_symlink() || !exe_meta.file_type().is_file() {
        return Err(AppError::Elevation("拒绝启动符号链接 easytier-core.exe".to_string()));
    }

    let cfg = Path::new(&req.config_path);
    if req.config_path.contains('\0')
        || !cfg.is_absolute()
        || cfg.components().any(|c| matches!(c, Component::ParentDir))
    {
        return Err(AppError::Elevation("非法的 EasyTier 配置文件路径".to_string()));
    }
    let cfg_name = cfg.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if !cfg_name.eq_ignore_ascii_case("runtime.toml") {
        return Err(AppError::Elevation("仅允许加载 runtime.toml".to_string()));
    }
    let cfg_meta = std::fs::symlink_metadata(cfg)
        .map_err(|_| AppError::Elevation(format!("EasyTier 配置文件不存在: {}", req.config_path)))?;
    if cfg_meta.file_type().is_symlink() || !cfg_meta.file_type().is_file() {
        return Err(AppError::Elevation("拒绝加载符号链接 runtime.toml".to_string()));
    }
    if uuid::Uuid::parse_str(req.machine_id.trim()).is_err() {
        return Err(AppError::Elevation("非法的 EasyTier machine_id".to_string()));
    }
    if req.rpc_port < 1024 {
        return Err(AppError::Elevation("EasyTier RPC 端口必须 >= 1024".to_string()));
    }
    Ok(())
}

/// 绑定到 Win32 Job Object（JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE），确保宿主退出或崩溃时内核自动清理 easytier-core.exe
#[cfg(windows)]
struct KillOnCloseJob {
    handle: windows::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for KillOnCloseJob {}

#[cfg(windows)]
impl KillOnCloseJob {
    fn new_and_assign(child: &Child) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        unsafe {
            let job = CreateJobObjectW(None, None).ok()?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .is_err()
            {
                let _ = CloseHandle(job);
                return None;
            }
            let proc_handle = HANDLE(child.as_raw_handle() as *mut _);
            if AssignProcessToJobObject(job, proc_handle).is_err() {
                let _ = CloseHandle(job);
                return None;
            }
            Some(Self { handle: job })
        }
    }
}

#[cfg(windows)]
impl Drop for KillOnCloseJob {
    fn drop(&mut self) {
        use windows::Win32::Foundation::CloseHandle;
        unsafe {
            if !self.handle.is_invalid() {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

fn spawn_easytier_core_process(req: &EasyTierSupervisorLaunch) -> AppResult<Child> {
    let exe = PathBuf::from(&req.exe_path);
    let work_dir = exe
        .parent()
        .ok_or_else(|| AppError::Other("easytier-core.exe 缺少父目录".to_string()))?;

    let mut cmd = Command::new(&exe);
    cmd.current_dir(work_dir)
        .args([
            "-c",
            &req.config_path,
            "--machine-id",
            &req.machine_id,
            "-r",
            &format!("127.0.0.1:{}", req.rpc_port),
            "--rpc-portal-whitelist",
            "127.0.0.1/32",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    cmd.spawn()
        .map_err(|e| AppError::Other(format!("启动 easytier-core.exe 失败: {e}")))
}

enum ActiveEasyTier {
    Direct {
        child: Child,
        #[cfg(windows)]
        _job: Option<KillOnCloseJob>,
        config_path: PathBuf,
    },
    ElevatedSupervisor {
        stop_tx: Option<std::sync::mpsc::SyncSender<()>>,
        join_handle: Option<std::thread::JoinHandle<()>>,
        config_path: PathBuf,
    },
}

struct RunnerState {
    active: Option<ActiveEasyTier>,
    last_error: Option<String>,
}

pub struct ManagedEasyTierRunner {
    inner: Mutex<RunnerState>,
}

impl Default for ManagedEasyTierRunner {
    fn default() -> Self {
        Self {
            inner: Mutex::new(RunnerState {
                active: None,
                last_error: None,
            }),
        }
    }
}

impl ManagedEasyTierRunner {
    pub fn is_running(&self) -> bool {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match st.active.as_mut() {
            Some(ActiveEasyTier::Direct { child, .. }) => match child.try_wait() {
                Ok(None) => true,
                _ => {
                    st.active = None;
                    false
                }
            },
            Some(ActiveEasyTier::ElevatedSupervisor { join_handle, .. }) => {
                if let Some(h) = join_handle.as_ref() {
                    if h.is_finished() {
                        if let Some(done) = join_handle.take() {
                            let _ = done.join();
                        }
                        st.active = None;
                        return false;
                    }
                    true
                } else {
                    st.active = None;
                    false
                }
            }
            None => false,
        }
    }

    pub fn is_elevated_supervisor(&self) -> bool {
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        matches!(st.active, Some(ActiveEasyTier::ElevatedSupervisor { .. }))
    }

    pub fn last_error(&self) -> Option<String> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_error
            .clone()
    }

    /// 启动内置 EasyTier 绿色引擎：
    /// - 当前进程已是管理员时直接子进程托管（Job Object 自动清理，无 UAC）；
    /// - 普通用户态运行时通过单次 UAC 拉起轻量提权监督进程，通过受限命名管道实现零 UAC 停止与崩溃自动销毁。
    pub fn start(
        &self,
        core_exe: &Path,
        cfg: &EasyTierConfig,
        hostname: &str,
    ) -> AppResult<()> {
        self.stop();

        let secret = load_network_secret()?.ok_or_else(|| {
            AppError::Config("尚未设置 EasyTier 组网房间密钥，请先填写或生成房间口令".to_string())
        })?;
        let toml_text = render_easytier_toml(cfg, &secret, hostname)?;
        let cfg_path = runtime_config_path();
        write_restricted_secret_file(&cfg_path, toml_text.as_bytes())?;

        let machine_id = load_or_create_machine_id()?;
        let launch = EasyTierSupervisorLaunch {
            exe_path: core_exe.to_string_lossy().to_string(),
            config_path: cfg_path.to_string_lossy().to_string(),
            machine_id,
            rpc_port: cfg.rpc_port,
        };
        validate_supervisor_launch(&launch)?;

        let res = if crate::elevate::is_current_process_elevated() {
            let child = spawn_easytier_core_process(&launch)?;
            #[cfg(windows)]
            let job = KillOnCloseJob::new_and_assign(&child);
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.active = Some(ActiveEasyTier::Direct {
                child,
                #[cfg(windows)]
                _job: job,
                config_path: cfg_path,
            });
            st.last_error = None;
            Ok(())
        } else {
            self.start_via_elevated_supervisor(launch, cfg_path)
        };

        if let Err(ref e) = res {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.last_error = Some(e.to_string());
        }
        res
    }

    #[cfg(windows)]
    fn start_via_elevated_supervisor(
        &self,
        launch: EasyTierSupervisorLaunch,
        cfg_path: PathBuf,
    ) -> AppResult<()> {
        use std::sync::mpsc;
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        use windows::core::{w, HSTRING};
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
        use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

        let exe = std::env::current_exe()?;
        let pipe_name = format!(r"\\.\pipe\rhinelink-et-{}", uuid::Uuid::new_v4().simple());
        let token = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let payload_line = format!("{}\n", serde_json::to_string(&launch)?);

        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let (ack_tx, ack_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let (stop_tx, stop_rx) = mpsc::sync_channel::<()>(1);

        let pipe_for_srv = pipe_name.clone();
        let expected_token = token.clone();

        let join_handle = std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                    let _ = ack_tx.send(Err(e.to_string()));
                    return;
                }
            };

            rt.block_on(async move {
                let server = match crate::elevate::create_restricted_named_pipe(&pipe_for_srv) {
                    Ok(s) => {
                        let _ = ready_tx.send(Ok(()));
                        s
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e.clone()));
                        let _ = ack_tx.send(Err(e));
                        return;
                    }
                };

                // 等待 UAC 提权后的监督进程连接（45 秒超时）
                let conn = tokio::time::timeout(
                    std::time::Duration::from_secs(45),
                    server.connect(),
                )
                .await;
                if let Err(_) | Ok(Err(_)) = conn {
                    let _ = ack_tx.send(Err("等待 EasyTier 提权监督进程连接超时或被取消".to_string()));
                    return;
                }

                let mut reader = BufReader::new(server);
                let mut tok_line = String::new();
                let tok_ok = tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    (&mut reader).take(256).read_line(&mut tok_line),
                )
                .await;
                if tok_ok.is_err() || tok_line.trim() != expected_token {
                    let _ = ack_tx.send(Err("EasyTier 托管管道握手令牌校验失败".to_string()));
                    return;
                }

                let mut server = reader.into_inner();
                if let Err(e) = server.write_all(payload_line.as_bytes()).await {
                    let _ = ack_tx.send(Err(format!("发送 EasyTier 启动配置失败: {e}")));
                    return;
                }
                let _ = server.flush().await;

                // 读取监督进程启动结果 ACK
                let mut ack_reader = BufReader::new(server);
                let mut ack_line = String::new();
                let ack_res = tokio::time::timeout(
                    std::time::Duration::from_secs(15),
                    (&mut ack_reader).take(2048).read_line(&mut ack_line),
                )
                .await;
                let ack_parsed = ack_res
                    .ok()
                    .and_then(|r| r.ok())
                    .and_then(|_| serde_json::from_str::<SupervisorAck>(ack_line.trim()).ok());

                match ack_parsed {
                    Some(ack) if ack.ok => {
                        let _ = ack_tx.send(Ok(()));
                    }
                    Some(ack) => {
                        let _ = ack_tx.send(Err(
                            ack.error.unwrap_or_else(|| "启动 easytier-core.exe 失败".to_string())
                        ));
                        return;
                    }
                    None => {
                        let _ = ack_tx.send(Err("未收到 EasyTier 监督进程确认响应".to_string()));
                        return;
                    }
                }

                let mut server = ack_reader.into_inner();
                // 保持命名管道长连接，直到 RhineLink 主动要求停止或监督进程异常断开
                let (async_stop_tx, mut async_stop_rx) = tokio::sync::oneshot::channel::<()>();
                std::thread::spawn(move || {
                    let _ = stop_rx.recv();
                    let _ = async_stop_tx.send(());
                });

                let mut eof_buf = [0u8; 32];
                tokio::select! {
                    _ = &mut async_stop_rx => {
                        let _ = server.write_all(b"stop\n").await;
                        let _ = server.flush().await;
                    }
                    _ = server.read(&mut eof_buf) => {}
                }
            });
        });

        match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                let _ = stop_tx.try_send(());
                let _ = join_handle.join();
                return Err(AppError::Elevation(e));
            }
            Err(_) => {
                let _ = stop_tx.try_send(());
                let _ = join_handle.join();
                return Err(AppError::Elevation("创建 EasyTier 托管命名管道超时".to_string()));
            }
        }

        let file_h = HSTRING::from(exe.as_os_str());
        let params_h = HSTRING::from(format!("--elevated-easytier-pipe {pipe_name} {token}"));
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
            let _ = stop_tx.try_send(());
            let _ = join_handle.join();
            let _ = secure_wipe_and_remove(&cfg_path);
            return Err(AppError::Elevation(
                "启动 EasyTier 虚拟网卡需要管理员授权（UAC 已被取消）".to_string(),
            ));
        }
        unsafe {
            if !sei.hProcess.is_invalid() {
                let _ = CloseHandle(sei.hProcess);
            }
        }

        match ack_rx.recv_timeout(std::time::Duration::from_secs(30)) {
            Ok(Ok(())) => {
                let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                st.active = Some(ActiveEasyTier::ElevatedSupervisor {
                    stop_tx: Some(stop_tx),
                    join_handle: Some(join_handle),
                    config_path: cfg_path,
                });
                st.last_error = None;
                Ok(())
            }
            Ok(Err(e)) => {
                let _ = stop_tx.try_send(());
                let _ = join_handle.join();
                let _ = secure_wipe_and_remove(&cfg_path);
                Err(AppError::Elevation(e))
            }
            Err(_) => {
                let _ = stop_tx.try_send(());
                let _ = join_handle.join();
                let _ = secure_wipe_and_remove(&cfg_path);
                Err(AppError::Elevation("等待 EasyTier 启动超时".to_string()))
            }
        }
    }

    #[cfg(not(windows))]
    fn start_via_elevated_supervisor(
        &self,
        _launch: EasyTierSupervisorLaunch,
        _cfg_path: PathBuf,
    ) -> AppResult<()> {
        Err(AppError::Elevation("当前平台不支持 Windows UAC 托管".to_string()))
    }

    pub fn stop(&self) {
        let taken = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.active.take()
        };
        match taken {
            Some(ActiveEasyTier::Direct {
                mut child,
                #[cfg(windows)]
                _job,
                config_path,
            }) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = secure_wipe_and_remove(&config_path);
            }
            Some(ActiveEasyTier::ElevatedSupervisor {
                stop_tx,
                join_handle,
                config_path,
            }) => {
                if let Some(tx) = stop_tx {
                    let _ = tx.try_send(());
                }
                if let Some(h) = join_handle {
                    let _ = h.join();
                }
                let _ = secure_wipe_and_remove(&config_path);
            }
            None => {}
        }
    }
}

impl Drop for ManagedEasyTierRunner {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 提权监督进程入口：`rhinelink.exe --elevated-easytier-pipe \\.\pipe\rhinelink-et-... <token>`
/// 校验管道服务端为当前 RhineLink 进程 -> 启动 easytier-core.exe 并挂入 KillOnClose Job Object ->
/// 监听停止指令或父进程断开后立即清理并退出。
#[cfg(windows)]
pub fn run_elevated_easytier_supervisor(pipe_name: &str, token: &str) -> AppResult<()> {
    use std::fs::OpenOptions;
    use std::io::{BufRead, BufReader, Write};

    validate_supervisor_pipe_name(pipe_name)?;
    if token.len() < 16 || token.len() > 128 || !token.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(AppError::Elevation("非法的 EasyTier 托管握手令牌".to_string()));
    }

    let mut last_err = None;
    let mut pipe_file = None;
    for _ in 0..30 {
        match OpenOptions::new().read(true).write(true).open(pipe_name) {
            Ok(f) => {
                pipe_file = Some(f);
                break;
            }
            Err(e) => {
                last_err = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
    let mut file = pipe_file.ok_or_else(|| {
        AppError::Elevation(format!("无法连接 EasyTier 托管管道: {:?}", last_err))
    })?;

    crate::elevate::verify_pipe_server_is_rhinelink(&file)?;

    file.write_all(format!("{token}\n").as_bytes())?;
    file.flush()?;

    let mut reader = BufReader::new(file.try_clone()?);
    let mut launch_line = String::new();
    let n = reader.read_line(&mut launch_line)?;
    if n == 0 {
        return Err(AppError::Elevation("EasyTier 托管管道提前关闭".to_string()));
    }

    let launch: EasyTierSupervisorLaunch = serde_json::from_str(launch_line.trim())
        .map_err(|e| AppError::Elevation(format!("解析 EasyTier 启动参数失败: {e}")))?;

    if let Err(e) = validate_supervisor_launch(&launch) {
        let ack = SupervisorAck {
            ok: false,
            pid: None,
            error: Some(e.to_string()),
        };
        let _ = file.write_all(format!("{}\n", serde_json::to_string(&ack)?).as_bytes());
        let _ = file.flush();
        return Err(e);
    }

    let mut child = match spawn_easytier_core_process(&launch) {
        Ok(c) => c,
        Err(e) => {
            let ack = SupervisorAck {
                ok: false,
                pid: None,
                error: Some(e.to_string()),
            };
            let _ = file.write_all(format!("{}\n", serde_json::to_string(&ack)?).as_bytes());
            let _ = file.flush();
            return Err(e);
        }
    };

    let _job = KillOnCloseJob::new_and_assign(&child);
    let ack = SupervisorAck {
        ok: true,
        pid: Some(child.id()),
        error: None,
    };
    file.write_all(format!("{}\n", serde_json::to_string(&ack)?).as_bytes())?;
    file.flush()?;

    // 阻塞等待父进程发送 stop 指令或管道因父进程退出而断开
    let mut cmd_line = String::new();
    let _ = reader.read_line(&mut cmd_line);

    let _ = child.kill();
    let _ = child.wait();
    let _ = secure_wipe_and_remove(Path::new(&launch.config_path));
    Ok(())
}

#[cfg(not(windows))]
pub fn run_elevated_easytier_supervisor(_pipe_name: &str, _token: &str) -> AppResult<()> {
    Err(AppError::Elevation("仅支持 Windows 平台".to_string()))
}
