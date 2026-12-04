use crate::agent::auth::DeviceIdentity;
use crate::agent::routes::{
    prune_expired_trusts, resolve_trust_request, AgentState, PendingTrustRequest,
};
use crate::agent::server::AgentServerController;
use crate::client::agent_client::{AgentClient, TrustInitResponse};
use crate::clipboard::ClipboardSyncHandle;
use crate::config::{save_config, AppConfig, SavedDevice};
use crate::diagnostics::{export_diagnostics_zip, run_full_diagnostics, DiagnosticsReport};
use crate::display::{detect_gpus, detect_primary_gpu, enumerate_displays, DisplayInfo, GpuAdapterInfo};
use crate::elevate::{run_or_elevate, ElevatedTask};
use crate::error::{AppError, AppResult};
use crate::moonlight::session::{SessionManager, SessionSnapshot};
use crate::paths::{detect_all_tools, sunshine_config_dir, DetectedTools};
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
    initialize_sunshine_host, launch_winget_install, query_sunshine_service, validate_winget_id,
    SunshineInitSummary, SunshineServiceStatus,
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
use tauri::{AppHandle, State};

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
    Ok(state.config.read().unwrap().clone())
}

#[tauri::command]
pub fn update_config(state: State<'_, AppRuntimeState>, new_config: AppConfig) -> AppResult<AppConfig> {
    save_config(&new_config)?;
    *state.config.write().unwrap() = new_config.clone();
    Ok(new_config)
}

#[tauri::command]
pub fn detect_tools(state: State<'_, AppRuntimeState>) -> AppResult<DetectedTools> {
    let mut cfg = state.config.write().unwrap();
    let detected = detect_all_tools(&cfg.paths);
    let mut changed = false;
    if cfg.paths.tailscale.is_empty() {
        if let Some(p) = &detected.tailscale.path {
            cfg.paths.tailscale = p.clone();
            changed = true;
        }
    }
    if cfg.paths.sunshine.is_empty() {
        if let Some(p) = &detected.sunshine.path {
            cfg.paths.sunshine = p.clone();
            changed = true;
        }
    }
    if cfg.paths.moonlight.is_empty() {
        if let Some(p) = &detected.moonlight.path {
            cfg.paths.moonlight = p.clone();
            changed = true;
        }
    }
    if changed {
        save_config(&cfg)?;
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
        let m = state.config.read().unwrap().github_mirror.clone();
        if m.trim().is_empty() { None } else { Some(m) }
    });

    // 若即将更新托管版 Sunshine，先停止正在运行的便携进程以免占用 exe 文件锁
    if matches!(component, RuntimeComponent::Sunshine) {
        state.managed_sunshine.stop();
    }

    let receipt = install_managed_component(component, effective_mirror.as_deref(), Some(&app)).await?;

    // 安装完成后自动同步 config.paths，使其立刻生效
    {
        let mut cfg = state.config.write().unwrap();
        match component {
            RuntimeComponent::Moonlight => {
                if let Some(p) = find_managed_executable(RuntimeComponent::Moonlight) {
                    cfg.paths.moonlight = p.to_string_lossy().to_string();
                }
            }
            RuntimeComponent::Sunshine => {
                if let Some(p) = find_managed_executable(RuntimeComponent::Sunshine) {
                    cfg.paths.sunshine = p.to_string_lossy().to_string();
                }
            }
            RuntimeComponent::SunshineMsi => {
                cfg.paths.sunshine.clear();
                let det = detect_all_tools(&cfg.paths);
                if let Some(p) = det.sunshine.path {
                    cfg.paths.sunshine = p;
                }
            }
            RuntimeComponent::Tailscale => {
                cfg.paths.tailscale.clear();
                let det = detect_all_tools(&cfg.paths);
                if let Some(p) = det.tailscale.path {
                    cfg.paths.tailscale = p;
                }
            }
        }
        save_config(&cfg)?;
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
        let m = state.config.read().unwrap().github_mirror.clone();
        if m.trim().is_empty() { None } else { Some(m) }
    });

    let detected = {
        let cfg = state.config.read().unwrap();
        detect_all_tools(&cfg.paths)
    };

    let mut installed = Vec::new();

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
        res?;
        installed.push("Moonlight".to_string());
    }
    if let Some(res) = ss_res {
        res?;
        installed.push("Sunshine".to_string());
    }

    // 2. 若系统未装 Tailscale，拉起官方 MSI 静默安装（仅一次 UAC）
    if !detected.tailscale.found {
        install_managed_component(
            RuntimeComponent::Tailscale,
            effective_mirror.as_deref(),
            Some(&app),
        )
        .await?;
        installed.push("Tailscale".to_string());
    }

    // 刷新并保存探测路径
    {
        let mut cfg = state.config.write().unwrap();
        let fresh = detect_all_tools(&cfg.paths);
        if let Some(p) = fresh.moonlight.path {
            cfg.paths.moonlight = p;
        }
        if let Some(p) = fresh.sunshine.path {
            cfg.paths.sunshine = p;
        }
        if let Some(p) = fresh.tailscale.path {
            cfg.paths.tailscale = p;
        }
        save_config(&cfg)?;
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
    let mut cfg = state.config.write().unwrap();
    let root = runtime_root_dir();
    match component {
        RuntimeComponent::Moonlight => {
            if PathBuf::from(&cfg.paths.moonlight).starts_with(&root) {
                cfg.paths.moonlight.clear();
            }
        }
        RuntimeComponent::Sunshine | RuntimeComponent::SunshineMsi => {
            if PathBuf::from(&cfg.paths.sunshine).starts_with(&root) {
                cfg.paths.sunshine.clear();
            }
        }
        RuntimeComponent::Tailscale => {}
    }
    save_config(&cfg)?;
    Ok(())
}

#[tauri::command]
pub fn toggle_managed_sunshine_cmd(
    state: State<'_, AppRuntimeState>,
    start: bool,
) -> AppResult<HostRuntimeInfo> {
    if start {
        let exe = {
            let cfg = state.config.read().unwrap();
            detect_all_tools(&cfg.paths).sunshine.path
        }
        .ok_or_else(|| AppError::Sunshine("未找到 Sunshine，请先下载内置托管版或安装系统版".to_string()))?;
        state.managed_sunshine.start(PathBuf::from(exe).as_path())?;
    } else {
        state.managed_sunshine.stop();
    }
    get_host_runtime_info(state)
}

#[tauri::command]
pub async fn refresh_tailscale_devices(
    state: State<'_, AppRuntimeState>,
) -> AppResult<TailscaleSnapshot> {
    let (ts_path, agent_port) = {
        let cfg = state.config.read().unwrap();
        let tools = detect_all_tools(&cfg.paths);
        (tools.tailscale.path, cfg.host.agent_port)
    };

    let Some(ts_exe) = ts_path else {
        return Err(AppError::Tailscale("未检测到 Tailscale 可执行文件".to_string()));
    };

    let mut snap = fetch_status(PathBuf::from(ts_exe).as_path()).await?;

    // 并发探测所有在线 Peer 的 RhineLink Host Agent
    let mut handles = Vec::new();
    for (idx, peer) in snap.peers.iter().enumerate() {
        if peer.online {
            let ip = peer.ip4.clone();
            let id = state.identity.clone();
            handles.push(tokio::spawn(async move {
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

    *state.last_tailscale.write().unwrap() = Some(snap.clone());
    Ok(snap)
}

#[tauri::command]
pub async fn ping_device(
    state: State<'_, AppRuntimeState>,
    target_ip: String,
) -> AppResult<(PingResult, ProfileRecommendation)> {
    let ts_path = {
        let cfg = state.config.read().unwrap();
        detect_all_tools(&cfg.paths).tailscale.path
    }
    .ok_or_else(|| AppError::Tailscale("未找到 Tailscale".to_string()))?;

    let ping = ping_peer(PathBuf::from(ts_path).as_path(), &target_ip, 3).await?;
    let rec = recommend_for_link(ping.link.is_direct(), ping.latency_ms);
    Ok((ping, rec))
}

#[tauri::command]
pub fn get_host_runtime_info(state: State<'_, AppRuntimeState>) -> AppResult<HostRuntimeInfo> {
    let pending: Vec<PendingTrustRequest> = {
        let mut map = state.agent_state.pending_trusts.write().unwrap();
        prune_expired_trusts(&mut map, Utc::now().timestamp());
        map.values().cloned().collect()
    };

    Ok(HostRuntimeInfo {
        agent_running: state.agent_server.is_running(),
        agent_address: state.agent_server.bound_address(),
        key_id: state.identity.key_id.clone(),
        public_key_b64: state.identity.public_key_b64.clone(),
        sunshine_service: query_sunshine_service(),
        sunshine_creds_configured: load_sunshine_password().ok().flatten().is_some(),
        primary_mac: get_primary_mac_address(),
        gpus: detect_gpus(),
        displays: enumerate_displays(),
        pending_trusts: pending,
    })
}

#[tauri::command]
pub async fn toggle_host_agent(
    state: State<'_, AppRuntimeState>,
    enabled: bool,
) -> AppResult<HostRuntimeInfo> {
    {
        let mut cfg = state.config.write().unwrap();
        cfg.host.enabled = enabled;
        save_config(&cfg)?;
    }

    if enabled {
        state.agent_server.start(state.agent_state.clone()).await?;
    } else {
        state.agent_server.stop().await;
    }

    get_host_runtime_info(state)
}

#[tauri::command]
pub async fn init_sunshine(
    state: State<'_, AppRuntimeState>,
    adapter_name: String,
    output_name: String,
    allow_lan: bool,
) -> AppResult<SunshineInitSummary> {
    let (sunshine_exe, username, agent_port) = {
        let mut cfg = state.config.write().unwrap();
        cfg.host.adapter_name = adapter_name.clone();
        cfg.host.output_name = output_name.clone();
        save_config(&cfg)?;
        let tools = detect_all_tools(&cfg.paths);
        (
            tools.sunshine.path,
            cfg.host.sunshine_user.clone(),
            cfg.host.agent_port,
        )
    };

    let exe = sunshine_exe.ok_or_else(|| AppError::Sunshine("请先安装 Sunshine".to_string()))?;
    initialize_sunshine_host(
        PathBuf::from(exe).as_path(),
        &username,
        &adapter_name,
        &output_name,
        agent_port,
        allow_lan,
    )
    .await
}

#[tauri::command]
pub async fn sync_sunshine_apps_cmd(state: State<'_, AppRuntimeState>) -> AppResult<Vec<String>> {
    let (sunshine_exe, username) = {
        let cfg = state.config.read().unwrap();
        (
            detect_all_tools(&cfg.paths).sunshine.path,
            cfg.host.sunshine_user.clone(),
        )
    };
    let exe = sunshine_exe.ok_or_else(|| AppError::Sunshine("未安装 Sunshine".to_string()))?;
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
    let (sunshine_exe, username) = {
        let cfg = state.config.read().unwrap();
        (
            detect_all_tools(&cfg.paths).sunshine.path,
            cfg.host.sunshine_user.clone(),
        )
    };
    let exe = sunshine_exe.ok_or_else(|| AppError::Sunshine("未安装 Sunshine".to_string()))?;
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
    let (sunshine_exe, username) = {
        let cfg = state.config.read().unwrap();
        (
            detect_all_tools(&cfg.paths).sunshine.path,
            cfg.host.sunshine_user.clone(),
        )
    };
    let exe = sunshine_exe.ok_or_else(|| AppError::Sunshine("未安装 Sunshine".to_string()))?;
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
    let mut cfg = state.config.write().unwrap();
    cfg.trusted_clients.retain(|c| c.key_id != key_id);
    save_config(&cfg)?;
    Ok(())
}

#[tauri::command]
pub async fn request_remote_trust(
    state: State<'_, AppRuntimeState>,
    host_ip: String,
) -> AppResult<TrustInitResponse> {
    let port = state.config.read().unwrap().host.agent_port;
    let name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "RhineLink-Client".to_string());
    state.agent_client.request_trust(&host_ip, port, &name).await
}

#[tauri::command]
pub async fn check_remote_trust(
    state: State<'_, AppRuntimeState>,
    host_ip: String,
) -> AppResult<bool> {
    let port = state.config.read().unwrap().host.agent_port;
    state.agent_client.check_trust_status(&host_ip, port).await
}

#[tauri::command]
pub async fn get_remote_displays(
    state: State<'_, AppRuntimeState>,
    host_ip: String,
) -> AppResult<Vec<DisplayInfo>> {
    let port = state.config.read().unwrap().host.agent_port;
    state.agent_client.list_displays(&host_ip, port).await
}

#[tauri::command]
pub async fn get_remote_apps(
    state: State<'_, AppRuntimeState>,
    host_ip: String,
) -> AppResult<Vec<SunshineApp>> {
    let port = state.config.read().unwrap().host.agent_port;
    state.agent_client.list_sunshine_apps(&host_ip, port).await
}

#[tauri::command]
pub async fn select_remote_display(
    state: State<'_, AppRuntimeState>,
    host_ip: String,
    output_name: String,
) -> AppResult<()> {
    let port = state.config.read().unwrap().host.agent_port;
    state
        .agent_client
        .select_display(&host_ip, port, &output_name)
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
    let (moonlight_exe, profile, agent_port, clipboard_mode) = {
        let mut cfg = state.config.write().unwrap();
        let tools = detect_all_tools(&cfg.paths);
        let ml = tools
            .moonlight
            .path
            .ok_or_else(|| AppError::Moonlight("未检测到 Moonlight.exe".to_string()))?;
        let base_profile = cfg
            .find_profile(&profile_id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("未找到场景预设: {profile_id}")))?;
        let final_profile = match &overrides {
            Some(ov) => base_profile.apply_overrides(ov),
            None => base_profile,
        };

        // 记住最近连接设备
        let existing_mac = cfg
            .devices
            .iter()
            .find(|d| d.ts_ip == host_ip)
            .map(|d| (d.mac.clone(), d.wol_relay.clone()))
            .unwrap_or_default();
        cfg.upsert_device(SavedDevice {
            name: host_name.clone(),
            ts_ip: host_ip.clone(),
            mac: existing_mac.0,
            wol_relay: existing_mac.1,
            last_profile: profile_id.clone(),
            last_connected_at: Some(Utc::now().to_rfc3339()),
        });
        save_config(&cfg)?;

        (
            PathBuf::from(ml),
            final_profile,
            cfg.host.agent_port,
            cfg.client.clipboard_sync.clone(),
        )
    };

    state
        .session
        .start_session(
            moonlight_exe,
            state.agent_client.clone(),
            state.clipboard.clone(),
            clipboard_mode,
            host_ip,
            host_name,
            agent_port,
            profile,
            auto_pair.unwrap_or(true),
            Some(app),
        )
        .await
}

#[tauri::command]
pub async fn disconnect_session(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    quit_remote_app: Option<bool>,
) -> AppResult<()> {
    let ml = {
        let cfg = state.config.read().unwrap();
        detect_all_tools(&cfg.paths)
            .moonlight
            .path
            .map(PathBuf::from)
    };
    state
        .session
        .stop_session(ml, quit_remote_app.unwrap_or(false), Some(app))
        .await
}

#[tauri::command]
pub fn get_session_state(state: State<'_, AppRuntimeState>) -> SessionSnapshot {
    state.session.current()
}

#[tauri::command]
pub fn save_profile(state: State<'_, AppRuntimeState>, profile: Profile) -> AppResult<Vec<Profile>> {
    let mut cfg = state.config.write().unwrap();
    if let Some(existing) = cfg.profile.iter_mut().find(|p| p.id == profile.id) {
        *existing = profile;
    } else {
        cfg.profile.push(profile);
    }
    save_config(&cfg)?;
    Ok(cfg.profile.clone())
}

#[tauri::command]
pub fn delete_profile(state: State<'_, AppRuntimeState>, profile_id: String) -> AppResult<Vec<Profile>> {
    let mut cfg = state.config.write().unwrap();
    if cfg
        .profile
        .iter()
        .any(|p| p.id == profile_id && p.builtin)
    {
        return Err(AppError::InvalidInput("内置场景预设不可删除，仅可编辑参数".to_string()));
    }
    cfg.profile.retain(|p| p.id != profile_id);
    save_config(&cfg)?;
    Ok(cfg.profile.clone())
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
    let (ts_path, port) = {
        let cfg = state.config.read().unwrap();
        (
            detect_all_tools(&cfg.paths).tailscale.path.map(PathBuf::from),
            cfg.host.agent_port,
        )
    };
    send_file_to_host(
        &state.agent_client,
        ts_path.as_deref(),
        PathBuf::from(file_path).as_path(),
        &host_ip,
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
    let port = state.config.read().unwrap().host.agent_port;
    state.agent_client.power_action(&host_ip, port, &action).await
}

#[tauri::command]
pub async fn wake_host_cmd(
    state: State<'_, AppRuntimeState>,
    mac: String,
    relay_ip: Option<String>,
) -> AppResult<()> {
    let port = state.config.read().unwrap().host.agent_port;
    match relay_ip {
        Some(rip) if !rip.trim().is_empty() => {
            state.agent_client.send_wol_via_relay(&rip, port, &mac).await
        }
        _ => send_wol_packet(&mac, None),
    }
}

#[tauri::command]
pub async fn run_diagnostics_cmd(
    state: State<'_, AppRuntimeState>,
    target_ip: Option<String>,
) -> AppResult<DiagnosticsReport> {
    let cfg = state.config.read().unwrap().clone();
    Ok(run_full_diagnostics(&cfg, target_ip.as_deref()).await)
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
            run_or_elevate(&ElevatedTask::RestartSunshineService)?;
            Ok("已启动 SunshineService 服务".to_string())
        }
        "fix_adapter" => {
            let best_gpu = detect_primary_gpu()
                .ok_or_else(|| AppError::Display("未检测到可用物理显卡".to_string()))?;
            let sunshine_exe = {
                let mut cfg = state.config.write().unwrap();
                cfg.host.adapter_name = best_gpu.clone();
                save_config(&cfg)?;
                detect_all_tools(&cfg.paths).sunshine.path
            }
            .ok_or_else(|| AppError::Sunshine("未安装 Sunshine".to_string()))?;
            let conf_path =
                sunshine_config_dir(PathBuf::from(sunshine_exe).as_path()).join("sunshine.conf");
            let updates: BTreeMap<String, String> = build_recommended_conf(&best_gpu, "");
            run_or_elevate(&ElevatedTask::WriteSunshineConf {
                conf_path: conf_path.to_string_lossy().to_string(),
                updates,
                restart_service: true,
            })?;
            Ok(format!("已将 Sunshine 编码适配器修正为 {best_gpu} 并重启服务"))
        }
        "tighten_firewall" => {
            let port = state.config.read().unwrap().host.agent_port;
            run_or_elevate(&ElevatedTask::TightenFirewall {
                allow_lan: true,
                agent_port: port,
            })?;
            Ok("已收紧防火墙规则（仅放行 Tailscale 100.64.0.0/10 与本地局域网，封禁 47990 外部访问）".to_string())
        }
        "disable_office_yuv444" => {
            let mut cfg = state.config.write().unwrap();
            if let Some(office) = cfg.profile.iter_mut().find(|p| p.id == "office") {
                office.yuv444 = false;
            }
            save_config(&cfg)?;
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
    let cfg = state.config.read().unwrap().clone();
    export_diagnostics_zip(&cfg, &report).await
}
