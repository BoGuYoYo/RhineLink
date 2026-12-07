use crate::agent::auth::DeviceIdentity;
use crate::agent::routes::{
    prune_expired_trusts, resolve_trust_request, AgentState, PendingTrustRequest,
};
use crate::agent::server::AgentServerController;
use crate::client::agent_client::{validate_agent_host_ip, AgentClient, TrustInitResponse};
use crate::clipboard::ClipboardSyncHandle;
use crate::config::{save_config, AppConfig, NetworkMode, SavedDevice};
use crate::diagnostics::{export_diagnostics_zip, run_full_diagnostics, DiagnosticsReport};
use crate::display::{
    detect_gpus, detect_primary_gpu, enumerate_displays, DisplayInfo, GpuAdapterInfo,
};
use crate::easytier::runner::ManagedEasyTierRunner;
use crate::easytier::{
    decode_invite_code, default_public_nodes, encode_invite_code, generate_random_room,
    has_network_secret, load_network_secret, save_network_secret, validate_network_name,
    validate_peer_uri, validate_virtual_ipv4_opt, EasyTierInvitePayload, EasyTierRuntimeStatus,
};
use crate::elevate::{run_or_elevate, ElevatedTask};
use crate::error::{AppError, AppResult};
use crate::moonlight::pair::{
    query_moonlight_pair_state, ManualPairManager, ManualPairStartInfo, MoonlightPairCheck,
};
use crate::moonlight::session::{SessionManager, SessionSnapshot, SessionState};
use crate::paths::{
    detect_all_tools, easytier_cli_for_core, normalize_path_for_cmp, sunshine_config_dir,
    validate_configured_tool_path, DetectedTools,
};
use crate::profiles::{recommend_for_link, Profile, ProfileOverrides, ProfileRecommendation};
use crate::runtime::{
    find_managed_executable, install_managed_component, list_runtime_statuses,
    remove_managed_component, runtime_root_dir, ManagedReceipt, ManagedSunshineRunner,
    RuntimeComponent, RuntimeComponentStatus,
};
use crate::sunshine::api::{SunshineApp, SunshineClient, SunshinePairedClient};
use crate::sunshine::apps::sync_rhinelink_apps;
use crate::sunshine::conf::build_recommended_conf;
use crate::sunshine::installer::{
    has_windows_sunshine_service, initialize_sunshine_host, launch_winget_install,
    query_sunshine_service, validate_winget_id, SunshineInitSummary, SunshineServiceStatus,
};
use crate::sunshine::{load_sunshine_password, store_sunshine_password};
use crate::tailscale::ping::{ping_peer, PingResult};
use crate::tailscale::status::fetch_status;
use crate::tailscale::{probe_agent, LinkKind, TailscaleSnapshot, TsPeer};
use crate::transfer::{send_file_to_host, TransferProgress};
use crate::wol::{get_primary_mac_address, send_wol_packet};
use chrono::Utc;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use tauri::{AppHandle, Emitter, State};

pub struct AppRuntimeState {
    pub config: Arc<RwLock<AppConfig>>,
    pub identity: Arc<DeviceIdentity>,
    pub agent_state: AgentState,
    pub agent_server: Arc<AgentServerController>,
    pub agent_client: AgentClient,
    pub session: Arc<SessionManager>,
    pub manual_pair: Arc<ManualPairManager>,
    pub clipboard: Arc<ClipboardSyncHandle>,
    pub managed_sunshine: Arc<ManagedSunshineRunner>,
    pub managed_easytier: Arc<ManagedEasyTierRunner>,
    pub last_tailscale: Arc<RwLock<Option<TailscaleSnapshot>>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HostRuntimeInfo {
    pub agent_running: bool,
    pub agent_address: Option<String>,
    pub key_id: String,
    pub public_key_b64: String,
    pub sunshine_service: SunshineServiceStatus,
    pub sunshine_creds_configured: bool,
    pub primary_mac: Option<String>,
    pub gpus: Vec<GpuAdapterInfo>,
    pub displays: Vec<DisplayInfo>,
    pub pending_trusts: Vec<PendingTrustRequest>,
}

#[tauri::command]
pub fn get_config(state: State<'_, AppRuntimeState>) -> AppResult<AppConfig> {
    Ok(state.config.read().unwrap_or_else(|e| e.into_inner()).clone())
}

#[tauri::command]
pub async fn update_config(
    state: State<'_, AppRuntimeState>,
    mut new_config: AppConfig,
) -> AppResult<AppConfig> {
    // 严格校验用户可配置的程序路径与参数，防止向配置注入任意二进制或恶意参数
    new_config.paths.easytier =
        validate_configured_tool_path(&new_config.paths.easytier, "easytier-core.exe")?;
    new_config.paths.tailscale =
        validate_configured_tool_path(&new_config.paths.tailscale, "tailscale.exe")?;
    new_config.paths.sunshine =
        validate_configured_tool_path(&new_config.paths.sunshine, "sunshine.exe")?;
    new_config.paths.moonlight =
        validate_configured_tool_path(&new_config.paths.moonlight, "Moonlight.exe")?;

    if !new_config.easytier.network_name.trim().is_empty() {
        validate_network_name(&new_config.easytier.network_name)?;
    }
    validate_virtual_ipv4_opt(&new_config.easytier.virtual_ipv4)?;
    let mut clean_nodes = Vec::new();
    for node in &new_config.easytier.public_nodes {
        if !node.trim().is_empty() {
            clean_nodes.push(validate_peer_uri(node)?);
        }
    }
    new_config.easytier.public_nodes = if clean_nodes.is_empty() {
        default_public_nodes()
    } else {
        clean_nodes
    };
    if new_config.easytier.rpc_port < 1024 {
        return Err(AppError::InvalidInput(
            "EasyTier RPC 端口必须 >= 1024".to_string(),
        ));
    }

    let suser = new_config.host.sunshine_user.trim().to_string();
    if suser.is_empty()
        || suser.len() > 64
        || suser.starts_with('-')
        || suser.chars().any(|c| c.is_control())
    {
        return Err(AppError::InvalidInput("非法的 Sunshine 用户名".to_string()));
    }
    new_config.host.sunshine_user = suser;

    if new_config.host.agent_port < 1024 {
        return Err(AppError::InvalidInput(
            "Agent 监听端口必须 >= 1024".to_string(),
        ));
    }

    for p in &new_config.profile {
        p.validate()?;
    }

    let (old_mode, old_host_enabled, old_agent_port) = {
        let cfg = state.config.read().unwrap_or_else(|e| e.into_inner());
        (cfg.network_mode, cfg.host.enabled, cfg.host.agent_port)
    };

    let should_start_or_rebind = new_config.host.enabled
        && (!old_host_enabled
            || old_mode != new_config.network_mode
            || old_agent_port != new_config.host.agent_port
            || !state.agent_server.is_running());

    let should_stop = !new_config.host.enabled && old_host_enabled;

    // 持写锁并保留服务端管理的 trusted_clients（互信仅通过专用命令变更），先落盘再提交内存态
    {
        let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
        new_config.trusted_clients = cfg.trusted_clients.clone();
        save_config(&new_config)?;
        *cfg = new_config.clone();
    }

    if should_stop {
        state.agent_server.stop().await;
    } else if should_start_or_rebind {
        state
            .agent_server
            .start(state.agent_state.clone())
            .await?;
    }

    Ok(new_config)
}

#[tauri::command]
pub async fn detect_tools(state: State<'_, AppRuntimeState>) -> AppResult<DetectedTools> {
    let paths = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .paths
        .clone();
    let detected = tokio::task::spawn_blocking(move || detect_all_tools(&paths))
        .await
        .map_err(|e| AppError::Other(format!("探测工具路径异常: {e}")))?;

    let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
    let mut next = cfg.clone();
    let mut changed = false;
    if next.paths.easytier.is_empty() {
        if let Some(p) = &detected.easytier.path {
            next.paths.easytier = p.clone();
            changed = true;
        }
    }
    if next.paths.tailscale.is_empty() {
        if let Some(p) = &detected.tailscale.path {
            next.paths.tailscale = p.clone();
            changed = true;
        }
    }
    if next.paths.sunshine.is_empty() {
        if let Some(p) = &detected.sunshine.path {
            next.paths.sunshine = p.clone();
            changed = true;
        }
    }
    if next.paths.moonlight.is_empty() {
        if let Some(p) = &detected.moonlight.path {
            next.paths.moonlight = p.clone();
            changed = true;
        }
    }
    if changed {
        save_config(&next)?;
        *cfg = next;
    }
    Ok(detected)
}

#[tauri::command]
pub fn install_dependency_winget(winget_id: String) -> AppResult<()> {
    let safe_id = validate_winget_id(&winget_id)?;
    launch_winget_install(safe_id)
}

#[tauri::command]
pub fn get_runtime_dir() -> String {
    runtime_root_dir().to_string_lossy().to_string()
}

#[tauri::command]
pub async fn get_runtime_statuses(check_remote: bool) -> AppResult<Vec<RuntimeComponentStatus>> {
    Ok(list_runtime_statuses(check_remote).await)
}

#[tauri::command]
pub async fn install_runtime_component_cmd(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    component: RuntimeComponent,
    mirror: Option<String>,
) -> AppResult<ManagedReceipt> {
    let effective_mirror = mirror.or_else(|| {
        let m = state
            .config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .github_mirror
            .clone();
        if m.trim().is_empty() {
            None
        } else {
            Some(m)
        }
    });

    // 若即将更新或安装系统服务版 Sunshine，先停止托管便携进程避免文件锁或端口冲突
    if matches!(
        component,
        RuntimeComponent::Sunshine | RuntimeComponent::SunshineMsi
    ) {
        state.managed_sunshine.stop();
    }
    if matches!(component, RuntimeComponent::EasyTier) {
        state.managed_easytier.stop();
    }
    if matches!(component, RuntimeComponent::Moonlight)
        && state.session.current().state != SessionState::Idle
    {
        return Err(AppError::Moonlight(
            "当前存在进行中的串流会话，请先断开后再更新 Moonlight".to_string(),
        ));
    }

    let receipt =
        install_managed_component(component, effective_mirror.as_deref(), Some(&app)).await?;

    // 安装完成后自动同步 config.paths，使其立刻生效
    let mut next_cfg = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    match component {
        RuntimeComponent::Moonlight => {
            if let Some(p) = find_managed_executable(RuntimeComponent::Moonlight) {
                next_cfg.paths.moonlight = p.to_string_lossy().to_string();
            }
        }
        RuntimeComponent::Sunshine => {
            if let Some(p) = find_managed_executable(RuntimeComponent::Sunshine) {
                next_cfg.paths.sunshine = p.to_string_lossy().to_string();
            }
        }
        RuntimeComponent::SunshineMsi => {
            next_cfg.paths.sunshine.clear();
            let paths = next_cfg.paths.clone();
            if let Ok(det) = tokio::task::spawn_blocking(move || detect_all_tools(&paths)).await {
                if let Some(p) = det.sunshine.path {
                    next_cfg.paths.sunshine = p;
                }
            }
        }
        RuntimeComponent::EasyTier => {
            if let Some(p) = find_managed_executable(RuntimeComponent::EasyTier) {
                next_cfg.paths.easytier = p.to_string_lossy().to_string();
            }
        }
        RuntimeComponent::Tailscale => {
            next_cfg.paths.tailscale.clear();
            let paths = next_cfg.paths.clone();
            if let Ok(det) = tokio::task::spawn_blocking(move || detect_all_tools(&paths)).await {
                if let Some(p) = det.tailscale.path {
                    next_cfg.paths.tailscale = p;
                }
            }
        }
    }
    {
        let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
        next_cfg.trusted_clients = cfg.trusted_clients.clone();
        save_config(&next_cfg)?;
        *cfg = next_cfg;
    }

    Ok(receipt)
}

#[tauri::command]
pub async fn install_all_missing_runtimes_cmd(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    mirror: Option<String>,
) -> AppResult<Vec<String>> {
    let effective_mirror = mirror.or_else(|| {
        let m = state
            .config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .github_mirror
            .clone();
        if m.trim().is_empty() {
            None
        } else {
            Some(m)
        }
    });

    let paths = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .paths
        .clone();
    let detected = tokio::task::spawn_blocking(move || detect_all_tools(&paths))
        .await
        .map_err(|e| AppError::Other(format!("探测工具失败: {e}")))?;

    let mut installed = Vec::new();
    let mut first_err: Option<AppError> = None;

    // 1. 并发下载便携版 Moonlight 与 Sunshine（均无需管理员权限）
    let need_ml = !detected.moonlight.found;
    let need_ss = !detected.sunshine.found;

    let ml_fut = async {
        if need_ml {
            Some(
                install_managed_component(
                    RuntimeComponent::Moonlight,
                    effective_mirror.as_deref(),
                    Some(&app),
                )
                .await,
            )
        } else {
            None
        }
    };
    let ss_fut = async {
        if need_ss {
            Some(
                install_managed_component(
                    RuntimeComponent::Sunshine,
                    effective_mirror.as_deref(),
                    Some(&app),
                )
                .await,
            )
        } else {
            None
        }
    };

    let (ml_res, ss_res) = tokio::join!(ml_fut, ss_fut);
    if let Some(res) = ml_res {
        match res {
            Ok(_) => installed.push("Moonlight".to_string()),
            Err(e) => first_err = Some(e),
        }
    }
    if let Some(res) = ss_res {
        match res {
            Ok(_) => installed.push("Sunshine".to_string()),
            Err(e) if first_err.is_none() => first_err = Some(e),
            Err(_) => {}
        }
    }

    // 2. 按当前组网模式补全缺失网络组件（EasyTier 绿色免装零 MSI；仅 Tailscale 模式才装 MSI）
    let mode = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .network_mode;
    if first_err.is_none() {
        match mode {
            NetworkMode::Easytier if !detected.easytier.found => {
                match install_managed_component(
                    RuntimeComponent::EasyTier,
                    effective_mirror.as_deref(),
                    Some(&app),
                )
                .await
                {
                    Ok(_) => installed.push("EasyTier".to_string()),
                    Err(e) => first_err = Some(e),
                }
            }
            NetworkMode::Tailscale if !detected.tailscale.found => {
                match install_managed_component(
                    RuntimeComponent::Tailscale,
                    effective_mirror.as_deref(),
                    Some(&app),
                )
                .await
                {
                    Ok(_) => installed.push("Tailscale".to_string()),
                    Err(e) => first_err = Some(e),
                }
            }
            _ => {}
        }
    }

    // 即使部分失败，也先持久化已经成功部署的组件路径，避免下次重复下载
    let cur_paths = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .paths
        .clone();
    if let Ok(fresh) = tokio::task::spawn_blocking(move || detect_all_tools(&cur_paths)).await {
        let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
        let mut next = cfg.clone();
        if let Some(p) = fresh.easytier.path {
            next.paths.easytier = p;
        }
        if let Some(p) = fresh.moonlight.path {
            next.paths.moonlight = p;
        }
        if let Some(p) = fresh.sunshine.path {
            next.paths.sunshine = p;
        }
        if let Some(p) = fresh.tailscale.path {
            next.paths.tailscale = p;
        }
        if save_config(&next).is_ok() {
            *cfg = next;
        }
    }

    if let Some(err) = first_err {
        return Err(err);
    }
    Ok(installed)
}

#[tauri::command]
pub async fn remove_runtime_component_cmd(
    state: State<'_, AppRuntimeState>,
    component: RuntimeComponent,
) -> AppResult<()> {
    if matches!(component, RuntimeComponent::Sunshine) {
        state.managed_sunshine.stop();
    }
    if matches!(component, RuntimeComponent::EasyTier) {
        state.managed_easytier.stop();
    }
    remove_managed_component(component).await?;
    let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
    let mut next = cfg.clone();
    let root_norm = normalize_path_for_cmp(&runtime_root_dir());
    match component {
        RuntimeComponent::Moonlight => {
            let cur_norm = normalize_path_for_cmp(PathBuf::from(&next.paths.moonlight).as_path());
            if cur_norm.starts_with(&root_norm) {
                next.paths.moonlight.clear();
            }
        }
        RuntimeComponent::Sunshine | RuntimeComponent::SunshineMsi => {
            let cur_norm = normalize_path_for_cmp(PathBuf::from(&next.paths.sunshine).as_path());
            if cur_norm.starts_with(&root_norm) {
                next.paths.sunshine.clear();
            }
        }
        RuntimeComponent::EasyTier => {
            let cur_norm = normalize_path_for_cmp(PathBuf::from(&next.paths.easytier).as_path());
            if cur_norm.starts_with(&root_norm) {
                next.paths.easytier.clear();
            }
        }
        RuntimeComponent::Tailscale => {}
    }
    save_config(&next)?;
    *cfg = next;
    Ok(())
}

async fn build_host_runtime_info(state: &AppRuntimeState) -> HostRuntimeInfo {
    let pending: Vec<PendingTrustRequest> = {
        let mut map = state
            .agent_state
            .pending_trusts
            .write()
            .unwrap_or_else(|e| e.into_inner());
        prune_expired_trusts(&mut map, Utc::now().timestamp());
        map.values().cloned().collect()
    };

    let agent_running = state.agent_server.is_running();
    let agent_address = state.agent_server.bound_address();
    let key_id = state.identity.key_id.clone();
    let public_key_b64 = state.identity.public_key_b64.clone();
    let managed_running = state.managed_sunshine.is_running();

    let (sunshine_service, sunshine_creds_configured, primary_mac, gpus, displays) =
        tokio::task::spawn_blocking(move || {
            let mut svc = query_sunshine_service();
            if !svc.running && managed_running {
                svc.running = true;
                svc.state_text = "便携托管运行中".to_string();
            }
            let creds = load_sunshine_password().ok().flatten().is_some();
            let mac = get_primary_mac_address();
            let gpus = detect_gpus();
            let displays = enumerate_displays();
            (svc, creds, mac, gpus, displays)
        })
        .await
        .unwrap_or_else(|_| {
            (
                SunshineServiceStatus {
                    installed: false,
                    running: managed_running,
                    state_text: "检测失败".to_string(),
                },
                false,
                None,
                Vec::new(),
                Vec::new(),
            )
        });

    HostRuntimeInfo {
        agent_running,
        agent_address,
        key_id,
        public_key_b64,
        sunshine_service,
        sunshine_creds_configured,
        primary_mac,
        gpus,
        displays,
        pending_trusts: pending,
    }
}

#[tauri::command]
pub async fn toggle_managed_sunshine_cmd(
    state: State<'_, AppRuntimeState>,
    start: bool,
) -> AppResult<HostRuntimeInfo> {
    if start {
        let paths = state
            .config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .paths
            .clone();
        let exe = tokio::task::spawn_blocking(move || detect_all_tools(&paths).sunshine.path)
            .await
            .map_err(|e| AppError::Sunshine(format!("探测 Sunshine 失败: {e}")))?
            .ok_or_else(|| {
                AppError::Sunshine("未找到 Sunshine，请先下载内置托管版或安装系统版".to_string())
            })?;
        state.managed_sunshine.start(PathBuf::from(exe).as_path())?;
    } else {
        state.managed_sunshine.stop();
    }
    Ok(build_host_runtime_info(&state).await)
}

/// 合并用户手动添加的局域网/直连设备到节点列表
pub(crate) fn merge_manual_devices(snap: &mut TailscaleSnapshot, saved: &[SavedDevice]) {
    for dev in saved.iter().filter(|d| d.manual) {
        if snap.peers.iter().any(|p| p.ip4 == dev.ts_ip) {
            continue;
        }
        snap.peers.push(TsPeer {
            id: format!("manual-{}", dev.ts_ip),
            hostname: dev.name.clone(),
            dns_name: "local.direct".to_string(),
            ip4: dev.ts_ip.clone(),
            os: "windows".to_string(),
            online: true,
            is_self: false,
            last_seen: dev.last_connected_at.clone(),
            link: LinkKind::Direct {
                endpoint: "lan/direct".to_string(),
            },
            latency_ms: None,
            rhinelink: None,
        });
    }
}

/// 按当前组网模式（EasyTier / Tailscale / Direct）拉取统一设备快照
pub(crate) async fn fetch_network_snapshot(
    cfg: &AppConfig,
    easytier_running: bool,
) -> AppResult<TailscaleSnapshot> {
    let paths = cfg.paths.clone();
    let tools = tokio::task::spawn_blocking(move || detect_all_tools(&paths))
        .await
        .map_err(|e| AppError::Other(format!("探测网络组件异常: {e}")))?;

    let mut snap = match cfg.network_mode {
        NetworkMode::Easytier => {
            let cli_path = tools
                .easytier
                .path
                .as_deref()
                .and_then(|p| easytier_cli_for_core(PathBuf::from(p).as_path()));
            if let Some(cli) = cli_path {
                match crate::easytier::status::fetch_status(
                    &cli,
                    cfg.easytier.rpc_port,
                    &cfg.easytier.network_name,
                )
                .await
                {
                    Ok((s, _)) => s,
                    Err(_) => TailscaleSnapshot {
                        version: if easytier_running {
                            "EasyTier (连接中)".to_string()
                        } else {
                            "EasyTier (未启动)".to_string()
                        },
                        backend_state: if easytier_running {
                            "Starting".to_string()
                        } else {
                            "Stopped".to_string()
                        },
                        logged_in: false,
                        self_node: None,
                        peers: Vec::new(),
                    },
                }
            } else {
                TailscaleSnapshot {
                    version: "EasyTier (未安装)".to_string(),
                    backend_state: "Missing".to_string(),
                    logged_in: false,
                    self_node: None,
                    peers: Vec::new(),
                }
            }
        }
        NetworkMode::Tailscale => {
            let Some(ts_exe) = tools.tailscale.path else {
                return Err(AppError::Tailscale(
                    "未检测到 Tailscale，可在设置中切换为内置 EasyTier 免装模式".to_string(),
                ));
            };
            fetch_status(PathBuf::from(ts_exe).as_path()).await?
        }
        NetworkMode::Direct => {
            let local_host = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Local-PC".to_string());
            TailscaleSnapshot {
                version: "局域网直连模式".to_string(),
                backend_state: "Running".to_string(),
                logged_in: true,
                self_node: Some(TsPeer {
                    id: "direct-self".to_string(),
                    hostname: local_host,
                    dns_name: "local.direct".to_string(),
                    ip4: "0.0.0.0".to_string(),
                    os: "windows".to_string(),
                    online: true,
                    is_self: true,
                    last_seen: None,
                    link: LinkKind::Direct {
                        endpoint: "lan".to_string(),
                    },
                    latency_ms: Some(0),
                    rhinelink: None,
                }),
                peers: Vec::new(),
            }
        }
    };

    merge_manual_devices(&mut snap, &cfg.devices);
    Ok(snap)
}

#[tauri::command]
pub async fn refresh_tailscale_devices(
    state: State<'_, AppRuntimeState>,
) -> AppResult<TailscaleSnapshot> {
    let cfg = state.config.read().unwrap_or_else(|e| e.into_inner()).clone();
    let agent_port = cfg.host.agent_port;
    let et_running = state.managed_easytier.is_running();

    let mut snap = fetch_network_snapshot(&cfg, et_running).await?;

    // 限制并发探测数量（最多同时 12 个）防止大网段爆发建连
    let sem = Arc::new(tokio::sync::Semaphore::new(12));
    let mut handles = Vec::new();
    for (idx, peer) in snap.peers.iter().enumerate() {
        if peer.online {
            let ip = peer.ip4.clone();
            let id = state.identity.clone();
            let sem_c = sem.clone();
            handles.push(tokio::spawn(async move {
                let _permit = sem_c.acquire_owned().await.ok();
                (idx, probe_agent(&ip, agent_port, Some(&id)).await)
            }));
        }
    }
    for h in handles {
        if let Ok((idx, Some(info))) = h.await {
            if let Some(p) = snap.peers.get_mut(idx) {
                p.rhinelink = Some(info);
            }
        }
    }

    *state.last_tailscale.write().unwrap_or_else(|e| e.into_inner()) = Some(snap.clone());
    Ok(snap)
}

#[tauri::command]
pub async fn ping_device(
    state: State<'_, AppRuntimeState>,
    target_ip: String,
) -> AppResult<(PingResult, ProfileRecommendation)> {
    let validated_ip = validate_agent_host_ip(&target_ip)?.to_string();
    let cfg = state.config.read().unwrap_or_else(|e| e.into_inner()).clone();
    let paths = cfg.paths.clone();
    let tools = tokio::task::spawn_blocking(move || detect_all_tools(&paths))
        .await
        .map_err(|e| AppError::Other(format!("探测工具异常: {e}")))?;

    let ping = match cfg.network_mode {
        NetworkMode::Easytier => {
            let cli = tools
                .easytier
                .path
                .as_deref()
                .and_then(|p| easytier_cli_for_core(PathBuf::from(p).as_path()));
            if let Some(cli_path) = cli {
                match crate::easytier::status::ping_peer(
                    &cli_path,
                    cfg.easytier.rpc_port,
                    &validated_ip,
                    &cfg.easytier.network_name,
                )
                .await
                {
                    Ok(pr) => pr,
                    Err(_) => tcp_probe_ping(&validated_ip, cfg.host.agent_port).await?,
                }
            } else {
                tcp_probe_ping(&validated_ip, cfg.host.agent_port).await?
            }
        }
        NetworkMode::Tailscale => {
            let ts_path = tools
                .tailscale
                .path
                .ok_or_else(|| AppError::Tailscale("未找到 Tailscale".to_string()))?;
            ping_peer(PathBuf::from(ts_path).as_path(), &validated_ip, 3).await?
        }
        NetworkMode::Direct => tcp_probe_ping(&validated_ip, cfg.host.agent_port).await?,
    };

    let rec = recommend_for_link(ping.link.is_direct(), ping.latency_ms);
    Ok((ping, rec))
}

async fn tcp_probe_ping(target_ip: &str, agent_port: u16) -> AppResult<PingResult> {
    let start = std::time::Instant::now();
    let ip: std::net::IpAddr = target_ip
        .parse()
        .map_err(|_| AppError::InvalidInput(format!("非法 IP: {target_ip}")))?;
    let mut reachable = false;
    for port in [agent_port, 47984u16, 47989u16] {
        let addr = std::net::SocketAddr::new(ip, port);
        if tokio::time::timeout(
            std::time::Duration::from_millis(1200),
            tokio::net::TcpStream::connect(addr),
        )
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false)
        {
            reachable = true;
            break;
        }
    }
    let ms = start.elapsed().as_millis().max(1).min(u32::MAX as u128) as u32;
    Ok(PingResult {
        target_ip: target_ip.to_string(),
        link: if reachable {
            LinkKind::Direct {
                endpoint: "lan/direct".to_string(),
            }
        } else {
            LinkKind::Unknown
        },
        latency_ms: if reachable { Some(ms) } else { None },
        raw_output: if reachable {
            format!("TCP 直连探测成功: {ms}ms")
        } else {
            "TCP 探测未响应".to_string()
        },
    })
}

#[tauri::command]
pub async fn get_host_runtime_info(
    state: State<'_, AppRuntimeState>,
) -> AppResult<HostRuntimeInfo> {
    Ok(build_host_runtime_info(&state).await)
}

#[tauri::command]
pub async fn toggle_host_agent(
    state: State<'_, AppRuntimeState>,
    enabled: bool,
) -> AppResult<HostRuntimeInfo> {
    if enabled {
        state.agent_server.start(state.agent_state.clone()).await?;
    } else {
        state.agent_server.stop().await;
    }

    // 仅在启停成功后更新持久化配置
    {
        let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
        let mut next = cfg.clone();
        next.host.enabled = enabled;
        save_config(&next)?;
        *cfg = next;
    }

    Ok(build_host_runtime_info(&state).await)
}

#[tauri::command]
pub async fn init_sunshine(
    state: State<'_, AppRuntimeState>,
    adapter_name: String,
    output_name: String,
    allow_lan: bool,
) -> AppResult<SunshineInitSummary> {
    let (paths, username, agent_port) = {
        let cfg = state.config.read().unwrap_or_else(|e| e.into_inner());
        (
            cfg.paths.clone(),
            cfg.host.sunshine_user.clone(),
            cfg.host.agent_port,
        )
    };
    let sunshine_exe = tokio::task::spawn_blocking(move || detect_all_tools(&paths).sunshine.path)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| AppError::Sunshine("请先安装 Sunshine".to_string()))?;

    let summary = initialize_sunshine_host(
        PathBuf::from(sunshine_exe).as_path(),
        &username,
        &adapter_name,
        &output_name,
        agent_port,
        allow_lan,
        Some(&state.managed_sunshine),
    )
    .await?;

    // 仅在初始化成功后落盘新的 adapter_name / output_name
    {
        let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
        let mut next = cfg.clone();
        next.host.adapter_name = adapter_name;
        next.host.output_name = output_name;
        save_config(&next)?;
        *cfg = next;
    }

    Ok(summary)
}

/// 绑定本机已有 Sunshine 网页后台账号密码（免 UAC、不覆盖用户原密码），供远程免 PIN 自动配对与应用管理使用
#[tauri::command]
pub async fn bind_sunshine_credentials_cmd(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    username: String,
    password: String,
) -> AppResult<HostRuntimeInfo> {
    let clean_user = username.trim().to_string();
    if clean_user.is_empty()
        || clean_user.len() > 64
        || clean_user.starts_with('-')
        || clean_user.chars().any(|c| c.is_control())
    {
        return Err(AppError::InvalidInput("Sunshine 用户名格式非法".to_string()));
    }
    if password.is_empty() || password.len() > 256 || password.chars().any(|c| c.is_control()) {
        return Err(AppError::InvalidInput("Sunshine 密码不能为空或包含控制字符".to_string()));
    }

    let paths = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .paths
        .clone();
    let exe = tokio::task::spawn_blocking(move || detect_all_tools(&paths).sunshine.path)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| AppError::Sunshine("未检测到本机 Sunshine".to_string()))?;

    let client = SunshineClient::new(
        PathBuf::from(&exe).as_path(),
        clean_user.clone(),
        password.clone(),
    )?;
    client.verify_credentials().await?;

    let pw_to_save = password;
    tokio::task::spawn_blocking(move || store_sunshine_password(&pw_to_save))
        .await
        .map_err(|e| AppError::Sunshine(format!("保存凭据线程异常: {e}")))??;

    {
        let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
        let mut next = cfg.clone();
        next.host.sunshine_user = clean_user;
        save_config(&next)?;
        *cfg = next.clone();
        let _ = app.emit("config://updated", &next);
    }

    Ok(build_host_runtime_info(&state).await)
}

#[derive(Debug, Clone, Serialize)]
pub struct MoonlightPairStatusDto {
    pub paired: bool,
    pub apps: Vec<String>,
    pub error: Option<String>,
}

#[tauri::command]
pub async fn check_moonlight_paired_cmd(
    state: State<'_, AppRuntimeState>,
    host_ip: String,
) -> AppResult<MoonlightPairStatusDto> {
    let safe_ip = validate_agent_host_ip(&host_ip)?.to_string();
    let paths = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .paths
        .clone();
    let ml = tokio::task::spawn_blocking(move || detect_all_tools(&paths).moonlight.path)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| AppError::Moonlight("未检测到 Moonlight.exe".to_string()))?;

    match query_moonlight_pair_state(PathBuf::from(ml).as_path(), &safe_ip).await {
        MoonlightPairCheck::Paired(apps) => Ok(MoonlightPairStatusDto {
            paired: true,
            apps,
            error: None,
        }),
        MoonlightPairCheck::NotPaired => Ok(MoonlightPairStatusDto {
            paired: false,
            apps: Vec::new(),
            error: None,
        }),
        MoonlightPairCheck::Unreachable(err) => Ok(MoonlightPairStatusDto {
            paired: false,
            apps: Vec::new(),
            error: Some(err),
        }),
    }
}

#[tauri::command]
pub async fn start_manual_pair_cmd(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    host_ip: String,
) -> AppResult<ManualPairStartInfo> {
    let safe_ip = validate_agent_host_ip(&host_ip)?.to_string();
    let paths = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .paths
        .clone();
    let ml = tokio::task::spawn_blocking(move || detect_all_tools(&paths).moonlight.path)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| AppError::Moonlight("未检测到 Moonlight.exe".to_string()))?;

    state
        .manual_pair
        .start(PathBuf::from(ml), safe_ip, app)
        .await
}

#[tauri::command]
pub fn cancel_manual_pair_cmd(state: State<'_, AppRuntimeState>) -> AppResult<()> {
    state.manual_pair.cancel();
    Ok(())
}

#[tauri::command]
pub async fn sync_sunshine_apps_cmd(state: State<'_, AppRuntimeState>) -> AppResult<Vec<String>> {
    let (paths, username) = {
        let cfg = state.config.read().unwrap_or_else(|e| e.into_inner());
        (cfg.paths.clone(), cfg.host.sunshine_user.clone())
    };
    let exe = tokio::task::spawn_blocking(move || detect_all_tools(&paths).sunshine.path)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| AppError::Sunshine("未安装 Sunshine".to_string()))?;
    let pw = load_sunshine_password()?
        .ok_or_else(|| AppError::Sunshine("尚未初始化 Sunshine 凭据".to_string()))?;
    let client = SunshineClient::new(PathBuf::from(exe).as_path(), username, pw)?;
    let self_exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("rhinelink.exe"));
    sync_rhinelink_apps(&client, &self_exe).await
}

#[tauri::command]
pub async fn list_local_sunshine_clients(
    state: State<'_, AppRuntimeState>,
) -> AppResult<Vec<SunshinePairedClient>> {
    let (paths, username) = {
        let cfg = state.config.read().unwrap_or_else(|e| e.into_inner());
        (cfg.paths.clone(), cfg.host.sunshine_user.clone())
    };
    let exe = tokio::task::spawn_blocking(move || detect_all_tools(&paths).sunshine.path)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| AppError::Sunshine("未安装 Sunshine".to_string()))?;
    let pw = load_sunshine_password()?
        .ok_or_else(|| AppError::Sunshine("尚未初始化 Sunshine 凭据".to_string()))?;
    let client = SunshineClient::new(PathBuf::from(exe).as_path(), username, pw)?;
    client.list_clients().await
}

#[tauri::command]
pub async fn unpair_sunshine_client(
    state: State<'_, AppRuntimeState>,
    uuid: String,
) -> AppResult<()> {
    let (paths, username) = {
        let cfg = state.config.read().unwrap_or_else(|e| e.into_inner());
        (cfg.paths.clone(), cfg.host.sunshine_user.clone())
    };
    let exe = tokio::task::spawn_blocking(move || detect_all_tools(&paths).sunshine.path)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| AppError::Sunshine("未安装 Sunshine".to_string()))?;
    let pw = load_sunshine_password()?
        .ok_or_else(|| AppError::Sunshine("尚未初始化 Sunshine 凭据".to_string()))?;
    let client = SunshineClient::new(PathBuf::from(exe).as_path(), username, pw)?;
    client.unpair_client(&uuid).await
}

#[tauri::command]
pub fn respond_trust_request(
    state: State<'_, AppRuntimeState>,
    request_id: String,
    approve: bool,
) -> AppResult<()> {
    resolve_trust_request(&state.agent_state, &request_id, approve).map_err(AppError::Auth)
}

#[tauri::command]
pub fn revoke_trusted_client(state: State<'_, AppRuntimeState>, key_id: String) -> AppResult<()> {
    let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
    let mut next = cfg.clone();
    next.trusted_clients.retain(|c| c.key_id != key_id);
    save_config(&next)?;
    *cfg = next;
    Ok(())
}

#[tauri::command]
pub async fn request_remote_trust(
    state: State<'_, AppRuntimeState>,
    host_ip: String,
) -> AppResult<TrustInitResponse> {
    let safe_ip = validate_agent_host_ip(&host_ip)?.to_string();
    let port = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .host
        .agent_port;
    let name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "RhineLink-Client".to_string());
    state.agent_client.request_trust(&safe_ip, port, &name).await
}

#[tauri::command]
pub async fn check_remote_trust(
    state: State<'_, AppRuntimeState>,
    host_ip: String,
) -> AppResult<bool> {
    let safe_ip = validate_agent_host_ip(&host_ip)?.to_string();
    let port = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .host
        .agent_port;
    state.agent_client.check_trust_status(&safe_ip, port).await
}

#[tauri::command]
pub async fn get_remote_displays(
    state: State<'_, AppRuntimeState>,
    host_ip: String,
) -> AppResult<Vec<DisplayInfo>> {
    let safe_ip = validate_agent_host_ip(&host_ip)?.to_string();
    let port = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .host
        .agent_port;
    state.agent_client.list_displays(&safe_ip, port).await
}

#[tauri::command]
pub async fn get_remote_apps(
    state: State<'_, AppRuntimeState>,
    host_ip: String,
) -> AppResult<Vec<SunshineApp>> {
    let safe_ip = validate_agent_host_ip(&host_ip)?.to_string();
    let port = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .host
        .agent_port;
    state.agent_client.list_sunshine_apps(&safe_ip, port).await
}

#[tauri::command]
pub async fn select_remote_display(
    state: State<'_, AppRuntimeState>,
    host_ip: String,
    output_name: String,
) -> AppResult<()> {
    let safe_ip = validate_agent_host_ip(&host_ip)?.to_string();
    let port = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .host
        .agent_port;
    state
        .agent_client
        .select_display(&safe_ip, port, &output_name)
        .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn connect_host(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    host_ip: String,
    host_name: String,
    profile_id: String,
    overrides: Option<ProfileOverrides>,
    auto_pair: Option<bool>,
) -> AppResult<SessionSnapshot> {
    let safe_ip = validate_agent_host_ip(&host_ip)?.to_string();

    let (paths, base_profile, agent_port, clipboard_mode) = {
        let cfg = state.config.read().unwrap_or_else(|e| e.into_inner());
        let base_profile = cfg
            .find_profile(&profile_id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("未找到场景预设: {profile_id}")))?;
        (
            cfg.paths.clone(),
            base_profile,
            cfg.host.agent_port,
            cfg.client.clipboard_sync.clone(),
        )
    };

    let final_profile = match &overrides {
        Some(ov) => base_profile.apply_overrides(ov),
        None => base_profile,
    };
    final_profile.validate()?;

    let ml = tokio::task::spawn_blocking(move || detect_all_tools(&paths).moonlight.path)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| AppError::Moonlight("未检测到 Moonlight.exe".to_string()))?;

    let snap = state
        .session
        .start_session(
            PathBuf::from(ml),
            state.agent_client.clone(),
            state.clipboard.clone(),
            clipboard_mode,
            safe_ip.clone(),
            host_name.clone(),
            agent_port,
            final_profile,
            auto_pair.unwrap_or(true),
            Some(app.clone()),
        )
        .await?;

    // 会话成功启动后再持久化最近连接设备并置顶（devices[0] 永远是最近连接）
    {
        let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
        let mut next = cfg.clone();
        let existing = next
            .devices
            .iter()
            .find(|d| d.ts_ip == safe_ip)
            .map(|d| (d.mac.clone(), d.wol_relay.clone(), d.manual))
            .unwrap_or_default();
        next.upsert_device(SavedDevice {
            name: host_name,
            ts_ip: safe_ip,
            mac: existing.0,
            wol_relay: existing.1,
            last_profile: profile_id,
            last_connected_at: Some(Utc::now().to_rfc3339()),
            manual: existing.2,
        });
        if save_config(&next).is_ok() {
            *cfg = next.clone();
            let _ = app.emit("config://updated", &next);
        }
    }

    Ok(snap)
}

#[tauri::command]
pub async fn disconnect_session(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    quit_remote_app: Option<bool>,
) -> AppResult<()> {
    let paths = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .paths
        .clone();
    let ml = tokio::task::spawn_blocking(move || {
        detect_all_tools(&paths).moonlight.path.map(PathBuf::from)
    })
    .await
    .ok()
    .flatten();

    state
        .session
        .stop_session(
            ml,
            quit_remote_app.unwrap_or(false),
            Some(&state.clipboard),
            Some(app),
        )
        .await
}

#[tauri::command]
pub fn get_session_state(state: State<'_, AppRuntimeState>) -> SessionSnapshot {
    state.session.current()
}

#[tauri::command]
pub fn save_profile(
    state: State<'_, AppRuntimeState>,
    mut profile: Profile,
) -> AppResult<Vec<Profile>> {
    profile.validate()?;
    let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
    let mut next = cfg.clone();
    if let Some(existing) = next.profile.iter_mut().find(|p| p.id == profile.id) {
        // 强制保留原 builtin 标志，防止客户端将内置预设篡改为 builtin=false 后删除
        profile.builtin = existing.builtin;
        *existing = profile;
    } else {
        profile.builtin = false;
        next.profile.push(profile);
    }
    save_config(&next)?;
    let list = next.profile.clone();
    *cfg = next;
    Ok(list)
}

#[tauri::command]
pub fn delete_profile(
    state: State<'_, AppRuntimeState>,
    profile_id: String,
) -> AppResult<Vec<Profile>> {
    let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
    if cfg.profile.iter().any(|p| p.id == profile_id && p.builtin) {
        return Err(AppError::InvalidInput(
            "内置场景预设不可删除，仅可编辑参数".to_string(),
        ));
    }
    let mut next = cfg.clone();
    next.profile.retain(|p| p.id != profile_id);
    save_config(&next)?;
    let list = next.profile.clone();
    *cfg = next;
    Ok(list)
}

#[tauri::command]
pub async fn send_file_cmd(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    file_path: String,
    host_ip: String,
    host_name: String,
    fallback_taildrop: bool,
) -> AppResult<TransferProgress> {
    let safe_ip = validate_agent_host_ip(&host_ip)?.to_string();
    let (paths, port) = {
        let cfg = state.config.read().unwrap_or_else(|e| e.into_inner());
        (cfg.paths.clone(), cfg.host.agent_port)
    };
    let ts_path = tokio::task::spawn_blocking(move || {
        detect_all_tools(&paths).tailscale.path.map(PathBuf::from)
    })
    .await
    .ok()
    .flatten();

    send_file_to_host(
        &state.agent_client,
        ts_path.as_deref(),
        PathBuf::from(file_path).as_path(),
        &safe_ip,
        &host_name,
        port,
        fallback_taildrop,
        Some(&app),
    )
    .await
}

#[tauri::command]
pub async fn remote_power_cmd(
    state: State<'_, AppRuntimeState>,
    host_ip: String,
    action: String,
) -> AppResult<()> {
    let safe_ip = validate_agent_host_ip(&host_ip)?.to_string();
    if !matches!(action.as_str(), "lock" | "sleep" | "restart" | "shutdown") {
        return Err(AppError::Power(format!("不支持的电源操作: {action}")));
    }
    let port = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .host
        .agent_port;
    state.agent_client.power_action(&safe_ip, port, &action).await
}

#[tauri::command]
pub async fn wake_host_cmd(
    state: State<'_, AppRuntimeState>,
    mac: String,
    relay_ip: Option<String>,
) -> AppResult<()> {
    let port = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .host
        .agent_port;
    match relay_ip {
        Some(rip) if !rip.trim().is_empty() => {
            let safe_relay = validate_agent_host_ip(&rip)?.to_string();
            state
                .agent_client
                .send_wol_via_relay(&safe_relay, port, &mac)
                .await
        }
        _ => tokio::task::spawn_blocking(move || send_wol_packet(&mac, None))
            .await
            .map_err(|e| AppError::Power(format!("WOL 线程异常: {e}")))?,
    }
}

#[tauri::command]
pub async fn run_diagnostics_cmd(
    state: State<'_, AppRuntimeState>,
    target_ip: Option<String>,
) -> AppResult<DiagnosticsReport> {
    let safe_target = match target_ip.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(ip) => Some(validate_agent_host_ip(ip)?.to_string()),
        None => None,
    };
    let cfg = state.config.read().unwrap_or_else(|e| e.into_inner()).clone();
    Ok(run_full_diagnostics(&cfg, safe_target.as_deref()).await)
}

#[tauri::command]
pub async fn apply_diagnostic_fix(
    state: State<'_, AppRuntimeState>,
    fix_action: String,
) -> AppResult<String> {
    match fix_action.as_str() {
        "install_sunshine" => {
            launch_winget_install("LizardByte.Sunshine")?;
            Ok("已打开 winget 安装窗口安装 Sunshine".to_string())
        }
        "install_tailscale" => {
            launch_winget_install("Tailscale.Tailscale")?;
            Ok("已打开 winget 安装窗口安装 Tailscale".to_string())
        }
        "install_moonlight" => {
            launch_winget_install("MoonlightGameStreamingProject.Moonlight")?;
            Ok("已打开 winget 安装窗口安装 Moonlight".to_string())
        }
        "start_sunshine" => {
            let paths = state
                .config
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .paths
                .clone();
            let runner = state.managed_sunshine.clone();
            tokio::task::spawn_blocking(move || -> AppResult<String> {
                if has_windows_sunshine_service() {
                    run_or_elevate(&ElevatedTask::RestartSunshineService)?;
                    Ok("已启动 SunshineService 服务".to_string())
                } else {
                    let exe = detect_all_tools(&paths).sunshine.path.ok_or_else(|| {
                        AppError::Sunshine("未找到便携版 Sunshine 可执行文件".to_string())
                    })?;
                    runner.start(PathBuf::from(exe).as_path())?;
                    Ok("已以用户态启动便携版 Sunshine".to_string())
                }
            })
            .await
            .map_err(|e| AppError::Sunshine(format!("启动 Sunshine 任务异常: {e}")))?
        }
        "fix_adapter" => {
            let paths = state
                .config
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .paths
                .clone();
            let runner = state.managed_sunshine.clone();
            let best_gpu = tokio::task::spawn_blocking(move || -> AppResult<String> {
                let best_gpu = detect_primary_gpu()
                    .ok_or_else(|| AppError::Display("未检测到可用物理显卡".to_string()))?;
                let sunshine_exe = detect_all_tools(&paths)
                    .sunshine
                    .path
                    .ok_or_else(|| AppError::Sunshine("未安装 Sunshine".to_string()))?;
                let exe_path = PathBuf::from(&sunshine_exe);
                let conf_path = sunshine_config_dir(&exe_path).join("sunshine.conf");
                let updates: BTreeMap<String, String> = build_recommended_conf(&best_gpu, "");
                let has_service = has_windows_sunshine_service();
                run_or_elevate(&ElevatedTask::WriteSunshineConf {
                    conf_path: conf_path.to_string_lossy().to_string(),
                    updates,
                    restart_service: has_service,
                })?;
                if !has_service {
                    runner.stop();
                    runner.start(&exe_path)?;
                }
                Ok(best_gpu)
            })
            .await
            .map_err(|e| AppError::Display(format!("修正编码适配器异常: {e}")))??;

            {
                let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
                let mut next = cfg.clone();
                next.host.adapter_name = best_gpu.clone();
                save_config(&next)?;
                *cfg = next;
            }
            Ok(format!("已将 Sunshine 编码适配器修正为 {best_gpu} 并重启"))
        }
        "tighten_firewall" => {
            let port = state
                .config
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .host
                .agent_port;
            tokio::task::spawn_blocking(move || {
                run_or_elevate(&ElevatedTask::TightenFirewall {
                    allow_lan: true,
                    agent_port: port,
                })
            })
            .await
            .map_err(|e| AppError::Elevation(format!("收紧防火墙异常: {e}")))??;
            Ok("已收紧防火墙规则（仅放行 Tailscale 100.64.0.0/10 与本地局域网，封禁 47990 外部访问）".to_string())
        }
        "disable_office_yuv444" => {
            let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
            let mut next = cfg.clone();
            if let Some(office) = next.profile.iter_mut().find(|p| p.id == "office") {
                office.yuv444 = false;
            }
            save_config(&next)?;
            *cfg = next;
            Ok("已在办公预设中关闭 YUV 4:4:4".to_string())
        }
        other => Err(AppError::InvalidInput(format!("未知的修复动作: {other}"))),
    }
}

#[tauri::command]
pub async fn export_diagnostics_bundle_cmd(
    state: State<'_, AppRuntimeState>,
    report: DiagnosticsReport,
) -> AppResult<String> {
    let cfg = state.config.read().unwrap_or_else(|e| e.into_inner()).clone();
    export_diagnostics_zip(&cfg, &report).await
}

async fn build_easytier_status(state: &AppRuntimeState) -> EasyTierRuntimeStatus {
    let cfg = state.config.read().unwrap_or_else(|e| e.into_inner()).clone();
    let running = state.managed_easytier.is_running();
    let elevated_supervisor = state.managed_easytier.is_elevated_supervisor();
    let last_error = state.managed_easytier.last_error();
    let has_secret = has_network_secret();

    let paths = cfg.paths.clone();
    let cli_opt = tokio::task::spawn_blocking(move || {
        detect_all_tools(&paths)
            .easytier
            .path
            .and_then(|p| easytier_cli_for_core(PathBuf::from(p).as_path()))
    })
    .await
    .ok()
    .flatten();

    if let Some(cli) = cli_opt {
        let connectors =
            crate::easytier::status::fetch_connectors(&cli, cfg.easytier.rpc_port).await;
        if let Ok((snap, nat)) = crate::easytier::status::fetch_status(
            &cli,
            cfg.easytier.rpc_port,
            &cfg.easytier.network_name,
        )
        .await
        {
            return EasyTierRuntimeStatus {
                running: true,
                elevated_supervisor,
                version: Some(snap.version),
                virtual_ipv4: snap
                    .self_node
                    .as_ref()
                    .map(|n| n.ip4.clone())
                    .filter(|s| !s.is_empty()),
                hostname: snap.self_node.as_ref().map(|n| n.hostname.clone()),
                network_name: cfg.easytier.network_name,
                has_secret,
                nat_type: nat,
                peer_count: snap.peers.len(),
                rpc_port: cfg.easytier.rpc_port,
                connectors,
                last_error,
            };
        }
        return EasyTierRuntimeStatus {
            running,
            elevated_supervisor,
            version: None,
            virtual_ipv4: None,
            hostname: None,
            network_name: cfg.easytier.network_name,
            has_secret,
            nat_type: "Unknown".to_string(),
            peer_count: 0,
            rpc_port: cfg.easytier.rpc_port,
            connectors,
            last_error,
        };
    }

    EasyTierRuntimeStatus {
        running,
        elevated_supervisor,
        version: None,
        virtual_ipv4: None,
        hostname: None,
        network_name: cfg.easytier.network_name,
        has_secret,
        nat_type: "Unknown".to_string(),
        peer_count: 0,
        rpc_port: cfg.easytier.rpc_port,
        connectors: Vec::new(),
        last_error,
    }
}

#[tauri::command]
pub async fn get_easytier_status(
    state: State<'_, AppRuntimeState>,
) -> AppResult<EasyTierRuntimeStatus> {
    Ok(build_easytier_status(&state).await)
}

#[derive(Debug, Clone, Serialize)]
pub struct GeneratedEasyTierRoom {
    pub network_name: String,
    pub network_secret: String,
    pub invite_code: String,
}

#[tauri::command]
pub fn generate_easytier_room_cmd(
    state: State<'_, AppRuntimeState>,
) -> AppResult<GeneratedEasyTierRoom> {
    let nodes = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .easytier
        .public_nodes
        .clone();
    let (network_name, network_secret) = generate_random_room();
    let invite_code = encode_invite_code(&EasyTierInvitePayload {
        network_name: network_name.clone(),
        network_secret: network_secret.clone(),
        public_nodes: nodes,
    })?;
    Ok(GeneratedEasyTierRoom {
        network_name,
        network_secret,
        invite_code,
    })
}

#[tauri::command]
pub fn export_easytier_invite_cmd(state: State<'_, AppRuntimeState>) -> AppResult<String> {
    let cfg = state.config.read().unwrap_or_else(|e| e.into_inner()).clone();
    let secret = load_network_secret()?.ok_or_else(|| {
        AppError::Config("当前尚未保存组网房间密钥，请先配置或生成房间".to_string())
    })?;
    encode_invite_code(&EasyTierInvitePayload {
        network_name: cfg.easytier.network_name,
        network_secret: secret,
        public_nodes: cfg.easytier.public_nodes,
    })
}

#[tauri::command]
pub fn import_easytier_invite_cmd(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    invite_code: String,
) -> AppResult<AppConfig> {
    let payload = decode_invite_code(&invite_code)?;
    save_network_secret(&payload.network_secret)?;

    let saved = {
        let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
        let mut next = cfg.clone();
        next.network_mode = NetworkMode::Easytier;
        next.easytier.network_name = payload.network_name;
        next.easytier.public_nodes = payload.public_nodes;
        next.easytier.private_mode = false;
        next.easytier.enabled = true;
        save_config(&next)?;
        *cfg = next.clone();
        next
    };
    let _ = app.emit("config://updated", &saved);
    Ok(saved)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn save_easytier_config_cmd(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    network_name: String,
    network_secret: Option<String>,
    public_nodes: Vec<String>,
    virtual_ipv4: String,
    latency_first: bool,
    enable_kcp_proxy: bool,
    private_mode: bool,
    enabled: bool,
) -> AppResult<AppConfig> {
    let clean_name = network_name.trim().to_string();
    validate_network_name(&clean_name)?;
    validate_virtual_ipv4_opt(&virtual_ipv4)?;

    let mut clean_nodes = Vec::new();
    for n in public_nodes {
        if !n.trim().is_empty() {
            clean_nodes.push(validate_peer_uri(&n)?);
        }
    }
    if clean_nodes.is_empty() {
        clean_nodes = default_public_nodes();
    }

    if let Some(sec) = network_secret.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        save_network_secret(sec)?;
    }

    let saved = {
        let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
        let mut next = cfg.clone();
        next.network_mode = NetworkMode::Easytier;
        next.easytier.network_name = clean_name;
        next.easytier.public_nodes = clean_nodes;
        next.easytier.virtual_ipv4 = virtual_ipv4.trim().to_string();
        next.easytier.latency_first = latency_first;
        next.easytier.enable_kcp_proxy = enable_kcp_proxy;
        next.easytier.private_mode = private_mode;
        next.easytier.enabled = enabled;
        save_config(&next)?;
        *cfg = next.clone();
        next
    };
    let _ = app.emit("config://updated", &saved);
    Ok(saved)
}

#[tauri::command]
pub async fn toggle_easytier_cmd(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    start: bool,
) -> AppResult<EasyTierRuntimeStatus> {
    if !start {
        state.managed_easytier.stop();
        {
            let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
            let mut next = cfg.clone();
            next.easytier.enabled = false;
            save_config(&next)?;
            *cfg = next.clone();
            let _ = app.emit("config://updated", &next);
        }
        return Ok(build_easytier_status(&state).await);
    }

    let cfg = state.config.read().unwrap_or_else(|e| e.into_inner()).clone();
    let paths = cfg.paths.clone();
    let core_exe = tokio::task::spawn_blocking(move || detect_all_tools(&paths).easytier.path)
        .await
        .map_err(|e| AppError::Other(format!("探测 EasyTier 异常: {e}")))?
        .ok_or_else(|| {
            AppError::NotFound("未找到内置 EasyTier，请在设置页一键下载或使用离线整合包".to_string())
        })?;

    let hostname = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "RhineLink-PC".to_string());
    let et_cfg = cfg.easytier.clone();
    let runner = state.managed_easytier.clone();
    let core_pb = PathBuf::from(&core_exe);

    tokio::task::spawn_blocking(move || runner.start(&core_pb, &et_cfg, &hostname))
        .await
        .map_err(|e| AppError::Other(format!("启动 EasyTier 线程异常: {e}")))??;

    // 持久化开启状态
    {
        let mut c = state.config.write().unwrap_or_else(|e| e.into_inner());
        let mut next = c.clone();
        next.network_mode = NetworkMode::Easytier;
        next.easytier.enabled = true;
        save_config(&next)?;
        *c = next.clone();
        let _ = app.emit("config://updated", &next);
    }

    // 最多等待 8 秒让公共节点握手与 DHCP 分配虚拟 IP（实测通常 3-4 秒完成），就绪后立即重绑 Host Agent
    if let Some(cli) = easytier_cli_for_core(PathBuf::from(&core_exe).as_path()) {
        for _ in 0..16 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            if let Ok(ip) = crate::easytier::status::get_self_ipv4(&cli, cfg.easytier.rpc_port).await
            {
                if cfg.host.enabled {
                    let target = std::net::SocketAddr::new(
                        std::net::IpAddr::V4(ip),
                        cfg.host.agent_port,
                    );
                    let _ = state
                        .agent_server
                        .start_on_addr(target, state.agent_state.clone())
                        .await;
                }
                break;
            }
        }
    }

    let status = build_easytier_status(&state).await;
    Ok(status)
}

#[tauri::command]
pub fn add_manual_device_cmd(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    name: String,
    ip: String,
    mac: Option<String>,
) -> AppResult<AppConfig> {
    let clean_name = name.trim().to_string();
    if clean_name.is_empty() || clean_name.len() > 64 {
        return Err(AppError::InvalidInput("设备名称长度需在 1 到 64 个字符之间".to_string()));
    }
    let valid_ip = validate_agent_host_ip(&ip)?.to_string();
    let saved = {
        let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
        let mut next = cfg.clone();
        let existing_profile = next
            .devices
            .iter()
            .find(|d| d.ts_ip == valid_ip)
            .map(|d| d.last_profile.clone())
            .unwrap_or_else(|| next.client.default_profile.clone());
        next.upsert_device(SavedDevice {
            name: clean_name,
            ts_ip: valid_ip,
            mac: mac.unwrap_or_default().trim().to_string(),
            wol_relay: String::new(),
            last_profile: existing_profile,
            last_connected_at: None,
            manual: true,
        });
        save_config(&next)?;
        *cfg = next.clone();
        next
    };
    let _ = app.emit("config://updated", &saved);
    Ok(saved)
}

#[tauri::command]
pub fn remove_manual_device_cmd(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    ip: String,
) -> AppResult<AppConfig> {
    let saved = {
        let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
        let mut next = cfg.clone();
        next.devices.retain(|d| !(d.ts_ip == ip.trim() && d.manual));
        save_config(&next)?;
        *cfg = next.clone();
        next
    };
    let _ = app.emit("config://updated", &saved);
    Ok(saved)
}
