pub mod agent;
pub mod client;
pub mod clipboard;
pub mod commands;
pub mod config;
pub mod diagnostics;
pub mod display;
pub mod easytier;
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
use crate::agent::server::{AgentLifecycle, AgentServerController};
use crate::agent::ws::WsMessage;
use crate::client::agent_client::AgentClient;
use crate::clipboard::ClipboardSyncHandle;
use crate::commands::AppRuntimeState;
use crate::config::{config_path, load_or_create_config, AppConfig};
use crate::display::restore_display_backup;
use crate::logging::init_logging;
use crate::moonlight::session::SessionManager;
use crate::power::set_keep_awake;
use crate::tailscale::probe_agent;
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, RwLock};
use crate::tray::{setup_tray, show_main_window};
use tauri::{Emitter, Manager, RunEvent};
use tokio::sync::broadcast;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let cfg = match load_or_create_config() {
        Ok(c) => c,
        Err(e) => {
            // 若主配置和备份均损坏，先隔离损坏文件避免直接覆盖，再使用默认配置启动
            let p = config_path();
            if p.is_file() {
                let quarantine = p.with_file_name(format!(
                    "config.toml.corrupt.{}",
                    chrono::Utc::now().timestamp()
                ));
                let _ = std::fs::rename(&p, &quarantine);
            }
            eprintln!("加载 config.toml 失败（已隔离并回退默认配置）: {e}");
            AppConfig::default()
        }
    };
    let _log_guard = init_logging(&cfg.log_level);

    // 崩溃恢复：若上次串流意外退出遗留了 display_backup.json，启动时自动还原显示器模式
    if let Ok(true) = restore_display_backup() {
        tracing::info!("检测到上次异常退出的显示模式备份，已自动恢复原分辨率与刷新率");
    }

    let identity = Arc::new(match DeviceIdentity::load_or_create() {
        Ok(id) => id,
        Err(e) => {
            tracing::error!("加载或持久化 Ed25519 身份密钥失败，当前退回临时会话密钥: {e}");
            DeviceIdentity::generate()
        }
    });
    let config_arc = Arc::new(RwLock::new(cfg.clone()));
    let (ws_tx, _) = broadcast::channel::<WsMessage>(64);
    let clipboard = ClipboardSyncHandle::new(Some(ws_tx.clone()));
    let agent_client = AgentClient::new(identity.clone());
    let agent_server = Arc::new(AgentServerController::default());
    let session = Arc::new(SessionManager::default());
    let manual_pair = Arc::new(crate::moonlight::pair::ManualPairManager::default());
    let managed_sunshine = Arc::new(crate::runtime::ManagedSunshineRunner::default());
    let managed_easytier = Arc::new(crate::easytier::runner::ManagedEasyTierRunner::default());
    let last_tailscale = Arc::new(RwLock::new(None));

    let exit_session = session.clone();
    let exit_manual_pair = manual_pair.clone();
    let exit_sunshine = managed_sunshine.clone();
    let exit_easytier = managed_easytier.clone();
    let exit_agent = agent_server.clone();
    let exit_clipboard = clipboard.clone();

    let app = tauri::Builder::default()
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
                ws_semaphore: Arc::new(tokio::sync::Semaphore::new(
                    crate::agent::routes::MAX_CONCURRENT_WS,
                )),
                ws_tx: ws_tx.clone(),
                clipboard: clipboard.clone(),
                managed_sunshine: managed_sunshine.clone(),
                app_handle: Some(app.handle().clone()),
            };

            let runtime = AppRuntimeState {
                config: config_arc.clone(),
                identity: identity.clone(),
                agent_state: agent_state.clone(),
                agent_server: agent_server.clone(),
                agent_client: agent_client.clone(),
                session: session.clone(),
                manual_pair: manual_pair.clone(),
                clipboard: clipboard.clone(),
                managed_sunshine: managed_sunshine.clone(),
                managed_easytier: managed_easytier.clone(),
                last_tailscale: last_tailscale.clone(),
            };
            app.manage(runtime);

            // 若开启了 Host 模式，后台自动启动控制通道 Agent (:47100)
            let start_host = config_arc
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .host
                .enabled;
            if start_host {
                let srv = agent_server.clone();
                let st = agent_state.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = srv.start(st).await {
                        tracing::error!("启动 Host Agent 失败: {e}");
                    }
                });
            }

            // 后台定期清理过期的上传暂存目录（1 小时 TTL，每 10 分钟在阻塞线程池扫描一次）
            tauri::async_runtime::spawn(async move {
                loop {
                    let removed = tokio::task::spawn_blocking(|| {
                        crate::transfer::cleanup_expired_staging(
                            &crate::config::upload_staging_dir(),
                            chrono::Utc::now().timestamp(),
                        )
                    })
                    .await
                    .unwrap_or(0);
                    if removed > 0 {
                        tracing::info!("已自动清理 {removed} 个超时未完成的上传 staging 目录");
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(600)).await;
                }
            });

            // 后台设备轮询任务：每 5 秒按当前组网模式（EasyTier / Tailscale / Direct）刷新状态，
            // 每 30 秒探测在线节点 Agent；若启动时虚拟网卡尚未就绪导致 Agent 回退 127.0.0.1，一旦虚拟 IP 就绪即自动重绑。
            let poll_handle = app.handle().clone();
            let poll_cfg = config_arc.clone();
            let poll_id = identity.clone();
            let poll_cache = last_tailscale.clone();
            let poll_srv = agent_server.clone();
            let poll_agent_state = agent_state.clone();
            let poll_easytier = managed_easytier.clone();
            tauri::async_runtime::spawn(async move {
                let mut tick_count: u64 = 0;
                let mut cached_agents: HashMap<String, crate::tailscale::AgentHelloInfo> =
                    HashMap::new();
                loop {
                    let cfg_snap = poll_cfg.read().unwrap_or_else(|e| e.into_inner()).clone();
                    let agent_port = cfg_snap.host.agent_port;
                    let host_enabled = cfg_snap.host.enabled;
                    let et_running = poll_easytier.is_running();

                    if let Ok(mut snap) =
                        crate::commands::fetch_network_snapshot(&cfg_snap, et_running).await
                    {
                        // 若 Host 模式已开启但 Agent 当前仅绑定在 127.0.0.1，且虚拟组网 IP 已就绪，自动重绑到对应虚拟 IP
                        if host_enabled && snap.logged_in {
                            if let Some(self_ip) = snap
                                .self_node
                                .as_ref()
                                .and_then(|n| n.ip4.parse::<IpAddr>().ok())
                                .filter(|ip| !ip.is_unspecified() && !ip.is_loopback())
                            {
                                let need_rebind = match poll_srv.lifecycle() {
                                    AgentLifecycle::Running(a) => a.ip() != self_ip,
                                    _ => false,
                                };
                                if need_rebind {
                                    let target_addr =
                                        std::net::SocketAddr::new(self_ip, agent_port);
                                    if let Err(e) = poll_srv
                                        .start_on_addr(target_addr, poll_agent_state.clone())
                                        .await
                                    {
                                        tracing::warn!("组网就绪后重绑 Agent 失败: {e}");
                                    }
                                }
                            }
                        }

                        // 同步手动刷新可能已经更新的最新互信状态，避免旧缓存覆盖刚生效的互信
                        if let Some(prev_snap) =
                            poll_cache.read().unwrap_or_else(|e| e.into_inner()).as_ref()
                        {
                            for p in &prev_snap.peers {
                                if let Some(info) = &p.rhinelink {
                                    if info.trusted {
                                        cached_agents
                                            .entry(p.ip4.clone())
                                            .and_modify(|e| {
                                                if !e.trusted {
                                                    *e = info.clone();
                                                }
                                            })
                                            .or_insert_with(|| info.clone());
                                    }
                                }
                            }
                        }

                        let online_ips: HashSet<&str> = snap
                            .peers
                            .iter()
                            .filter(|p| p.online)
                            .map(|p| p.ip4.as_str())
                            .collect();
                        cached_agents.retain(|ip, _| online_ips.contains(ip.as_str()));

                        let should_probe = tick_count % 6 == 0; // 每 30 秒并发探测一次 Agent
                        if should_probe {
                            let sem = Arc::new(tokio::sync::Semaphore::new(12));
                            let mut tasks = Vec::new();
                            for peer in &snap.peers {
                                if peer.online {
                                    let ip = peer.ip4.clone();
                                    let id = poll_id.clone();
                                    let sem_c = sem.clone();
                                    tasks.push(tokio::spawn(async move {
                                        let _permit = sem_c.acquire_owned().await.ok();
                                        (
                                            ip.clone(),
                                            probe_agent(&ip, agent_port, Some(&id)).await,
                                        )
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
                            if peer.online {
                                if let Some(info) = cached_agents.get(&peer.ip4) {
                                    peer.rhinelink = Some(info.clone());
                                }
                            }
                        }
                        *poll_cache.write().unwrap_or_else(|e| e.into_inner()) =
                            Some(snap.clone());
                        let _ = poll_handle.emit("devices://updated", &snap);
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
            commands::bind_sunshine_credentials_cmd,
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
            commands::check_moonlight_paired_cmd,
            commands::start_manual_pair_cmd,
            commands::cancel_manual_pair_cmd,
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
            commands::get_easytier_status,
            commands::generate_easytier_room_cmd,
            commands::export_easytier_invite_cmd,
            commands::import_easytier_invite_cmd,
            commands::save_easytier_config_cmd,
            commands::toggle_easytier_cmd,
            commands::add_manual_device_cmd,
            commands::remove_manual_device_cmd,
        ])
        .build(tauri::generate_context!())
        .expect("构建 RhineLink 应用失败");

    app.run(move |_app_handle, event| {
        if let RunEvent::Exit = event {
            exit_manual_pair.cancel();
            exit_clipboard.shutdown();
            exit_sunshine.stop();
            exit_easytier.stop();
            let _ = set_keep_awake(false);
            let sess = exit_session.clone();
            let srv = exit_agent.clone();
            let cb = exit_clipboard.clone();
            tauri::async_runtime::block_on(async move {
                let _ = sess.stop_session(None, false, Some(&cb), None).await;
                srv.stop().await;
            });
        }
    });
}
