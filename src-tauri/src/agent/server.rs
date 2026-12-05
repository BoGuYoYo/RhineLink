use crate::agent::routes::{build_router, AgentState};
use crate::config::NetworkMode;
use crate::error::{AppError, AppResult};
use crate::paths::{detect_all_tools, easytier_cli_for_core};
use crate::tailscale::status::get_self_ipv4 as get_tailscale_self_ipv4;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use tokio::net::TcpListener;
use tokio::sync::{oneshot, Mutex as AsyncMutex};
use tokio::task::JoinHandle;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentLifecycle {
    Stopped,
    Running(SocketAddr),
    Failed(String),
}

struct RunningHandle {
    shutdown_tx: Option<oneshot::Sender<()>>,
    join_handle: JoinHandle<()>,
}

pub struct AgentServerController {
    lifecycle: Arc<RwLock<AgentLifecycle>>,
    running: AsyncMutex<Option<RunningHandle>>,
}

impl Default for AgentServerController {
    fn default() -> Self {
        Self {
            lifecycle: Arc::new(RwLock::new(AgentLifecycle::Stopped)),
            running: AsyncMutex::new(None),
        }
    }
}

impl AgentServerController {
    pub fn lifecycle(&self) -> AgentLifecycle {
        self.lifecycle
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn bound_address(&self) -> Option<String> {
        match self.lifecycle() {
            AgentLifecycle::Running(addr) => Some(addr.to_string()),
            _ => None,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.lifecycle(), AgentLifecycle::Running(_))
    }

    async fn stop_locked(&self, guard: &mut Option<RunningHandle>) {
        if let Some(mut h) = guard.take() {
            if let Some(tx) = h.shutdown_tx.take() {
                let _ = tx.send(());
            }
            match tokio::time::timeout(std::time::Duration::from_secs(5), &mut h.join_handle).await
            {
                Ok(_) => {}
                Err(_) => {
                    tracing::warn!("Host Agent 5 秒内未优雅退出，强制中止任务");
                    h.join_handle.abort();
                    let _ = h.join_handle.await;
                }
            }
        }
        let mut lc = self.lifecycle.write().unwrap_or_else(|e| e.into_inner());
        *lc = AgentLifecycle::Stopped;
    }

    /// 优雅关闭 Host Agent 并持有互斥锁等待底层 Tokio server 任务完全退出、监听端口彻底释放，
    /// 彻底杜绝并发 stop()/start() 导致的 EADDRINUSE 或状态覆盖竞态。
    pub async fn stop(&self) {
        let mut guard = self.running.lock().await;
        self.stop_locked(&mut guard).await;
    }

    /// 按当前组网模式绑定 Host Agent：
    /// - EasyTier 模式：绑定 EasyTier 虚拟网卡 IP（未就绪时先回退 127.0.0.1，待组网连上后自动重绑）；
    /// - Tailscale 模式：绑定 Tailscale 100.x IP（未就绪时回退 127.0.0.1）；
    /// - Direct 局域网模式：绑定 0.0.0.0（仍受私网来源过滤与 Ed25519 鉴权保护）。
    pub async fn start(&self, state: AgentState) -> AppResult<SocketAddr> {
        let (port, paths, mode, et_rpc_port) = {
            let cfg = state.config.read().unwrap_or_else(|e| e.into_inner());
            (
                cfg.host.agent_port,
                cfg.paths.clone(),
                cfg.network_mode,
                cfg.easytier.rpc_port,
            )
        };

        let bind_ip: Ipv4Addr = match mode {
            NetworkMode::Easytier => {
                let core_path =
                    tokio::task::spawn_blocking(move || detect_all_tools(&paths).easytier.path)
                        .await
                        .ok()
                        .flatten();
                match core_path.and_then(|p| easytier_cli_for_core(PathBuf::from(p).as_path())) {
                    Some(cli) => match crate::easytier::status::get_self_ipv4(&cli, et_rpc_port).await {
                        Ok(ip) => ip,
                        Err(_) => Ipv4Addr::LOCALHOST,
                    },
                    None => Ipv4Addr::LOCALHOST,
                }
            }
            NetworkMode::Tailscale => {
                let ts_path =
                    tokio::task::spawn_blocking(move || detect_all_tools(&paths).tailscale.path)
                        .await
                        .ok()
                        .flatten();
                match ts_path {
                    Some(path) => match get_tailscale_self_ipv4(PathBuf::from(path).as_path()).await {
                        Ok(ip) => ip,
                        Err(e) => {
                            tracing::warn!(
                                "未能获取本机 Tailscale IPv4，Agent 回退绑定 127.0.0.1: {e}"
                            );
                            Ipv4Addr::LOCALHOST
                        }
                    },
                    None => Ipv4Addr::LOCALHOST,
                }
            }
            NetworkMode::Direct => Ipv4Addr::UNSPECIFIED,
        };

        let addr = SocketAddr::new(IpAddr::V4(bind_ip), port);
        self.start_on_addr(addr, state).await
    }

    /// 绑定指定地址启动 Agent（全程持有 running 锁串行化 stop -> bind -> spawn）
    pub async fn start_on_addr(&self, addr: SocketAddr, state: AgentState) -> AppResult<SocketAddr> {
        let mut guard = self.running.lock().await;
        self.stop_locked(&mut guard).await;

        let listener = TcpListener::bind(addr).await.map_err(|e| {
            let msg = format!("绑定 Host Agent 地址 {addr} 失败: {e}");
            let mut lc = self.lifecycle.write().unwrap_or_else(|e| e.into_inner());
            *lc = AgentLifecycle::Failed(msg.clone());
            AppError::Agent(msg)
        })?;
        let local_addr = listener.local_addr()?;

        let router = build_router(state);
        let (tx, rx) = oneshot::channel::<()>();

        {
            let mut lc = self.lifecycle.write().unwrap_or_else(|e| e.into_inner());
            *lc = AgentLifecycle::Running(local_addr);
        }

        tracing::info!("RhineLink Host Agent 已启动，监听 http://{local_addr}");

        let lc_ref = self.lifecycle.clone();
        let join_handle = tokio::spawn(async move {
            let server = axum::serve(
                listener,
                router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async move {
                let _ = rx.await;
            });

            match server.await {
                Ok(()) => {
                    let mut lc = lc_ref.write().unwrap_or_else(|e| e.into_inner());
                    if matches!(*lc, AgentLifecycle::Running(a) if a == local_addr) {
                        *lc = AgentLifecycle::Stopped;
                    }
                }
                Err(e) => {
                    tracing::error!("Host Agent 异常退出: {e}");
                    let mut lc = lc_ref.write().unwrap_or_else(|e| e.into_inner());
                    if matches!(*lc, AgentLifecycle::Running(a) if a == local_addr) {
                        *lc = AgentLifecycle::Failed(e.to_string());
                    }
                }
            }
        });

        *guard = Some(RunningHandle {
            shutdown_tx: Some(tx),
            join_handle,
        });

        Ok(local_addr)
    }
}
