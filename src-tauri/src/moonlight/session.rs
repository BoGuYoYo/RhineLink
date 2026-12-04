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
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter};
use tokio::process::Command;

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

pub struct SessionManager {
    snapshot: Arc<Mutex<SessionSnapshot>>,
    generation: Arc<AtomicU64>,
    cancel_current: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    ws_ctrl: Arc<ClientWsController>,
}

impl Default for SessionManager {
    fn default() -> Self {
        Self {
            snapshot: Arc::new(Mutex::new(SessionSnapshot::default())),
            generation: Arc::new(AtomicU64::new(0)),
            cancel_current: Arc::new(Mutex::new(None)),
            ws_ctrl: Arc::new(ClientWsController::default()),
        }
    }
}

impl SessionManager {
    pub fn current(&self) -> SessionSnapshot {
        self.snapshot.lock().unwrap().clone()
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
        let snap = {
            let mut g = self.snapshot.lock().unwrap();
            if g.state != SessionState::Idle {
                return Err(AppError::Moonlight(
                    "已有正在进行的串流会话，请先结束当前会话".to_string(),
                ));
            }
            g.state = initial_state;
            g.host_ip = Some(host_ip.to_string());
            g.host_name = Some(host_name.to_string());
            g.profile_id = Some(profile.id.clone());
            g.profile_name = Some(profile.name.clone());
            g.app_name = Some(profile.host_app.clone());
            g.started_at = None;
            g.connect_ms = None;
            g.pid = None;
            g.last_error = None;
            g.clone()
        };

        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let cancel_flag = Arc::new(AtomicBool::new(false));
        *self.cancel_current.lock().unwrap() = Some(cancel_flag.clone());
        Self::emit_snapshot(app_handle, &snap);
        Ok((gen, cancel_flag))
    }

    fn rollback_if_gen(&self, gen: u64, err_msg: Option<String>, app_handle: &Option<AppHandle>) {
        if self.generation.load(Ordering::SeqCst) != gen {
            return;
        }
        let snap = {
            let mut g = self.snapshot.lock().unwrap();
            *g = SessionSnapshot {
                state: SessionState::Idle,
                last_error: err_msg,
                ..Default::default()
            };
            g.clone()
        };
        *self.cancel_current.lock().unwrap() = None;
        Self::emit_snapshot(app_handle, &snap);
    }

    fn update_if_gen(
        &self,
        gen: u64,
        app: &Option<AppHandle>,
        mutate: impl FnOnce(&mut SessionSnapshot),
    ) -> bool {
        if self.generation.load(Ordering::SeqCst) != gen {
            return false;
        }
        let snap = {
            let mut g = self.snapshot.lock().unwrap();
            mutate(&mut g);
            g.clone()
        };
        Self::emit_snapshot(app, &snap);
        true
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

        // 原子抢占状态（发生在首个 .await 之前）
        let initial_state = if auto_pair {
            SessionState::Pairing
        } else {
            SessionState::Starting
        };
        let (gen, cancel_flag) =
            self.try_begin_session(initial_state, &host_ip, &host_name, &profile, &app_handle)?;

        let t0 = Instant::now();
        let local_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "RhineLink-PC".to_string());

        // 1. 如启用自动配对，检查对端是否运行 Agent 且已互信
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

        // 2. 启动 Moonlight stream
        if !self.update_if_gen(gen, &app_handle, |s| {
            s.state = SessionState::Starting;
        }) {
            return Err(AppError::Moonlight("会话已被新的状态覆盖".to_string()));
        }

        let native_res = primary_display_resolution();
        let args = build_stream_args(&host_ip, &profile, native_res);
        tracing::info!("启动 Moonlight: {} {}", moonlight_exe.display(), args.join(" "));

        let mut cmd = Command::new(&moonlight_exe);
        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let msg = format!("启动 Moonlight 失败: {e}");
                self.rollback_if_gen(gen, Some(msg.clone()), &app_handle);
                return Err(AppError::Moonlight(msg));
            }
        };

        let pid = child.id();
        let connect_ms = t0.elapsed().as_millis() as u64;

        let _ = set_keep_awake(true);
        clipboard.set_active(clipboard_mode != "off");
        self.ws_ctrl.connect(
            agent_client,
            host_ip.clone(),
            agent_port,
            clipboard.clone(),
            clipboard_mode,
            app_handle.clone(),
        );

        self.update_if_gen(gen, &app_handle, |s| {
            s.state = SessionState::Streaming;
            s.started_at = Some(Utc::now().to_rfc3339());
            s.connect_ms = Some(connect_ms);
            s.pid = pid;
        });

        // 后台监控 Moonlight 子进程退出（仅当 generation 仍匹配时回写 Idle）
        let snap_ref = self.snapshot.clone();
        let gen_ref = self.generation.clone();
        let ws_ref = self.ws_ctrl.clone();
        let app_ref = app_handle.clone();
        tokio::spawn(async move {
            let res = child.wait_with_output().await;
            if gen_ref.load(Ordering::SeqCst) != gen {
                return;
            }
            ws_ref.disconnect();
            clipboard.set_active(false);
            let _ = set_keep_awake(false);

            let err_msg = match res {
                Ok(out) if out.status.success() => None,
                Ok(out) => {
                    let combined = format!(
                        "{}\n{}",
                        String::from_utf8_lossy(&out.stdout),
                        String::from_utf8_lossy(&out.stderr)
                    );
                    Some(translate_moonlight_error(out.status.code(), &combined))
                }
                Err(e) => Some(format!("监控 Moonlight 进程异常: {e}")),
            };

            let next = {
                let mut g = snap_ref.lock().unwrap();
                *g = SessionSnapshot {
                    state: SessionState::Idle,
                    last_error: err_msg,
                    ..Default::default()
                };
                g.clone()
            };
            Self::emit_snapshot(&app_ref, &next);
        });

        Ok(self.current())
    }

    pub async fn stop_session(
        &self,
        moonlight_exe: Option<PathBuf>,
        quit_remote_app: bool,
        app_handle: Option<AppHandle>,
    ) -> AppResult<()> {
        // 标记取消任何正在配对/启动中的异步流程，并递增 generation 使旧监控回调失效
        if let Some(flag) = self.cancel_current.lock().unwrap().take() {
            flag.store(true, Ordering::SeqCst);
        }
        self.generation.fetch_add(1, Ordering::SeqCst);

        let (pid, host_ip, should_transition) = {
            let mut g = self.snapshot.lock().unwrap();
            let active = g.state != SessionState::Idle;
            let pid = g.pid;
            let ip = g.host_ip.clone();
            if active {
                g.state = SessionState::Ending;
            }
            (pid, ip, active)
        };

        if should_transition {
            Self::emit_snapshot(&app_handle, &self.current());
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
            let mut g = self.snapshot.lock().unwrap();
            *g = SessionSnapshot::default();
            g.clone()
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
}
