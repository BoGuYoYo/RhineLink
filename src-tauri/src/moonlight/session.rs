use crate::client::agent_client::AgentClient;
use crate::client::ws::ClientWsController;
use crate::clipboard::ClipboardSyncHandle;
use crate::display::primary_display_resolution;
use crate::error::{AppError, AppResult};
use crate::moonlight::args::{
    build_quit_args, build_stream_args, decode_console_output, resolve_effective_host_app,
    translate_moonlight_error,
};
use crate::moonlight::pair::{auto_pair_host, query_moonlight_pair_state, MoonlightPairCheck};
use crate::power::set_keep_awake;
use crate::profiles::Profile;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::{oneshot, watch};

const MAX_STREAM_LOG_TAIL_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Idle,
    Pairing,
    Starting,
    Streaming,
    Ending,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub state: SessionState,
    pub host_ip: Option<String>,
    pub host_name: Option<String>,
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    pub app_name: Option<String>,
    pub started_at: Option<String>,
    pub connect_ms: Option<u64>,
    pub pid: Option<u32>,
    pub last_error: Option<String>,
}

impl Default for SessionSnapshot {
    fn default() -> Self {
        Self {
            state: SessionState::Idle,
            host_ip: None,
            host_name: None,
            profile_id: None,
            profile_name: None,
            app_name: None,
            started_at: None,
            connect_ms: None,
            pid: None,
            last_error: None,
        }
    }
}

#[derive(Default)]
struct SessionInner {
    snapshot: SessionSnapshot,
    generation: u64,
    cancel_tx: Option<watch::Sender<bool>>,
    /// 直接向正在运行的子进程监控任务发送终止信号，确保进程通过 Child::kill() 被彻底清理
    kill_tx: Option<oneshot::Sender<oneshot::Sender<()>>>,
}

pub struct SessionManager {
    inner: Arc<Mutex<SessionInner>>,
    ws_ctrl: Arc<ClientWsController>,
}

impl Default for SessionManager {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(SessionInner::default())),
            ws_ctrl: Arc::new(ClientWsController::default()),
        }
    }
}

/// 并发持续排空 Moonlight 子进程的 stdout/stderr，避免 Windows 4 KiB 管道满后阻塞 Moonlight 导致串流冻结，
/// 同时仅保留尾部 64 KiB 用于错误诊断防止无限增长内存。
async fn drain_pipe_tail<R: tokio::io::AsyncRead + Unpin>(mut reader: R) -> Vec<u8> {
    let mut ring = Vec::new();
    let mut buf = [0u8; 4096];
    while let Ok(n) = reader.read(&mut buf).await {
        if n == 0 {
            break;
        }
        if n >= MAX_STREAM_LOG_TAIL_BYTES {
            ring.clear();
            ring.extend_from_slice(&buf[n - MAX_STREAM_LOG_TAIL_BYTES..n]);
        } else {
            let overflow = ring.len().saturating_add(n).saturating_sub(MAX_STREAM_LOG_TAIL_BYTES);
            if overflow > 0 {
                ring.drain(..overflow);
            }
            ring.extend_from_slice(&buf[..n]);
        }
    }
    ring
}

impl SessionManager {
    pub fn current(&self) -> SessionSnapshot {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot
            .clone()
    }

    fn emit_snapshot(app: &Option<AppHandle>, snap: &SessionSnapshot) {
        if let Some(a) = app {
            let _ = a.emit("session://state", snap);
        }
    }

    /// 原子 CAS 抢占会话启动权：在任何 `.await` 发生前把状态从 Idle 改为 Pairing/Starting，
    /// 并创建可立即唤醒中止网络/配对请求的 `watch` 取消通道。
    fn try_begin_session(
        &self,
        initial_state: SessionState,
        host_ip: &str,
        host_name: &str,
        profile: &Profile,
        app_handle: &Option<AppHandle>,
    ) -> AppResult<(u64, watch::Receiver<bool>)> {
        let (gen, cancel_rx, snap) = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if g.snapshot.state != SessionState::Idle {
                return Err(AppError::Moonlight(
                    "已有正在进行的串流会话，请先结束当前会话".to_string(),
                ));
            }
            g.generation += 1;
            let gen = g.generation;
            let (cancel_tx, cancel_rx) = watch::channel(false);
            g.cancel_tx = Some(cancel_tx);
            g.kill_tx = None;
            g.snapshot = SessionSnapshot {
                state: initial_state,
                host_ip: Some(host_ip.to_string()),
                host_name: Some(host_name.to_string()),
                profile_id: Some(profile.id.clone()),
                profile_name: Some(profile.name.clone()),
                app_name: Some(profile.host_app.clone()),
                started_at: None,
                connect_ms: None,
                pid: None,
                last_error: None,
            };
            (gen, cancel_rx, g.snapshot.clone())
        };

        Self::emit_snapshot(app_handle, &snap);
        Ok((gen, cancel_rx))
    }

    fn rollback_if_gen(&self, gen: u64, err_msg: Option<String>, app_handle: &Option<AppHandle>) {
        let snap = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if g.generation != gen {
                return;
            }
            g.cancel_tx = None;
            g.kill_tx = None;
            g.snapshot = SessionSnapshot {
                state: SessionState::Idle,
                last_error: err_msg,
                ..Default::default()
            };
            g.snapshot.clone()
        };
        Self::emit_snapshot(app_handle, &snap);
    }

    fn update_if_gen(
        &self,
        gen: u64,
        app: &Option<AppHandle>,
        mutate: impl FnOnce(&mut SessionSnapshot),
    ) -> bool {
        let snap = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if g.generation != gen {
                return false;
            }
            mutate(&mut g.snapshot);
            g.snapshot.clone()
        };
        Self::emit_snapshot(app, &snap);
        true
    }

    /// 将已 spawn 的子进程原子绑定到当前代号 `gen`。
    /// 1. 若在 spawn 期间 `stop_session` 已递增 generation，则立即 kill + wait 清理子进程，杜绝孤儿进程；
    /// 2. 绑定后在锁内统一开启 keep_awake/clipboard/WS，避免 `stop_session` 穿插导致“复活僵尸态”；
    /// 3. 并发排空 stdout/stderr 管道，彻底杜绝 Windows 4 KiB 管道满死锁；
    /// 4. 监控任务退出清理严格检查 `g.generation == gen`，绝不误伤后续新启动的会话。
    #[allow(clippy::too_many_arguments)]
    async fn attach_or_kill_spawned_child(
        &self,
        gen: u64,
        mut child: tokio::process::Child,
        connect_ms: u64,
        keep_awake: bool,
        clipboard: Arc<ClipboardSyncHandle>,
        clipboard_mode: String,
        agent_client: Option<AgentClient>,
        host_ip: String,
        agent_port: u16,
        app_handle: Option<AppHandle>,
    ) -> AppResult<SessionSnapshot> {
        let pid = child.id();
        let (kill_tx, mut kill_rx) = oneshot::channel::<oneshot::Sender<()>>();

        let attached_snap = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let cancelled = g
                .cancel_tx
                .as_ref()
                .map(|tx| *tx.borrow())
                .unwrap_or(false);
            if g.generation != gen || cancelled {
                None
            } else {
                g.kill_tx = Some(kill_tx);
                g.snapshot.state = SessionState::Streaming;
                g.snapshot.started_at = Some(Utc::now().to_rfc3339());
                g.snapshot.connect_ms = Some(connect_ms);
                g.snapshot.pid = pid;

                // 在同一把锁的保护下激活副作用，确保若随后发生 stop_session 必定严格排在其后执行
                if keep_awake {
                    let _ = set_keep_awake(true);
                }
                clipboard.set_active(clipboard_mode != "off");
                if let Some(client) = agent_client {
                    self.ws_ctrl.connect(
                        client,
                        host_ip,
                        agent_port,
                        clipboard.clone(),
                        clipboard_mode,
                        app_handle.clone(),
                    );
                }
                Some(g.snapshot.clone())
            }
        };

        let Some(snap) = attached_snap else {
            // 在 spawn 完成前会话已被取消：立即杀死并回收子进程，绝不产生孤儿进程
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(AppError::Moonlight("会话启动已被取消".to_string()));
        };

        Self::emit_snapshot(&app_handle, &snap);

        // 立即启动并发管道排空任务，防止 Moonlight 日志超过 4 KiB 时阻塞卡死画面
        let stdout_task = child
            .stdout
            .take()
            .map(|s| tokio::spawn(drain_pipe_tail(s)));
        let stderr_task = child
            .stderr
            .take()
            .map(|s| tokio::spawn(drain_pipe_tail(s)));

        let inner_ref = self.inner.clone();
        let ws_ref = self.ws_ctrl.clone();
        let app_ref = app_handle.clone();
        tokio::spawn(async move {
            tokio::select! {
                done_reply = &mut kill_rx => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    if let Some(h) = stdout_task { h.abort(); }
                    if let Some(h) = stderr_task { h.abort(); }
                    if let Ok(reply) = done_reply {
                        let _ = reply.send(());
                    }
                }
                status_res = child.wait() => {
                    let stdout_buf = match stdout_task {
                        Some(h) => tokio::time::timeout(Duration::from_secs(2), h)
                            .await
                            .ok()
                            .and_then(|r| r.ok())
                            .unwrap_or_default(),
                        None => Vec::new(),
                    };
                    let stderr_buf = match stderr_task {
                        Some(h) => tokio::time::timeout(Duration::from_secs(2), h)
                            .await
                            .ok()
                            .and_then(|r| r.ok())
                            .unwrap_or_default(),
                        None => Vec::new(),
                    };

                    let err_msg = match status_res {
                        Ok(st) if st.success() => None,
                        Ok(st) => {
                            let combined = format!(
                                "{}\n{}",
                                decode_console_output(&stdout_buf),
                                decode_console_output(&stderr_buf)
                            );
                            Some(translate_moonlight_error(st.code(), &combined))
                        }
                        Err(e) => Some(format!("监控 Moonlight 进程异常: {e}")),
                    };

                    // 严格检查 generation == gen 后再断开共享副作用，绝不误杀已启动的新会话
                    let next = {
                        let mut g = inner_ref.lock().unwrap_or_else(|e| e.into_inner());
                        if g.generation != gen {
                            None
                        } else {
                            ws_ref.disconnect();
                            clipboard.set_active(false);
                            let _ = set_keep_awake(false);
                            g.cancel_tx = None;
                            g.kill_tx = None;
                            g.snapshot = SessionSnapshot {
                                state: SessionState::Idle,
                                last_error: err_msg,
                                ..Default::default()
                            };
                            Some(g.snapshot.clone())
                        }
                    };
                    if let Some(s) = next {
                        Self::emit_snapshot(&app_ref, &s);
                    }
                }
            }
        });

        Ok(snap)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start_session(
        &self,
        moonlight_exe: PathBuf,
        agent_client: AgentClient,
        clipboard: Arc<ClipboardSyncHandle>,
        clipboard_mode: String,
        host_ip: String,
        host_name: String,
        agent_port: u16,
        profile: Profile,
        auto_pair: bool,
        app_handle: Option<AppHandle>,
    ) -> AppResult<SessionSnapshot> {
        if !moonlight_exe.is_file() {
            return Err(AppError::Moonlight(format!(
                "未找到 Moonlight 可执行文件: {}",
                moonlight_exe.display()
            )));
        }

        // 先校验参数再抢占状态机，防止非法参数触发无谓状态抖动
        let native_res = primary_display_resolution();
        let _ = build_stream_args(&host_ip, &profile, native_res)?;

        let initial_state = if auto_pair {
            SessionState::Pairing
        } else {
            SessionState::Starting
        };
        let (gen, mut cancel_rx) =
            self.try_begin_session(initial_state, &host_ip, &host_name, &profile, &app_handle)?;

        let t0 = Instant::now();
        let local_name =
            std::env::var("COMPUTERNAME").unwrap_or_else(|_| "RhineLink-PC".to_string());

        // 1. 先执行无头 Moonlight 配对探测（~300ms）：
        //    - 已配对：直接获取真实可用应用列表，跳过多余配对流程；
        //    - 未配对：绝不盲目启动 `Moonlight stream`（否则直接弹出「计算机尚未配对」），
        //      而是检查互信并自动免 PIN 配对，或在无法自动配对时返回结构化引导错误码。
        let pair_check = tokio::select! {
            _ = cancel_rx.changed() => {
                self.rollback_if_gen(gen, None, &app_handle);
                return Err(AppError::Moonlight("连接已被用户取消".to_string()));
            }
            res = query_moonlight_pair_state(&moonlight_exe, &host_ip) => res,
        };

        let available_apps: Vec<String> = match pair_check {
            MoonlightPairCheck::Paired(apps) => apps,
            MoonlightPairCheck::Unreachable(reason) => {
                self.rollback_if_gen(gen, Some(reason.clone()), &app_handle);
                return Err(AppError::Moonlight(reason));
            }
            MoonlightPairCheck::NotPaired => {
                if !auto_pair {
                    let msg =
                        "NEED_MANUAL_PAIR:该主机尚未与本机 Moonlight 配对，请先完成一次性配对"
                            .to_string();
                    self.rollback_if_gen(gen, Some(msg.clone()), &app_handle);
                    return Err(AppError::Moonlight(msg));
                }

                let hello_res = tokio::select! {
                    _ = cancel_rx.changed() => {
                        self.rollback_if_gen(gen, None, &app_handle);
                        return Err(AppError::Moonlight("连接已被用户取消".to_string()));
                    }
                    res = agent_client.hello(&host_ip, agent_port) => res,
                };

                match hello_res {
                    Ok(hello) if hello.trusted => {
                        let pair_res = tokio::select! {
                            _ = cancel_rx.changed() => {
                                self.rollback_if_gen(gen, None, &app_handle);
                                return Err(AppError::Moonlight("连接已被用户取消".to_string()));
                            }
                            res = auto_pair_host(
                                &moonlight_exe,
                                &agent_client,
                                &host_ip,
                                agent_port,
                                &local_name,
                            ) => res,
                        };
                        match pair_res {
                            Ok(apps) => apps,
                            Err(e) => {
                                let msg = format!("NEED_PAIR_HOST_UNREADY:{e}");
                                self.rollback_if_gen(gen, Some(msg.clone()), &app_handle);
                                return Err(AppError::Moonlight(msg));
                            }
                        }
                    }
                    Ok(_) => {
                        let msg = "NEED_TRUST_OR_PAIR:该主机尚未与本机建立互信，无法自动免 PIN 配对。请点击「立即互信」在被控端批准，或使用「手动 4 位 PIN 配对」。".to_string();
                        self.rollback_if_gen(gen, Some(msg.clone()), &app_handle);
                        return Err(AppError::Auth(msg));
                    }
                    Err(_) => {
                        let msg = "NEED_MANUAL_PAIR:该主机尚未与本机 Moonlight 配对（且未连上被控端 RhineLink Host 控制服务），请使用「手动 4 位 PIN 配对」完成一次性配对。".to_string();
                        self.rollback_if_gen(gen, Some(msg.clone()), &app_handle);
                        return Err(AppError::Moonlight(msg));
                    }
                }
            }
        };

        if *cancel_rx.borrow() {
            self.rollback_if_gen(gen, None, &app_handle);
            return Err(AppError::Moonlight("连接已被用户取消".to_string()));
        }

        // 2. 根据被控端实际发布的应用列表自动解析目标应用（如宿主机仅有 "Desktop" 则自动回退，不再报找不到 RL·Desktop）
        let effective_app = resolve_effective_host_app(&profile.host_app, &available_apps);
        let mut effective_profile = profile.clone();
        if effective_app != effective_profile.host_app {
            tracing::info!(
                "被控端未同步「{}」，已自动回退至可用应用「{}」",
                effective_profile.host_app,
                effective_app
            );
            effective_profile.host_app = effective_app.clone();
        }
        let args = match build_stream_args(&host_ip, &effective_profile, native_res) {
            Ok(a) => a,
            Err(e) => {
                self.rollback_if_gen(gen, Some(e.to_string()), &app_handle);
                return Err(e);
            }
        };

        if !self.update_if_gen(gen, &app_handle, |s| {
            s.state = SessionState::Starting;
            s.app_name = Some(effective_app);
        }) {
            return Err(AppError::Moonlight("会话已被取消或覆盖".to_string()));
        }

        tracing::info!("启动 Moonlight: {} {}", moonlight_exe.display(), args.join(" "));

        let mut cmd = Command::new(&moonlight_exe);
        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let msg = format!("启动 Moonlight 失败: {e}");
                self.rollback_if_gen(gen, Some(msg.clone()), &app_handle);
                return Err(AppError::Moonlight(msg));
            }
        };

        let connect_ms = t0.elapsed().as_millis() as u64;
        self.attach_or_kill_spawned_child(
            gen,
            child,
            connect_ms,
            profile.keep_awake,
            clipboard,
            clipboard_mode,
            Some(agent_client),
            host_ip,
            agent_port,
            app_handle,
        )
        .await
    }

    pub async fn stop_session(
        &self,
        moonlight_exe: Option<PathBuf>,
        quit_remote_app: bool,
        clipboard: Option<&Arc<ClipboardSyncHandle>>,
        app_handle: Option<AppHandle>,
    ) -> AppResult<()> {
        let (stop_gen, host_ip, kill_tx, ending_snap) = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if g.snapshot.state == SessionState::Idle && g.kill_tx.is_none() {
                return Ok(());
            }
            if let Some(tx) = g.cancel_tx.take() {
                let _ = tx.send(true);
            }
            // 递增代号：任何正在 spawn 中的 start_session 均会检测到代号失配并立即 kill 子进程
            g.generation += 1;
            let stop_gen = g.generation;
            let kill_tx = g.kill_tx.take();
            let ip = g.snapshot.host_ip.clone();
            g.snapshot.state = SessionState::Ending;

            // 在同一把锁内断开 WS/剪贴板/防休眠，避免与下一代会话交错
            self.ws_ctrl.disconnect();
            if let Some(cb) = clipboard {
                cb.set_active(false);
            }
            let _ = set_keep_awake(false);

            (stop_gen, ip, kill_tx, Some(g.snapshot.clone()))
        };

        if let Some(s) = ending_snap {
            Self::emit_snapshot(&app_handle, &s);
        }

        // 通过句柄直接终止并等待 monitor 回收子进程（不使用容易命中复用 PID 的 taskkill）
        if let Some(tx) = kill_tx {
            let (done_tx, done_rx) = oneshot::channel();
            if tx.send(done_tx).is_ok() {
                let _ = tokio::time::timeout(Duration::from_secs(3), done_rx).await;
            }
        }

        if quit_remote_app {
            if let (Some(exe), Some(ip)) = (moonlight_exe, host_ip) {
                if exe.is_file() {
                    if let Ok(quit_args) = build_quit_args(&ip) {
                        let mut qcmd = Command::new(exe);
                        qcmd.args(&quit_args).kill_on_drop(true);
                        #[cfg(windows)]
                        qcmd.creation_flags(0x0800_0000);
                        let _ = tokio::time::timeout(Duration::from_secs(5), qcmd.output()).await;
                    }
                }
            }
        }

        let idle_opt = {
            let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if g.generation == stop_gen {
                g.snapshot = SessionSnapshot::default();
                Some(g.snapshot.clone())
            } else {
                None
            }
        };
        if let Some(idle) = idle_opt {
            Self::emit_snapshot(&app_handle, &idle);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::builtin_profiles;

    #[test]
    fn concurrent_begin_session_allows_only_one_winner() {
        let mgr = Arc::new(SessionManager::default());
        let profile = builtin_profiles().into_iter().next().unwrap();

        let mut handles = Vec::new();
        for i in 0..8 {
            let m = mgr.clone();
            let p = profile.clone();
            handles.push(std::thread::spawn(move || {
                m.try_begin_session(
                    SessionState::Pairing,
                    &format!("100.64.0.{}", 10 + i),
                    "Host",
                    &p,
                    &None,
                )
                .is_ok()
            }));
        }

        let winners = handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .filter(|&ok| ok)
            .count();
        assert_eq!(winners, 1);
        assert_eq!(mgr.current().state, SessionState::Pairing);
    }

    #[tokio::test]
    async fn stop_during_starting_kills_newly_spawned_child_no_orphan() {
        let mgr = SessionManager::default();
        let profile = builtin_profiles().into_iter().next().unwrap();
        let (gen, _rx) = mgr
            .try_begin_session(
                SessionState::Starting,
                "100.64.0.10",
                "Host",
                &profile,
                &None,
            )
            .unwrap();

        // 模拟在 Starting 状态、子进程尚未写入 pid 时收到 stop_session
        mgr.stop_session(None, false, None, None).await.unwrap();
        assert_eq!(mgr.current().state, SessionState::Idle);

        // 此时 spawn 才返回：attach_or_kill_spawned_child 必须检测 generation 失配并立即 kill 该子进程
        #[cfg(windows)]
        let child = Command::new("cmd")
            .args(["/C", "ping", "-n", "15", "127.0.0.1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn dummy child");
        #[cfg(not(windows))]
        let child = Command::new("sleep").arg("15").spawn().unwrap();

        let pid = child.id().expect("child pid");
        let cb = ClipboardSyncHandle::new(None);
        let res = mgr
            .attach_or_kill_spawned_child(
                gen,
                child,
                10,
                true,
                cb,
                "off".to_string(),
                None,
                "100.64.0.10".to_string(),
                47100,
                None,
            )
            .await;

        assert!(res.is_err());
        assert_eq!(mgr.current().state, SessionState::Idle);

        // 校验操作系统中不再存在该 PID（已被彻底杀死并 wait 回收）
        let mut sys = sysinfo::System::new();
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        assert!(
            sys.process(sysinfo::Pid::from_u32(pid)).is_none(),
            "PID {pid} 不应残留为孤儿进程"
        );
    }
}
