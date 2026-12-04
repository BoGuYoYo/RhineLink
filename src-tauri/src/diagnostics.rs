use crate::config::{app_data_dir, log_dir, AppConfig};
use crate::display::{detect_gpus, detect_primary_gpu, is_virtual_adapter_name};
use crate::error::AppResult;
use crate::paths::{detect_all_tools, sunshine_config_dir};
use crate::sunshine::conf::read_sunshine_conf;
use crate::sunshine::installer::query_sunshine_service;
use crate::tailscale::ping::{ping_peer, run_netcheck};
use crate::tailscale::status::fetch_status;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use sysinfo::System;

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
    let tools = detect_all_tools(&cfg.paths);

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
                    detail: format!("在线节点数: {}（不含本机）", snap.peers.iter().filter(|p| p.online).count()),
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
                                format!("经 DERP({region}) 中继连接 {ip}，延迟 {ms}ms（游戏体验受限）"),
                            ),
                            _ => (
                                DiagSeverity::Error,
                                format!("无法 ping 通目标 {ip}"),
                            ),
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
            detail: "请先安装并登录 Tailscale。".to_string(),
            fix_action: Some("install_tailscale".to_string()),
            fix_label: Some("通过 winget 安装 Tailscale".to_string()),
        });
    }

    // 4. Sunshine 安装与运行状态
    let svc = query_sunshine_service();
    if !tools.sunshine.found {
        items.push(DiagItem {
            id: "sunshine_service".to_string(),
            title: "Sunshine 被控端服务".to_string(),
            severity: DiagSeverity::Warn,
            summary: "本机未安装 Sunshine（如仅作控制端可忽略）".to_string(),
            detail: "需要把本机作为被控端时，请安装 LizardByte.Sunshine（推荐勾选 ViGEmBus 手柄驱动）。".to_string(),
            fix_action: Some("install_sunshine".to_string()),
            fix_label: Some("通过 winget 安装 Sunshine".to_string()),
        });
    } else if !svc.running {
        items.push(DiagItem {
            id: "sunshine_service".to_string(),
            title: "Sunshine 被控端服务".to_string(),
            severity: DiagSeverity::Error,
            summary: format!("Sunshine 已安装但未运行（{}）", svc.state_text),
            detail: "启动 SunshineService 后方可接受 Moonlight 串流连接。".to_string(),
            fix_action: Some("start_sunshine".to_string()),
            fix_label: Some("一键启动 Sunshine 服务".to_string()),
        });
    } else {
        items.push(DiagItem {
            id: "sunshine_service".to_string(),
            title: "Sunshine 被控端服务".to_string(),
            severity: DiagSeverity::Ok,
            summary: "SunshineService 正在运行".to_string(),
            detail: tools.sunshine.path.clone().unwrap_or_default(),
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
    let best_gpu = detect_primary_gpu().unwrap_or_else(|| "未检测到独立显卡".to_string());

    let current_conf_adapter = tools.sunshine.path.as_ref().and_then(|p| {
        let conf_path = sunshine_config_dir(PathBuf::from(p).as_path()).join("sunshine.conf");
        read_sunshine_conf(&conf_path)
            .ok()
            .and_then(|m| m.get("adapter_name").cloned())
    });

    let (adapter_sev, adapter_summary, adapter_fix) = match &current_conf_adapter {
        Some(a) if is_virtual_adapter_name(a) => (
            DiagSeverity::Error,
            format!("Sunshine 选中了虚拟显卡「{a}」，会导致黑屏或编码失败"),
            Some(("fix_adapter".to_string(), format!("修正为 {best_gpu}"))),
        ),
        Some(a) if !a.is_empty() => (
            DiagSeverity::Ok,
            format!("编码适配器已锁定为 {a}"),
            None,
        ),
        _ if !virtual_gpus.is_empty() && tools.sunshine.found => (
            DiagSeverity::Warn,
            format!(
                "检测到 {} 块虚拟显卡，但 sunshine.conf 未锁定 adapter_name，建议显式指定 {best_gpu}",
                virtual_gpus.len()
            ),
            Some(("fix_adapter".to_string(), format!("锁定为 {best_gpu}"))),
        ),
        _ => (
            DiagSeverity::Ok,
            format!("主显卡: {best_gpu}（虚拟显卡数: {}）", virtual_gpus.len()),
            None,
        ),
    };

    items.push(DiagItem {
        id: "gpu_adapter".to_string(),
        title: "GPU 编码适配器与虚拟显卡".to_string(),
        severity: adapter_sev,
        summary: adapter_summary,
        detail: format!(
            "物理/虚拟显卡列表: {}",
            gpus.iter()
                .map(|g| format!(
                    "{}{}",
                    g.name,
                    if g.is_virtual { " [虚拟]" } else { "" }
                ))
                .collect::<Vec<_>>()
                .join("、")
        ),
        fix_action: adapter_fix.as_ref().map(|x| x.0.clone()),
        fix_label: adapter_fix.map(|x| x.1),
    });

    // 6. 客户端 HEVC 4:4:4 硬件解码评估
    let lower_gpu = best_gpu.to_lowercase();
    let likely_yuv444_hw = lower_gpu.contains("rtx 20")
        || lower_gpu.contains("rtx 30")
        || lower_gpu.contains("rtx 40")
        || lower_gpu.contains("rtx 50")
        || lower_gpu.contains("gtx 16")
        || lower_gpu.contains("arc ")
        || lower_gpu.contains("iris xe");
    items.push(DiagItem {
        id: "hevc_yuv444".to_string(),
        title: "办公 4:4:4 硬解支持评估".to_string(),
        severity: if likely_yuv444_hw {
            DiagSeverity::Ok
        } else {
            DiagSeverity::Warn
        },
        summary: if likely_yuv444_hw {
            format!("{best_gpu} 支持 HEVC 4:4:4 硬件解码，办公文字模式可全速开启")
        } else {
            format!("{best_gpu} 可能不支持 HEVC 4:4:4 硬解，若办公卡顿建议关闭 yuv444")
        },
        detail: if lower_gpu.contains("rtx 30") {
            "提示：RTX 30 系列支持 HEVC 4:4:4 编解码，但不支持 AV1 硬件编码，主机端已默认使用 HEVC。".to_string()
        } else {
            "HEVC 4:4:4 可消除小字彩边；若解码端 CPU 占用过高可一键关闭。".to_string()
        },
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
    let port_check = inspect_key_ports(cfg.host.agent_port);
    items.push(port_check);

    // 8. 冲突软件与多虚拟网卡提示
    let mut sys = System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let watched = ["parsecd", "gameviewer", "rvpn", "radmin", "teamviewer", "todesk", "sunlogin"];
    let mut running_conflicts: Vec<String> = Vec::new();
    for proc in sys.processes().values() {
        let name = proc.name().to_string_lossy().to_lowercase();
        for w in watched {
            if name.contains(w) && !running_conflicts.iter().any(|x| x == &name) {
                running_conflicts.push(name.clone());
            }
        }
    }
    items.push(DiagItem {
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
            format!("检测到其他远程/VPN 进程运行: {}", running_conflicts.join(", "))
        },
        detail: "RhineLink 一律使用 Tailscale 100.x IP 显式连接，已绕开 Radmin VPN / VirtualBox 网卡引起的 mDNS 干扰；若串流时画面异常请暂时关闭同类虚拟屏远程软件。".to_string(),
        fix_action: None,
        fix_label: None,
    });

    // 9. Moonlight 客户端检查
    items.push(DiagItem {
        id: "moonlight_client".to_string(),
        title: "Moonlight 客户端检测".to_string(),
        severity: if tools.moonlight.found {
            DiagSeverity::Ok
        } else {
            DiagSeverity::Error
        },
        summary: if tools.moonlight.found {
            "已检测到 Moonlight.exe".to_string()
        } else {
            "未检测到 Moonlight".to_string()
        },
        detail: tools
            .moonlight
            .path
            .unwrap_or_else(|| "请安装 Moonlight Qt 6.x".to_string()),
        fix_action: if !tools.moonlight.found {
            Some("install_moonlight".to_string())
        } else {
            None
        },
        fix_label: if !tools.moonlight.found {
            Some("通过 winget 安装 Moonlight".to_string())
        } else {
            None
        },
    });

    DiagnosticsReport {
        generated_at: Local::now().to_rfc3339(),
        items,
    }
}

fn inspect_key_ports(agent_port: u16) -> DiagItem {
    let out = Command::new("netstat").args(["-ano", "-p", "TCP"]).output();
    let Ok(out) = out else {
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
            "47100 / 47984 / 47989 / 47990 当前均未监听（无冲突占用）".to_string()
        } else {
            format!("当前活跃监听端口: {}", listening.join(", "))
        },
        detail: "RhineLink Agent 使用 47100；Sunshine 使用 47984/47989/47990(仅本机)/48010 与 UDP 47998-48000。".to_string(),
        fix_action: Some("tighten_firewall".to_string()),
        fix_label: Some("收紧防火墙仅允许 Tailscale 网段".to_string()),
    }
}

/// 导出脱敏后的诊断压缩包 `rhinelink-diag-YYYYMMDD-HHMMSS.zip`
pub async fn export_diagnostics_zip(
    cfg: &AppConfig,
    report: &DiagnosticsReport,
) -> AppResult<String> {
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
        .map_err(|e| crate::error::AppError::Other(e.to_string()))?;
    zip.write_all(serde_json::to_string_pretty(report)?.as_bytes())?;

    // 2. 写入脱敏后的配置（隐藏互信客户端公钥与本机敏感字段）
    let mut sanitized = cfg.clone();
    for tc in &mut sanitized.trusted_clients {
        tc.public_key_b64 = "<REDACTED>".to_string();
    }
    zip.start_file("config.sanitized.toml", opts)
        .map_err(|e| crate::error::AppError::Other(e.to_string()))?;
    let toml_str = toml::to_string_pretty(&sanitized).unwrap_or_default();
    zip.write_all(toml_str.as_bytes())?;

    // 3. 打包最近 3 个日志文件
    let logs = log_dir();
    if let Ok(entries) = fs::read_dir(&logs) {
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        for p in files.into_iter().rev().take(3) {
            if let (Some(name), Ok(bytes)) = (p.file_name().and_then(|n| n.to_str()), fs::read(&p)) {
                let _ = zip.start_file(format!("logs/{name}"), opts);
                let _ = zip.write_all(&bytes);
            }
        }
    }

    zip.finish()
        .map_err(|e| crate::error::AppError::Other(e.to_string()))?;
    Ok(zip_path.to_string_lossy().to_string())
}
