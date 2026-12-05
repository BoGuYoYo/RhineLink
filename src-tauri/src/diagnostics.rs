use crate::config::{app_data_dir, log_dir, AppConfig, NetworkMode};
use crate::display::{detect_gpus, detect_primary_gpu, is_virtual_adapter_name};
use crate::error::{AppError, AppResult};
use crate::paths::{detect_all_tools, easytier_cli_for_core, sunshine_config_dir};
use crate::secrets::system32_exe;
use crate::sunshine::conf::read_sunshine_conf;
use crate::sunshine::installer::{has_windows_sunshine_service, query_sunshine_service};
use crate::tailscale::ping::{ping_peer, run_netcheck};
use crate::tailscale::status::fetch_status;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use sysinfo::System;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 诊断包中单个日志文件的最大截取尾部大小（2 MiB），防 debug 巨型日志耗尽内存
const MAX_DIAG_LOG_TAIL_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DiagSeverity {
    Ok,
    Warn,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagItem {
    pub id: String,
    pub title: String,
    pub severity: DiagSeverity,
    pub summary: String,
    pub detail: String,
    /// 可触发的一键修复标识：install_sunshine | start_sunshine | fix_adapter | tighten_firewall | disable_office_yuv444
    pub fix_action: Option<String>,
    pub fix_label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticsReport {
    pub generated_at: String,
    pub items: Vec<DiagItem>,
}

pub async fn run_full_diagnostics(
    cfg: &AppConfig,
    target_ip: Option<&str>,
) -> DiagnosticsReport {
    let mut items = Vec::new();
    let cfg_paths = cfg.paths.clone();
    let tools = tokio::task::spawn_blocking(move || detect_all_tools(&cfg_paths))
        .await
        .unwrap_or_else(|_| detect_all_tools(&cfg.paths));

    // 1-3. 按当前组网模式诊断网络层（EasyTier 绿色内置 / Direct 局域网 / Tailscale）
    match cfg.network_mode {
        NetworkMode::Easytier => {
            if let Some(core_path) = &tools.easytier.path {
                let core_p = PathBuf::from(core_path);
                let cli_p = easytier_cli_for_core(&core_p);
                let wintun_ok = core_p
                    .parent()
                    .map(|d| d.join("wintun.dll").is_file() && d.join("Packet.dll").is_file())
                    .unwrap_or(false);
                if !wintun_ok {
                    items.push(DiagItem {
                        id: "easytier_runtime".to_string(),
                        title: "EasyTier 绿色运行环境".to_string(),
                        severity: DiagSeverity::Error,
                        summary: "缺少 wintun.dll 或 Packet.dll 依赖".to_string(),
                        detail: format!("核心路径: {core_path}"),
                        fix_action: None,
                        fix_label: None,
                    });
                } else if let Some(cli) = cli_p {
                    match crate::easytier::status::fetch_status(
                        &cli,
                        cfg.easytier.rpc_port,
                        &cfg.easytier.network_name,
                    )
                    .await
                    {
                        Ok((snap, nat)) if snap.logged_in => {
                            let self_ip = snap
                                .self_node
                                .as_ref()
                                .map(|n| n.ip4.as_str())
                                .unwrap_or("未知");
                            items.push(DiagItem {
                                id: "easytier_status".to_string(),
                                title: "EasyTier 免装组网状态".to_string(),
                                severity: DiagSeverity::Ok,
                                summary: format!(
                                    "已加入房间「{}」（虚拟 IP: {self_ip}，{}）",
                                    cfg.easytier.network_name, snap.version
                                ),
                                detail: format!(
                                    "在线对端: {} 台 · 公共节点: {}",
                                    snap.peers.len(),
                                    cfg.easytier.public_nodes.join(", ")
                                ),
                                fix_action: None,
                                fix_label: None,
                            });

                            let nat_sev = if nat.eq_ignore_ascii_case("Symmetric")
                                || nat.eq_ignore_ascii_case("SymUdpFirewall")
                            {
                                DiagSeverity::Warn
                            } else {
                                DiagSeverity::Ok
                            };
                            items.push(DiagItem {
                                id: "udp_netcheck".to_string(),
                                title: "NAT 类型与 P2P 穿透质量".to_string(),
                                severity: nat_sev,
                                summary: format!("当前检测到 UDP NAT 类型: {nat}"),
                                detail: if nat.eq_ignore_ascii_case("Symmetric") {
                                    "对称型 NAT 跨公网可能回退公共中继，建议确认路由器开启 UPnP 或使用自建低延迟中继。".to_string()
                                } else {
                                    "支持直连打洞，双端连通后会自动优先切换 P2P 通道。".to_string()
                                },
                                fix_action: None,
                                fix_label: None,
                            });

                            if let Some(ip) = target_ip.filter(|s| !s.trim().is_empty()) {
                                match crate::easytier::status::ping_peer(
                                    &cli,
                                    cfg.easytier.rpc_port,
                                    ip,
                                    &cfg.easytier.network_name,
                                )
                                .await
                                {
                                    Ok(pr) => {
                                        let (sev, summary) = match (&pr.link, pr.latency_ms) {
                                            (crate::tailscale::LinkKind::Direct { endpoint }, Some(ms)) => {
                                                (DiagSeverity::Ok, format!("EasyTier P2P 直连 {ip} ({endpoint})，延迟 {ms}ms"))
                                            }
                                            (crate::tailscale::LinkKind::Relay { region }, Some(ms)) => {
                                                (DiagSeverity::Warn, format!("经中继 ({region}) 到达 {ip}，延迟 {ms}ms"))
                                            }
                                            _ => (DiagSeverity::Warn, format!("目标 {ip} 当前暂未测量到实时延迟")),
                                        };
                                        items.push(DiagItem {
                                            id: "target_link".to_string(),
                                            title: format!("目标链路 ({ip})"),
                                            severity: sev,
                                            summary,
                                            detail: pr.raw_output,
                                            fix_action: None,
                                            fix_label: None,
                                        });
                                    }
                                    Err(e) => {
                                        items.push(DiagItem {
                                            id: "target_link".to_string(),
                                            title: format!("目标链路 ({ip})"),
                                            severity: DiagSeverity::Warn,
                                            summary: "未在 EasyTier 组网中查到目标节点".to_string(),
                                            detail: e.to_string(),
                                            fix_action: None,
                                            fix_label: None,
                                        });
                                    }
                                }
                            }
                        }
                        Ok((_, _)) => {
                            let connectors =
                                crate::easytier::status::fetch_connectors(&cli, cfg.easytier.rpc_port)
                                    .await;
                            let connected_count = connectors
                                .iter()
                                .filter(|c| c.status == "connected")
                                .count();
                            let detail = if connected_count == 0 {
                                if cfg.easytier.private_mode {
                                    "当前开启了「自建同密钥私服模式 (private_mode)」，会拒绝连接一切公共发现/中继节点。请前往「虚拟组网」取消勾选该项或改填可用节点。".to_string()
                                } else {
                                    format!(
                                        "当前 0/{} 个公共节点已连通，DHCP 需至少连通一个节点后才能分配虚拟 IP。请在「虚拟组网」点击「恢复推荐节点」重试。",
                                        connectors.len().max(cfg.easytier.public_nodes.len())
                                    )
                                }
                            } else {
                                format!(
                                    "已有 {connected_count} 个公共节点连通，正在等待 DHCP 分配虚拟 IP（通常 3-5 秒内完成）。"
                                )
                            };
                            items.push(DiagItem {
                                id: "easytier_status".to_string(),
                                title: "EasyTier 免装组网状态".to_string(),
                                severity: if connected_count == 0 {
                                    DiagSeverity::Error
                                } else {
                                    DiagSeverity::Warn
                                },
                                summary: if connected_count == 0 {
                                    "EasyTier 已启动但尚未连通任何公共/中继节点（DHCP 无法分配 IP）"
                                        .to_string()
                                } else {
                                    "公共节点已连通，正在分配虚拟 IP".to_string()
                                },
                                detail,
                                fix_action: None,
                                fix_label: None,
                            });
                        }
                        Err(_) => {
                            items.push(DiagItem {
                                id: "easytier_status".to_string(),
                                title: "EasyTier 免装组网状态".to_string(),
                                severity: DiagSeverity::Warn,
                                summary: "内置 EasyTier 尚未启动或尚未连接房间".to_string(),
                                detail: "请在「虚拟组网」填写/粘贴组网房间口令并点击「启动组网」（单次 UAC 授权即可建立虚拟网卡，退出软件自动销毁）。".to_string(),
                                fix_action: None,
                                fix_label: None,
                            });
                        }
                    }
                }
            } else {
                items.push(DiagItem {
                    id: "easytier_status".to_string(),
                    title: "EasyTier 绿色运行环境".to_string(),
                    severity: DiagSeverity::Error,
                    summary: "未找到内置 EasyTier 运行时".to_string(),
                    detail: "请前往「设置 -> 内置运行环境」一键下载并校验 EasyTier 绿色组件。".to_string(),
                    fix_action: None,
                    fix_label: None,
                });
            }
        }
        NetworkMode::Direct => {
            items.push(DiagItem {
                id: "direct_network".to_string(),
                title: "局域网 / 直连模式".to_string(),
                severity: DiagSeverity::Ok,
                summary: "当前运行在零驱动局域网直连模式（无需 Tailscale 或 EasyTier）".to_string(),
                detail: "可在「全部设备」中手动添加同局域网或已有私网的被控端 IP。".to_string(),
                fix_action: None,
                fix_label: None,
            });
        }
        NetworkMode::Tailscale => {
            // 1. Tailscale 登录与版本
            if let Some(ts_path) = &tools.tailscale.path {
                let ts_p = PathBuf::from(ts_path);
                match fetch_status(&ts_p).await {
                    Ok(snap) if snap.logged_in => {
                        let self_ip = snap
                            .self_node
                            .as_ref()
                            .map(|n| n.ip4.as_str())
                            .unwrap_or("未知");
                        items.push(DiagItem {
                            id: "tailscale_status".to_string(),
                            title: "Tailscale 组网状态".to_string(),
                            severity: DiagSeverity::Ok,
                            summary: format!("已登录并运行（IP: {self_ip}，版本 {}）", snap.version),
                            detail: format!(
                                "在线节点数: {}（不含本机）",
                                snap.peers.iter().filter(|p| p.online).count()
                            ),
                            fix_action: None,
                            fix_label: None,
                        });
                    }
                    Ok(snap) => {
                        items.push(DiagItem {
                            id: "tailscale_status".to_string(),
                            title: "Tailscale 组网状态".to_string(),
                            severity: DiagSeverity::Error,
                            summary: format!("Tailscale 未登录（状态: {}）", snap.backend_state),
                            detail: "请打开 Tailscale 客户端完成登录后再使用 RhineLink。".to_string(),
                            fix_action: None,
                            fix_label: None,
                        });
                    }
                    Err(e) => {
                        items.push(DiagItem {
                            id: "tailscale_status".to_string(),
                            title: "Tailscale 组网状态".to_string(),
                            severity: DiagSeverity::Error,
                            summary: "无法查询 Tailscale 状态".to_string(),
                            detail: e.to_string(),
                            fix_action: None,
                            fix_label: None,
                        });
                    }
                }

                // 2. UDP 可达性与 NAT 类型 (netcheck)
                match run_netcheck(&ts_p).await {
                    Ok(nc) => {
                        let (sev, summary) = if nc.udp && nc.mapping_varies_by_dest_ip != Some(true) {
                            (
                                DiagSeverity::Ok,
                                format!(
                                    "UDP 可达（容易直连），最近 DERP: {}",
                                    nc.nearest_derp.as_deref().unwrap_or("未知")
                                ),
                            )
                        } else if nc.udp {
                            (
                                DiagSeverity::Warn,
                                format!(
                                    "UDP 可达但存在对称 NAT（部分环境可能回退 DERP），最近 DERP: {}",
                                    nc.nearest_derp.as_deref().unwrap_or("未知")
                                ),
                            )
                        } else {
                            (
                                DiagSeverity::Error,
                                "UDP 被阻断，流量将强制走 DERP 中继（游戏延迟高）".to_string(),
                            )
                        };
                        items.push(DiagItem {
                            id: "udp_netcheck".to_string(),
                            title: "UDP 穿透与 NAT 质量".to_string(),
                            severity: sev,
                            summary,
                            detail: format!(
                                "UDP={}, IPv4={}, IPv6={}, MappingVaries={:?}",
                                nc.udp, nc.ipv4, nc.ipv6, nc.mapping_varies_by_dest_ip
                            ),
                            fix_action: None,
                            fix_label: None,
                        });
                    }
                    Err(e) => {
                        items.push(DiagItem {
                            id: "udp_netcheck".to_string(),
                            title: "UDP 穿透与 NAT 质量".to_string(),
                            severity: DiagSeverity::Warn,
                            summary: "netcheck 执行失败".to_string(),
                            detail: e.to_string(),
                            fix_action: None,
                            fix_label: None,
                        });
                    }
                }

                // 3. 到目标设备的实时链路
                if let Some(ip) = target_ip {
                    if !ip.trim().is_empty() {
                        match ping_peer(&ts_p, ip, 3).await {
                            Ok(pr) => {
                                let (sev, summary) = match (&pr.link, pr.latency_ms) {
                                    (crate::tailscale::LinkKind::Direct { endpoint }, Some(ms)) => (
                                        DiagSeverity::Ok,
                                        format!("直连 {ip} ({endpoint})，延迟 {ms}ms"),
                                    ),
                                    (crate::tailscale::LinkKind::Relay { region }, Some(ms)) => (
                                        DiagSeverity::Warn,
                                        format!(
                                            "经 DERP({region}) 中继连接 {ip}，延迟 {ms}ms（游戏体验受限）"
                                        ),
                                    ),
                                    _ => (DiagSeverity::Error, format!("无法 ping 通目标 {ip}")),
                                };
                                items.push(DiagItem {
                                    id: "target_link".to_string(),
                                    title: format!("目标链路 ({ip})"),
                                    severity: sev,
                                    summary,
                                    detail: pr.raw_output,
                                    fix_action: None,
                                    fix_label: None,
                                });
                            }
                            Err(e) => {
                                items.push(DiagItem {
                                    id: "target_link".to_string(),
                                    title: format!("目标链路 ({ip})"),
                                    severity: DiagSeverity::Error,
                                    summary: "目标测速失败".to_string(),
                                    detail: e.to_string(),
                                    fix_action: None,
                                    fix_label: None,
                                });
                            }
                        }
                    }
                }
            } else {
                items.push(DiagItem {
                    id: "tailscale_status".to_string(),
                    title: "Tailscale 安装检测".to_string(),
                    severity: DiagSeverity::Error,
                    summary: "未检测到 Tailscale".to_string(),
                    detail: "请安装 Tailscale 或在设置中切换为「EasyTier 内置绿色版」。".to_string(),
                    fix_action: Some("install_tailscale".to_string()),
                    fix_label: Some("通过 winget 安装 Tailscale".to_string()),
                });
            }
        }
    }

    // 4-9. 将同步硬件/服务/端口/进程扫描整体移入 spawn_blocking，不阻塞 Tokio 异步线程
    let tools_for_blocking = tools.clone();
    let agent_port = cfg.host.agent_port;
    let local_items = tokio::task::spawn_blocking(move || {
        let mut local = Vec::new();

        // 4. Sunshine 安装与运行状态
        let svc = query_sunshine_service();
        let has_service = has_windows_sunshine_service();
        if !tools_for_blocking.sunshine.found {
            local.push(DiagItem {
                id: "sunshine_service".to_string(),
                title: "Sunshine 被控端服务".to_string(),
                severity: DiagSeverity::Warn,
                summary: "本机未安装 Sunshine（如仅作控制端可忽略）".to_string(),
                detail: "需要把本机作为被控端时，可使用内置离线/托管便携版或安装系统服务版。"
                    .to_string(),
                fix_action: Some("install_sunshine".to_string()),
                fix_label: Some("通过 winget 安装 Sunshine".to_string()),
            });
        } else if !svc.running {
            local.push(DiagItem {
                id: "sunshine_service".to_string(),
                title: "Sunshine 被控端服务".to_string(),
                severity: DiagSeverity::Error,
                summary: format!("Sunshine 已就绪但未运行（{}）", svc.state_text),
                detail: if has_service {
                    "启动 SunshineService 后方可接受 Moonlight 串流连接。".to_string()
                } else {
                    "当前使用便携版 Sunshine，点击一键启动即可以用户态运行。".to_string()
                },
                fix_action: Some("start_sunshine".to_string()),
                fix_label: Some(if has_service {
                    "一键启动 Sunshine 服务".to_string()
                } else {
                    "一键启动便携版 Sunshine".to_string()
                }),
            });
        } else {
            local.push(DiagItem {
                id: "sunshine_service".to_string(),
                title: "Sunshine 被控端服务".to_string(),
                severity: DiagSeverity::Ok,
                summary: format!("Sunshine 正在运行（{}）", svc.state_text),
                detail: tools_for_blocking.sunshine.path.clone().unwrap_or_default(),
                fix_action: None,
                fix_label: None,
            });
        }

        // 5. GPU 与编码适配器检查（防范 Parsec/MuMu/GameViewer 虚拟显卡抢占）
        let gpus = detect_gpus();
        let virtual_gpus: Vec<String> = gpus
            .iter()
            .filter(|g| g.is_virtual)
            .map(|g| g.name.clone())
            .collect();
        let best_gpu_opt = detect_primary_gpu();
        let best_gpu_display = best_gpu_opt
            .clone()
            .unwrap_or_else(|| "未检测到独立显卡".to_string());

        let current_conf_adapter = tools_for_blocking.sunshine.path.as_ref().and_then(|p| {
            let conf_path = sunshine_config_dir(PathBuf::from(p).as_path()).join("sunshine.conf");
            read_sunshine_conf(&conf_path)
                .ok()
                .and_then(|m| m.get("adapter_name").cloned())
        });

        let (adapter_sev, adapter_summary, adapter_fix) = match &current_conf_adapter {
            Some(a) if is_virtual_adapter_name(a) => (
                DiagSeverity::Error,
                format!("Sunshine 选中了虚拟显卡「{a}」，会导致黑屏或编码失败"),
                best_gpu_opt
                    .as_ref()
                    .map(|g| ("fix_adapter".to_string(), format!("修正为 {g}"))),
            ),
            Some(a) if !a.is_empty() => (
                DiagSeverity::Ok,
                format!("编码适配器已锁定为 {a}"),
                None,
            ),
            _ if !virtual_gpus.is_empty() && tools_for_blocking.sunshine.found => (
                DiagSeverity::Warn,
                format!(
                    "检测到 {} 块虚拟显卡，但 sunshine.conf 未锁定 adapter_name，建议显式指定 {best_gpu_display}",
                    virtual_gpus.len()
                ),
                best_gpu_opt
                    .as_ref()
                    .map(|g| ("fix_adapter".to_string(), format!("锁定为 {g}"))),
            ),
            _ => (
                DiagSeverity::Ok,
                format!(
                    "主显卡: {best_gpu_display}（虚拟显卡数: {}）",
                    virtual_gpus.len()
                ),
                None,
            ),
        };

        local.push(DiagItem {
            id: "gpu_adapter".to_string(),
            title: "GPU 编码适配器与虚拟显卡".to_string(),
            severity: adapter_sev,
            summary: adapter_summary,
            detail: format!(
                "物理/虚拟显卡列表: {}",
                gpus.iter()
                    .map(|g| format!("{}{}", g.name, if g.is_virtual { " [虚拟]" } else { "" }))
                    .collect::<Vec<_>>()
                    .join("、")
            ),
            fix_action: adapter_fix.as_ref().map(|x| x.0.clone()),
            fix_label: adapter_fix.map(|x| x.1),
        });

        // 6. 客户端 HEVC 4:4:4 硬件解码评估
        let lower_gpu = best_gpu_display.to_lowercase();
        let likely_yuv444_hw = lower_gpu.contains("rtx 20")
            || lower_gpu.contains("rtx 30")
            || lower_gpu.contains("rtx 40")
            || lower_gpu.contains("rtx 50")
            || lower_gpu.contains("gtx 16")
            || lower_gpu.contains("arc ")
            || lower_gpu.contains("iris xe");
        local.push(DiagItem {
            id: "hevc_yuv444".to_string(),
            title: "办公 4:4:4 硬解支持评估".to_string(),
            severity: if likely_yuv444_hw {
                DiagSeverity::Ok
            } else {
                DiagSeverity::Warn
            },
            summary: if likely_yuv444_hw {
                format!("{best_gpu_display} 支持 HEVC 4:4:4 硬件解码，办公文字模式可全速开启")
            } else {
                format!("{best_gpu_display} 可能不支持 HEVC 4:4:4 硬解，若办公卡顿建议关闭 yuv444")
            },
            detail: "HEVC 4:4:4 可消除小字彩边；若解码端 CPU 占用过高可一键在办公预设关闭。"
                .to_string(),
            fix_action: if !likely_yuv444_hw {
                Some("disable_office_yuv444".to_string())
            } else {
                None
            },
            fix_label: if !likely_yuv444_hw {
                Some("办公预设关闭 YUV 4:4:4".to_string())
            } else {
                None
            },
        });

        // 7. 端口占用检查
        local.push(inspect_key_ports(agent_port));

        // 8. 冲突软件与多虚拟网卡提示
        let mut sys = System::new();
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        let watched = [
            "parsecd",
            "gameviewer",
            "rvpn",
            "radmin",
            "teamviewer",
            "todesk",
            "sunlogin",
        ];
        let mut running_conflicts: Vec<String> = Vec::new();
        for proc in sys.processes().values() {
            let name = proc.name().to_string_lossy().to_lowercase();
            for w in watched {
                if name.contains(w) && !running_conflicts.iter().any(|x| x == &name) {
                    running_conflicts.push(name.clone());
                }
            }
        }
        local.push(DiagItem {
            id: "conflict_software".to_string(),
            title: "远程软件冲突与虚拟网卡".to_string(),
            severity: if running_conflicts.is_empty() {
                DiagSeverity::Ok
            } else {
                DiagSeverity::Warn
            },
            summary: if running_conflicts.is_empty() {
                "未发现冲突的远程控制后台进程".to_string()
            } else {
                format!(
                    "检测到其他远程/VPN 进程运行: {}",
                    running_conflicts.join(", ")
                )
            },
            detail: "RhineLink 一律使用 Tailscale 100.x IP 显式连接，可绕开多虚拟网卡 mDNS 干扰；若串流时画面异常可暂时退出同类虚拟屏远程软件。".to_string(),
            fix_action: None,
            fix_label: None,
        });

        // 9. Moonlight 客户端检查
        local.push(DiagItem {
            id: "moonlight_client".to_string(),
            title: "Moonlight 客户端检测".to_string(),
            severity: if tools_for_blocking.moonlight.found {
                DiagSeverity::Ok
            } else {
                DiagSeverity::Error
            },
            summary: if tools_for_blocking.moonlight.found {
                "已检测到 Moonlight.exe".to_string()
            } else {
                "未检测到 Moonlight".to_string()
            },
            detail: tools_for_blocking
                .moonlight
                .path
                .unwrap_or_else(|| "请安装 Moonlight Qt 6.x 或使用内置离线版".to_string()),
            fix_action: if !tools_for_blocking.moonlight.found {
                Some("install_moonlight".to_string())
            } else {
                None
            },
            fix_label: if !tools_for_blocking.moonlight.found {
                Some("通过 winget 安装 Moonlight".to_string())
            } else {
                None
            },
        });

        local
    })
    .await
    .unwrap_or_default();

    items.extend(local_items);

    DiagnosticsReport {
        generated_at: Local::now().to_rfc3339(),
        items,
    }
}

fn inspect_key_ports(agent_port: u16) -> DiagItem {
    let mut cmd = Command::new(system32_exe("netstat.exe"));
    cmd.args(["-ano", "-p", "TCP"]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let Ok(out) = cmd.output() else {
        return DiagItem {
            id: "port_check".to_string(),
            title: "关键端口检查".to_string(),
            severity: DiagSeverity::Warn,
            summary: "无法执行 netstat 检查端口".to_string(),
            detail: String::new(),
            fix_action: None,
            fix_label: None,
        };
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let check_ports = [agent_port, 47984, 47989, 47990];
    let mut listening = Vec::new();
    for p in check_ports {
        let needle = format!(":{p} ");
        if text
            .lines()
            .any(|l| l.contains(&needle) && l.contains("LISTENING"))
        {
            listening.push(p.to_string());
        }
    }
    DiagItem {
        id: "port_check".to_string(),
        title: "关键端口监听状态".to_string(),
        severity: DiagSeverity::Ok,
        summary: if listening.is_empty() {
            format!("{agent_port} / 47984 / 47989 / 47990 当前均未监听（无冲突占用）")
        } else {
            format!("当前活跃监听端口: {}", listening.join(", "))
        },
        detail: format!(
            "RhineLink Agent 使用 {agent_port}；Sunshine 使用 47984/47989/47990(仅本机)/48010 与 UDP 47998-48000。"
        ),
        fix_action: Some("tighten_firewall".to_string()),
        fix_label: Some("收紧防火墙仅允许 Tailscale 网段".to_string()),
    }
}

fn read_tail_capped(path: &Path, max_bytes: u64) -> std::io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    let len = f.metadata()?.len();
    if len > max_bytes {
        f.seek(SeekFrom::End(-(max_bytes as i64)))?;
    }
    let mut buf = Vec::new();
    f.take(max_bytes).read_to_end(&mut buf)?;
    Ok(buf)
}

/// 导出脱敏后的诊断压缩包 `rhinelink-diag-YYYYMMDD-HHMMSS.zip`（全部 I/O 与压缩运行在阻塞线程池，严格脱敏）
pub async fn export_diagnostics_zip(
    cfg: &AppConfig,
    report: &DiagnosticsReport,
) -> AppResult<String> {
    let cfg_owned = cfg.clone();
    let report_owned = report.clone();

    tokio::task::spawn_blocking(move || -> AppResult<String> {
        let downloads = std::env::var("USERPROFILE")
            .map(|u| PathBuf::from(u).join("Downloads"))
            .unwrap_or_else(|_| app_data_dir());
        fs::create_dir_all(&downloads)?;

        let filename = format!(
            "rhinelink-diag-{}.zip",
            Local::now().format("%Y%m%d-%H%M%S")
        );
        let zip_path = downloads.join(filename);
        let file = File::create(&zip_path)?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);

        // 1. 写入诊断报告 JSON
        zip.start_file("diagnostics.json", opts)
            .map_err(|e| AppError::Other(e.to_string()))?;
        zip.write_all(serde_json::to_string_pretty(&report_owned)?.as_bytes())?;

        // 2. 写入脱敏后的配置（隐藏公钥、设备 MAC/IP、用户目录、Sunshine 用户名及镜像凭据）
        let mut sanitized = cfg_owned;
        for tc in &mut sanitized.trusted_clients {
            tc.public_key_b64 = "<REDACTED>".to_string();
        }
        for dev in &mut sanitized.devices {
            if !dev.mac.is_empty() {
                dev.mac = "<REDACTED>".to_string();
            }
            dev.ts_ip = "<REDACTED_IP>".to_string();
            if !dev.wol_relay.is_empty() {
                dev.wol_relay = "<REDACTED>".to_string();
            }
        }
        sanitized.host.sunshine_user = "<REDACTED>".to_string();
        sanitized.host.download_dir = "<REDACTED_DIR>".to_string();
        sanitized.host.allowed_download_roots = vec!["<REDACTED_ROOTS>".to_string()];
        if !sanitized.github_mirror.is_empty() {
            sanitized.github_mirror = "<REDACTED_URL>".to_string();
        }
        if !sanitized.easytier.network_name.is_empty() {
            sanitized.easytier.network_name = "<REDACTED_ROOM>".to_string();
        }
        sanitized.easytier.public_nodes = vec!["<REDACTED_NODES>".to_string()];

        zip.start_file("config.sanitized.toml", opts)
            .map_err(|e| AppError::Other(e.to_string()))?;
        let toml_str = toml::to_string_pretty(&sanitized).unwrap_or_default();
        zip.write_all(toml_str.as_bytes())?;

        // 3. 打包最近 3 个日志文件（单文件上限 2 MiB 尾部截取，检查 start_file 返回值防损坏归档）
        let logs = log_dir();
        if let Ok(entries) = fs::read_dir(&logs) {
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .collect();
            files.sort();
            for p in files.into_iter().rev().take(3) {
                if let (Some(name), Ok(bytes)) = (
                    p.file_name().and_then(|n| n.to_str()),
                    read_tail_capped(&p, MAX_DIAG_LOG_TAIL_BYTES),
                ) {
                    if zip.start_file(format!("logs/{name}"), opts).is_ok() {
                        let _ = zip.write_all(&bytes);
                    }
                }
            }
        }

        zip.finish()
            .map_err(|e| AppError::Other(e.to_string()))?;
        Ok(zip_path.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| AppError::Other(format!("导出诊断包线程异常: {e}")))?
}
