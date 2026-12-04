use crate::agent::auth::DeviceIdentity;
use crate::agent::routes::{
    prune_expired_trusts, resolve_trust_request, AgentState, PendingTrustRequest,
};
use crate::agent::server::AgentServerController;
use crate::client::agent_client::{validate_agent_host_ip, AgentClient, TrustInitResponse};
use crate::clipboard::ClipboardSyncHandle;
use crate::config::{save_config, AppConfig, SavedDevice};
use crate::diagnostics::{export_diagnostics_zip, run_full_diagnostics, DiagnosticsReport};
use crate::display::{
    detect_gpus, detect_primary_gpu, enumerate_displays, DisplayInfo, GpuAdapterInfo,
};
use crate::elevate::{run_or_elevate, ElevatedTask};
use crate::error::{AppError, AppResult};
use crate::moonlight::session::{SessionManager, SessionSnapshot, SessionState};
use crate::paths::{
    detect_all_tools, normalize_path_for_cmp, sunshine_config_dir, validate_configured_tool_path,
    DetectedTools,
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
use crate::sunshine::load_sunshine_password;
use crate::tailscale::ping::{ping_peer, PingResult};
use crate::tailscale::status::fetch_status;
use crate::tailscale::{probe_agent, TailscaleSnapshot};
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
    pub clipboard: Arc<ClipboardSyncHandle>,
    pub managed_sunshine: Arc<ManagedSunshineRunner>,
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
pub fn update_config(
    state: State<'_, AppRuntimeState>,
    mut new_config: AppConfig,
) -> AppResult<AppConfig> {
    // 严格校验用户可配置的程序路径与参数，防止向配置注入任意二进制或恶意参数
    new_config.paths.tailscale =
        validate_configured_tool_path(&new_config.paths.tailscale, "tailscale.exe")?;
    new_config.paths.sunshine =
        validate_configured_tool_path(&new_config.paths.sunshine, "sunshine.exe")?;
    new_config.paths.moonlight =
        validate_configured_tool_path(&new_config.paths.moonlight, "Moonlight.exe")?;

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

    // 持写锁并保留服务端管理的 trusted_clients（互信仅通过专用命令变更），先落盘再提交内存态
    let mut cfg = state.config.write().unwrap_or_else(|e| e.into_inner());
    new_config.trusted_clients = cfg.trusted_clients.clone();
    save_config(&new_config)?;
    *cfg = new_config.clone();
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

    // 2. 若系统未装 Tailscale，拉起离线/官方 MSI 安装（仅一次 UAC）
    if !detected.tailscale.found && first_err.is_none() {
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

#[tauri::command]
pub async fn refresh_tailscale_devices(
    state: State<'_, AppRuntimeState>,
) -> AppResult<TailscaleSnapshot> {
    let (paths, agent_port) = {
        let cfg = state.config.read().unwrap_or_else(|e| e.into_inner());
        (cfg.paths.clone(), cfg.host.agent_port)
    };
    let ts_path = tokio::task::spawn_blocking(move || detect_all_tools(&paths).tailscale.path)
        .await
        .ok()
        .flatten();

    let Some(ts_exe) = ts_path else {
        return Err(AppError::Tailscale("未检测到 Tailscale 可执行文件".to_string()));
    };

    let mut snap = fetch_status(PathBuf::from(ts_exe).as_path()).await?;

    // 限制并发探测数量（最多同时 12 个）防止大 Tailnet 爆发建连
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
    let paths = state
        .config
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .paths
        .clone();
    let ts_path = tokio::task::spawn_blocking(move || detect_all_tools(&paths).tailscale.path)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| AppError::Tailscale("未找到 Tailscale".to_string()))?;

    let ping = ping_peer(PathBuf::from(ts_path).as_path(), &validated_ip, 3).await?;
    let rec = recommend_for_link(ping.link.is_direct(), ping.latency_ms);
    Ok((ping, rec))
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
        let existing_mac = next
            .devices
            .iter()
            .find(|d| d.ts_ip == safe_ip)
            .map(|d| (d.mac.clone(), d.wol_relay.clone()))
            .unwrap_or_default();
        next.upsert_device(SavedDevice {
            name: host_name,
            ts_ip: safe_ip,
            mac: existing_mac.0,
            wol_relay: existing_mac.1,
            last_profile: profile_id,
            last_connected_at: Some(Utc::now().to_rfc3339()),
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
