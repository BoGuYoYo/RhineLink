use crate::client::agent_client::AgentClient;
use crate::client::ws::ClientWsController;
use crate::clipboard::ClipboardSyncHandle;
use crate::display::primary_display_resolution;
use crate::error::{AppError, AppResult};
use crate::moonlight::args::{build_quit_args, build_stream_args, translate_moonlight_error};
use crate::moonlight::pair::auto_pair_host;
use crate::power::set_keep_awake;
use crate::profiles::Profile;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::oneshot;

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
    cancel_flag: Option<Arc<AtomicBool>>,
    /// 直接向正在运行的子进程监控任务发送终止信号，确保进程通过 Child::kill() 被彻底清理
    kill_tx: Option<oneshot::Sender<()>>,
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

impl SessionManager {
    pub fn current(&self) -> SessionSnapshot {
        self.inner.lock().unwrap().snapshot.clone()
    }

    fn emit_snapshot(app: &Option<AppHandle>, snap: &SessionSnapshot) {
        if let Some(a) = app {
            let _ = a.emit("session://state", snap);
        }
    }

    /// 原子 CAS 抢占会话启动权：在任何 `.await` 发生前把状态从 Idle 改为 Pairing/Starting，
    /// 彻底杜绝并发调用同时拉起多个 Moonlight 子进程。
    fn try_begin_session(
        &self,
        initial_state: SessionState,
        host_ip: &str,
        host_name: &str,
        profile: &Profile,
        app_handle: &Option<AppHandle>,
    ) -> AppResult<(u64, Arc<AtomicBool>)> {
        let (gen, cancel_flag, snap) = {
            let mut g = self.inner.lock().unwrap();
            if g.snapshot.state != SessionState::Idle {
                return Err(AppError::Moonlight(
                    "已有正在进行的串流会话，请先结束当前会话".to_string(),
                ));
            }
            g.generation += 1;
            let gen = g.generation;
            let cancel_flag = Arc::new(AtomicBool::new(false));
            g.cancel_flag = Some(cancel_flag.clone());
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
            (gen, cancel_flag, g.snapshot.clone())
        };

        Self::emit_snapshot(app_handle, &snap);
        Ok((gen, cancel_flag))
    }

    fn rollback_if_gen(&self, gen: u64, err_msg: Option<String>, app_handle: &Option<AppHandle>) {
        let snap = {
            let mut g = self.inner.lock().unwrap();
            if g.generation != gen {
                return;
            }
            g.cancel_flag = None;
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
            let mut g = self.inner.lock().unwrap();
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
    /// 若在 spawn 期间 `stop_session` 已递增 generation，则立即 kill + wait 清理子进程，杜绝孤儿进程。
    async fn attach_or_kill_spawned_child(
        &self,
        gen: u64,
        mut child: tokio::process::Child,
        connect_ms: u64,
        clipboard: Arc<ClipboardSyncHandle>,
        clipboard_mode: String,
        agent_client: Option<AgentClient>,
        host_ip: String,
        agent_port: u16,
        app_handle: Option<AppHandle>,
    ) -> AppResult<SessionSnapshot> {
        let pid = child.id();
        let (kill_tx, mut kill_rx) = oneshot::channel::<()>();

        let attached_snap = {
            let mut g = self.inner.lock().unwrap();
            if g.generation != gen
                || g.cancel_flag
                    .as_ref()
                    .map(|f| f.load(Ordering::SeqCst))
                    .unwrap_or(false)
            {
                None
            } else {
                g.kill_tx = Some(kill_tx);
                g.snapshot.state = SessionState::Streaming;
                g.snapshot.started_at = Some(Utc::now().to_rfc3339());
                g.snapshot.connect_ms = Some(connect_ms);
                g.snapshot.pid = pid;
                Some(g.snapshot.clone())
            }
        };

        let Some(snap) = attached_snap else {
            // 在 spawn 完成前会话已被取消：立即杀死并回收子进程，绝不产生孤儿进程
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(AppError::Moonlight("会话启动已被取消".to_string()));
        };

        let _ = set_keep_awake(true);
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
        Self::emit_snapshot(&app_handle, &snap);

        // 后台监控子进程退出，同时响应 stop_session 发来的直接终止信号
        let inner_ref = self.inner.clone();
        let ws_ref = self.ws_ctrl.clone();
        let app_ref = app_handle.clone();
        tokio::spawn(async move {
            let mut stdout_pipe = child.stdout.take();
            let mut stderr_pipe = child.stderr.take();

            let killed_by_stop = tokio::select! {
                _ = &mut kill_rx => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    true
                }
                status_res = child.wait() => {
                    let mut stdout_buf = Vec::new();
                    let mut stderr_buf = Vec::new();
                    if let Some(mut s) = stdout_pipe.take() {
                        let _ = s.read_to_end(&mut stdout_buf).await;
                    }
                    if let Some(mut s) = stderr_pipe.take() {
                        let _ = s.read_to_end(&mut stderr_buf).await;
                    }

                    let err_msg = match status_res {
                        Ok(st) if st.success() => None,
                        Ok(st) => {
                            let combined = format!(
                                "{}\n{}",
                                String::from_utf8_lossy(&stdout_buf),
                                String::from_utf8_lossy(&stderr_buf)
                            );
                            Some(translate_moonlight_error(st.code(), &combined))
                        }
                        Err(e) => Some(format!("监控 Moonlight 进程异常: {e}")),
                    };

                    ws_ref.disconnect();
                    clipboard.set_active(false);
                    let _ = set_keep_awake(false);

                    let next = {
                        let mut g = inner_ref.lock().unwrap();
                        if g.generation != gen {
                            None
                        } else {
                            g.cancel_flag = None;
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
                    false
                }
            };

            if killed_by_stop {
                ws_ref.disconnect();
                clipboard.set_active(false);
                let _ = set_keep_awake(false);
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

        let initial_state = if auto_pair {
            SessionState::Pairing
        } else {
            SessionState::Starting
        };
        let (gen, cancel_flag) =
            self.try_begin_session(initial_state, &host_ip, &host_name, &profile, &app_handle)?;

        let t0 = Instant::now();
        let local_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "RhineLink-PC".to_string());

        if auto_pair {
            if let Ok(hello) = agent_client.hello(&host_ip, agent_port).await {
                if cancel_flag.load(Ordering::SeqCst) {
                    self.rollback_if_gen(gen, None, &app_handle);
                    return Err(AppError::Moonlight("连接已被用户取消".to_string()));
                }
                if hello.trusted {
                    if let Err(e) = auto_pair_host(
                        &moonlight_exe,
                        &agent_client,
                        &host_ip,
                        agent_port,
                        &local_name,
                    )
                    .await
                    {
                        tracing::warn!("自动配对提示（如已配对可忽略并继续连接）: {e}");
                    }
                }
            }
        }

        if cancel_flag.load(Ordering::SeqCst) {
            self.rollback_if_gen(gen, None, &app_handle);
            return Err(AppError::Moonlight("连接已被用户取消".to_string()));
        }

        if !self.update_if_gen(gen, &app_handle, |s| {
            s.state = SessionState::Starting;
        }) {
            return Err(AppError::Moonlight("会话已被取消或覆盖".to_string()));
        }

        let native_res = primary_display_resolution();
        let args = build_stream_args(&host_ip, &profile, native_res);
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
        app_handle: Option<AppHandle>,
    ) -> AppResult<()> {
        let (pid, host_ip, kill_tx, ending_snap) = {
            let mut g = self.inner.lock().unwrap();
            if let Some(flag) = g.cancel_flag.take() {
                flag.store(true, Ordering::SeqCst);
            }
            // 递增代号：任何正在 spawn 中的 start_session 均会检测到代号失配并立即 kill 子进程
            g.generation += 1;
            let kill_tx = g.kill_tx.take();
            let active = g.snapshot.state != SessionState::Idle;
            let pid = g.snapshot.pid;
            let ip = g.snapshot.host_ip.clone();
            let ending = if active {
                g.snapshot.state = SessionState::Ending;
                Some(g.snapshot.clone())
            } else {
                None
            };
            (pid, ip, kill_tx, ending)
        };

        if let Some(s) = ending_snap {
            Self::emit_snapshot(&app_handle, &s);
        }

        // 优先通过直接句柄 kill 信号终止子进程，避免只依赖 snapshot.pid
        if let Some(tx) = kill_tx {
            let _ = tx.send(());
        }

        self.ws_ctrl.disconnect();
        let _ = set_keep_awake(false);

        if let Some(p) = pid {
            #[cfg(windows)]
            {
                let _ = std::process::Command::new("taskkill")
                    .args(["/PID", &p.to_string(), "/F"])
                    .output();
            }
        }

        if quit_remote_app {
            if let (Some(exe), Some(ip)) = (moonlight_exe, host_ip) {
                if exe.is_file() {
                    let _ = Command::new(exe).args(build_quit_args(&ip)).output().await;
                }
            }
        }

        let idle = {
            let mut g = self.inner.lock().unwrap();
            g.snapshot = SessionSnapshot::default();
            g.snapshot.clone()
        };
        Self::emit_snapshot(&app_handle, &idle);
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
        let (gen, _flag) = mgr
            .try_begin_session(SessionState::Starting, "100.64.0.10", "Host", &profile, &None)
            .unwrap();

        // 模拟在 Starting 状态、子进程尚未写入 pid 时收到 stop_session
        mgr.stop_session(None, false, None).await.unwrap();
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
