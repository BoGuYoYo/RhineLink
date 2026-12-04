pub mod agent;
pub mod client;
pub mod clipboard;
pub mod commands;
pub mod config;
pub mod diagnostics;
pub mod display;
pub mod elevate;
pub mod error;
pub mod logging;
pub mod moonlight;
pub mod paths;
pub mod power;
pub mod profiles;
pub mod runtime;
pub mod secrets;
pub mod sunshine;
pub mod tailscale;
pub mod transfer;
pub mod tray;
pub mod wol;

use crate::agent::auth::{DeviceIdentity, NonceReplayGuard};
use crate::agent::routes::AgentState;
use crate::agent::server::AgentServerController;
use crate::agent::ws::WsMessage;
use crate::client::agent_client::AgentClient;
use crate::clipboard::ClipboardSyncHandle;
use crate::commands::AppRuntimeState;
use crate::config::load_or_create_config;
use crate::display::restore_display_backup;
use crate::logging::init_logging;
use crate::moonlight::session::SessionManager;
use crate::paths::detect_all_tools;
use crate::tailscale::status::fetch_status;
use crate::tailscale::probe_agent;
use crate::tray::{setup_tray, show_main_window};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use tauri::{Emitter, Manager};
use tokio::sync::broadcast;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let cfg = load_or_create_config().unwrap_or_default();
    let _log_guard = init_logging(&cfg.log_level);

    // 崩溃恢复：若上次串流意外退出遗留了 display_backup.json，启动时自动还原显示器模式
    if let Ok(true) = restore_display_backup() {
        tracing::info!("检测到上次异常退出的显示模式备份，已自动恢复原分辨率与刷新率");
    }

    let identity = Arc::new(DeviceIdentity::load_or_create().unwrap_or_else(|_| DeviceIdentity::generate()));
    let config_arc = Arc::new(RwLock::new(cfg.clone()));
    let (ws_tx, _) = broadcast::channel::<WsMessage>(64);
    let clipboard = ClipboardSyncHandle::new(Some(ws_tx.clone()));
    let agent_client = AgentClient::new(identity.clone());
    let agent_server = Arc::new(AgentServerController::default());
    let session = Arc::new(SessionManager::default());
    let managed_sunshine = Arc::new(crate::runtime::ManagedSunshineRunner::default());
    let last_tailscale = Arc::new(RwLock::new(None));

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .setup(move |app| {
            setup_tray(app.handle())?;

            let agent_state = AgentState {
                config: config_arc.clone(),
                identity: identity.clone(),
                replay_guard: Arc::new(NonceReplayGuard::default()),
                pending_trusts: Arc::new(RwLock::new(HashMap::new())),
                trust_rate_limit: Arc::new(RwLock::new(HashMap::new())),
                download_semaphore: Arc::new(tokio::sync::Semaphore::new(
                    crate::agent::routes::MAX_CONCURRENT_DOWNLOADS,
                )),
                upload_semaphore: Arc::new(tokio::sync::Semaphore::new(
                    crate::agent::routes::MAX_CONCURRENT_UPLOADS,
                )),
                ws_tx: ws_tx.clone(),
                clipboard: clipboard.clone(),
                app_handle: Some(app.handle().clone()),
            };

            let runtime = AppRuntimeState {
                config: config_arc.clone(),
                identity: identity.clone(),
                agent_state: agent_state.clone(),
                agent_server: agent_server.clone(),
                agent_client: agent_client.clone(),
                session: session.clone(),
                clipboard: clipboard.clone(),
                managed_sunshine: managed_sunshine.clone(),
                last_tailscale: last_tailscale.clone(),
            };
            app.manage(runtime);

            // 若开启了 Host 模式，后台自动启动控制通道 Agent (:47100)
            let start_host = config_arc.read().unwrap().host.enabled;
            if start_host {
                let srv = agent_server.clone();
                let st = agent_state.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = srv.start(st).await {
                        tracing::error!("启动 Host Agent 失败: {e}");
                    }
                });
            }

            // 后台定期清理过期的上传暂存目录（1 小时 TTL，每 10 分钟扫描一次）
            tauri::async_runtime::spawn(async move {
                loop {
                    let removed = crate::transfer::cleanup_expired_staging(
                        &crate::config::upload_staging_dir(),
                        chrono::Utc::now().timestamp(),
                    );
                    if removed > 0 {
                        tracing::info!("已自动清理 {removed} 个超时未完成的上传 staging 目录");
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(600)).await;
                }
            });

            // 后台设备轮询任务：每 5 秒刷新 Tailscale 状态，每 30 秒探测各在线 Peer 的 Host Agent
            let poll_handle = app.handle().clone();
            let poll_cfg = config_arc.clone();
            let poll_id = identity.clone();
            let poll_cache = last_tailscale.clone();
            tauri::async_runtime::spawn(async move {
                let mut tick_count: u64 = 0;
                let mut cached_agents: HashMap<String, crate::tailscale::AgentHelloInfo> =
                    HashMap::new();
                loop {
                    let (ts_path, agent_port) = {
                        let c = poll_cfg.read().unwrap();
                        (detect_all_tools(&c.paths).tailscale.path, c.host.agent_port)
                    };
                    if let Some(ts_exe) = ts_path {
                        if let Ok(mut snap) = fetch_status(PathBuf::from(ts_exe).as_path()).await {
                            let should_probe = tick_count % 6 == 0; // 每 30 秒并发探测一次 Agent
                            if should_probe {
                                let mut tasks = Vec::new();
                                for peer in &snap.peers {
                                    if peer.online {
                                        let ip = peer.ip4.clone();
                                        let id = poll_id.clone();
                                        tasks.push(tokio::spawn(async move {
                                            (ip.clone(), probe_agent(&ip, agent_port, Some(&id)).await)
                                        }));
                                    }
                                }
                                for t in tasks {
                                    if let Ok((ip, res)) = t.await {
                                        if let Some(info) = res {
                                            cached_agents.insert(ip, info);
                                        } else {
                                            cached_agents.remove(&ip);
                                        }
                                    }
                                }
                            }
                            for peer in &mut snap.peers {
                                if let Some(info) = cached_agents.get(&peer.ip4) {
                                    peer.rhinelink = Some(info.clone());
                                }
                            }
                            *poll_cache.write().unwrap() = Some(snap.clone());
                            let _ = poll_handle.emit("devices://updated", &snap);
                        }
                    }
                    tick_count = tick_count.wrapping_add(1);
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                }
            });

            // 点击窗口关闭按钮时隐藏至系统托盘（不中断 Host Agent 与串流）
            if let Some(main_win) = app.get_webview_window("main") {
                let win_clone = main_win.clone();
                main_win.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = win_clone.hide();
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::update_config,
            commands::detect_tools,
            commands::install_dependency_winget,
            commands::get_runtime_dir,
            commands::get_runtime_statuses,
            commands::install_runtime_component_cmd,
            commands::install_all_missing_runtimes_cmd,
            commands::remove_runtime_component_cmd,
            commands::toggle_managed_sunshine_cmd,
            commands::refresh_tailscale_devices,
            commands::ping_device,
            commands::get_host_runtime_info,
            commands::toggle_host_agent,
            commands::init_sunshine,
            commands::sync_sunshine_apps_cmd,
            commands::list_local_sunshine_clients,
            commands::unpair_sunshine_client,
            commands::respond_trust_request,
            commands::revoke_trusted_client,
            commands::request_remote_trust,
            commands::check_remote_trust,
            commands::get_remote_displays,
            commands::get_remote_apps,
            commands::select_remote_display,
            commands::connect_host,
            commands::disconnect_session,
            commands::get_session_state,
            commands::save_profile,
            commands::delete_profile,
            commands::send_file_cmd,
            commands::remote_power_cmd,
            commands::wake_host_cmd,
            commands::run_diagnostics_cmd,
            commands::apply_diagnostic_fix,
            commands::export_diagnostics_bundle_cmd,
        ])
        .run(tauri::generate_context!())
        .expect("启动 RhineLink 失败");
}
