use crate::easytier::EasyTierConnectorStatus;
use crate::error::{AppError, AppResult};
use crate::tailscale::ping::PingResult;
use crate::tailscale::{LinkKind, TailscaleSnapshot, TsPeer};
use serde::Deserialize;
use serde_json::Value;
use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;
use tokio::process::Command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Deserialize)]
struct EtPeerRow {
    #[serde(default)]
    cidr: String,
    #[serde(default)]
    ipv4: String,
    #[serde(default)]
    hostname: String,
    #[serde(default)]
    cost: String,
    #[serde(default)]
    lat_ms: String,
    #[serde(default)]
    loss_rate: String,
    #[serde(default)]
    tunnel_proto: String,
    #[serde(default)]
    nat_type: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    version: String,
}

#[derive(Debug, Deserialize)]
struct EtNodeInfo {
    #[serde(default)]
    version: String,
    #[serde(default)]
    ipv4_addr: String,
    #[serde(default)]
    hostname: String,
    #[serde(default)]
    stun_info: Option<EtStunInfo>,
}

#[derive(Debug, Deserialize)]
struct EtStunInfo {
    #[serde(default)]
    udp_nat_type: i32,
}

fn nat_type_label(code: i32) -> &'static str {
    match code {
        1 => "NoPAT",
        2 => "FullCone",
        3 => "Restricted",
        4 => "PortRestricted",
        5 => "PortRestricted",
        6 => "Symmetric",
        7 => "SymUdpFirewall",
        8 => "OpenInternet",
        _ => "Unknown",
    }
}

fn parse_latency_ms(raw: &str) -> Option<u32> {
    let cleaned = raw
        .trim()
        .trim_end_matches("ms")
        .trim_end_matches("MS")
        .trim();
    if cleaned.is_empty() || cleaned == "-" {
        return None;
    }
    let val: f64 = cleaned.parse().ok()?;
    if !val.is_finite() || val < 0.0 {
        return None;
    }
    if val > 0.0 && val < 1.0 {
        Some(1)
    } else {
        Some(val.round().min(u32::MAX as f64) as u32)
    }
}

fn clean_ipv4(ipv4: &str, cidr: &str) -> Option<Ipv4Addr> {
    let raw = if !ipv4.trim().is_empty() {
        ipv4.trim()
    } else {
        cidr.trim().split('/').next().unwrap_or("")
    };
    raw.parse::<Ipv4Addr>().ok()
}

pub fn parse_easytier_status_json(
    peers_json: &str,
    node_json: Option<&str>,
    network_name: &str,
) -> AppResult<(TailscaleSnapshot, String)> {
    let rows: Vec<EtPeerRow> = serde_json::from_str(peers_json)
        .map_err(|e| AppError::Other(format!("解析 easytier-cli peer JSON 失败: {e}")))?;

    let node: Option<EtNodeInfo> = node_json.and_then(|s| serde_json::from_str(s).ok());
    let mut version = node
        .as_ref()
        .map(|n| n.version.clone())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "EasyTier".to_string());
    let mut nat_type = node
        .as_ref()
        .and_then(|n| n.stun_info.as_ref())
        .map(|s| nat_type_label(s.udp_nat_type).to_string())
        .unwrap_or_else(|| "Unknown".to_string());

    let mut self_node: Option<TsPeer> = None;
    let mut peers: Vec<TsPeer> = Vec::new();

    for row in rows {
        if version == "EasyTier" && !row.version.is_empty() {
            version = row.version.clone();
        }
        let is_local = row.cost.eq_ignore_ascii_case("local");
        let parsed_ip = clean_ipv4(&row.ipv4, &row.cidr);

        if is_local {
            if !row.nat_type.is_empty() && row.nat_type != "-" && row.nat_type != "Unknown" {
                nat_type = row.nat_type.clone();
            }
            let ip_str = parsed_ip.map(|i| i.to_string()).unwrap_or_default();
            let host = if !row.hostname.trim().is_empty() {
                row.hostname.trim().to_string()
            } else {
                node.as_ref()
                    .map(|n| n.hostname.clone())
                    .filter(|h| !h.is_empty())
                    .unwrap_or_else(|| "Local".to_string())
            };
            self_node = Some(TsPeer {
                id: if row.id.is_empty() {
                    "easytier-self".to_string()
                } else {
                    row.id
                },
                hostname: host,
                dns_name: format!("{network_name}.easytier"),
                ip4: ip_str,
                os: "easytier".to_string(),
                online: parsed_ip.is_some(),
                is_self: true,
                last_seen: None,
                link: LinkKind::Direct {
                    endpoint: "local".to_string(),
                },
                latency_ms: Some(0),
                rhinelink: None,
            });
            continue;
        }

        // 过滤无本虚拟网段 IP 的公共中继服务器（例如 PublicServer_*）
        let Some(ip) = parsed_ip else {
            continue;
        };

        let cost_lower = row.cost.trim().to_ascii_lowercase();
        let proto = row.tunnel_proto.trim();
        let link = if cost_lower == "p2p" || cost_lower == "direct" {
            LinkKind::Direct {
                endpoint: if proto.is_empty() || proto == "-" {
                    "easytier-p2p".to_string()
                } else {
                    format!("easytier/{proto}")
                },
            }
        } else if cost_lower.starts_with("relay") {
            let region = if row.loss_rate != "-" && !row.loss_rate.is_empty() {
                format!("ET·{} {}", row.cost.trim(), row.loss_rate.trim())
            } else {
                format!("ET·{}", row.cost.trim())
            };
            LinkKind::Relay { region }
        } else {
            LinkKind::Unknown
        };

        let host = if !row.hostname.trim().is_empty() {
            row.hostname.trim().to_string()
        } else {
            ip.to_string()
        };

        peers.push(TsPeer {
            id: if row.id.is_empty() {
                format!("et-{ip}")
            } else {
                row.id
            },
            hostname: host,
            dns_name: format!("{network_name}.easytier"),
            ip4: ip.to_string(),
            os: "windows".to_string(),
            online: true,
            is_self: false,
            last_seen: None,
            link,
            latency_ms: parse_latency_ms(&row.lat_ms),
            rhinelink: None,
        });
    }

    // 兜底：若 node JSON 里有 ipv4_addr 而 self_node 尚未拿到
    if self_node.as_ref().map(|s| s.ip4.is_empty()).unwrap_or(true) {
        if let Some(n) = node {
            if let Some(ip) = clean_ipv4("", &n.ipv4_addr) {
                self_node = Some(TsPeer {
                    id: "easytier-self".to_string(),
                    hostname: if n.hostname.is_empty() {
                        "Local".to_string()
                    } else {
                        n.hostname
                    },
                    dns_name: format!("{network_name}.easytier"),
                    ip4: ip.to_string(),
                    os: "easytier".to_string(),
                    online: true,
                    is_self: true,
                    last_seen: None,
                    link: LinkKind::Direct {
                        endpoint: "local".to_string(),
                    },
                    latency_ms: Some(0),
                    rhinelink: None,
                });
            }
        }
    }

    peers.sort_by(|a, b| a.hostname.cmp(&b.hostname));

    let has_ip = self_node
        .as_ref()
        .map(|s| !s.ip4.is_empty())
        .unwrap_or(false);

    let snap = TailscaleSnapshot {
        version: format!("EasyTier {version}"),
        backend_state: if has_ip {
            "Running".to_string()
        } else {
            "Starting".to_string()
        },
        logged_in: has_ip,
        self_node,
        peers,
    };

    Ok((snap, nat_type))
}

async fn run_easytier_cli(cli_exe: &Path, rpc_port: u16, subcmd: &str) -> AppResult<String> {
    let mut cmd = Command::new(cli_exe);
    cmd.args([
        "-p",
        &format!("127.0.0.1:{rpc_port}"),
        "-o",
        "json",
        subcmd,
    ])
    .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = tokio::time::timeout(Duration::from_secs(4), cmd.output())
        .await
        .map_err(|_| AppError::Other(format!("easytier-cli {subcmd} 超时")))?
        .map_err(|e| AppError::Other(format!("执行 easytier-cli 失败: {e}")))?;

    if !output.status.success() {
        return Err(AppError::Other(format!(
            "easytier-cli {subcmd} 失败: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

pub fn parse_easytier_connectors_json(raw_json: &str) -> Vec<EasyTierConnectorStatus> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw_json) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let url = item
            .get("url")
            .and_then(|u| match u {
                Value::String(s) => Some(s.as_str()),
                Value::Object(map) => map.get("url").and_then(|v| v.as_str()),
                _ => None,
            })
            .unwrap_or("")
            .trim()
            .to_string();
        if url.is_empty() {
            continue;
        }
        // EasyTier proto ConnectorStatus: 0 = CONNECTED, 1 = DISCONNECTED, 2 = CONNECTING
        let status = match item.get("status") {
            Some(Value::Number(n)) => match n.as_i64() {
                Some(0) => "connected",
                Some(2) => "connecting",
                _ => "disconnected",
            },
            Some(Value::String(s)) => {
                let lower = s.trim().to_ascii_lowercase();
                if lower == "connected" {
                    "connected"
                } else if lower == "connecting" {
                    "connecting"
                } else {
                    "disconnected"
                }
            }
            _ => "disconnected",
        };
        out.push(EasyTierConnectorStatus {
            url,
            status: status.to_string(),
        });
    }
    out
}

pub async fn fetch_connectors(cli_exe: &Path, rpc_port: u16) -> Vec<EasyTierConnectorStatus> {
    match run_easytier_cli(cli_exe, rpc_port, "connector").await {
        Ok(raw) => parse_easytier_connectors_json(&raw),
        Err(_) => Vec::new(),
    }
}

pub async fn fetch_status(
    cli_exe: &Path,
    rpc_port: u16,
    network_name: &str,
) -> AppResult<(TailscaleSnapshot, String)> {
    let peers_out = run_easytier_cli(cli_exe, rpc_port, "peer").await?;
    let node_out = run_easytier_cli(cli_exe, rpc_port, "node").await.ok();
    parse_easytier_status_json(&peers_out, node_out.as_deref(), network_name)
}

pub async fn get_self_ipv4(cli_exe: &Path, rpc_port: u16) -> AppResult<Ipv4Addr> {
    let (snap, _) = fetch_status(cli_exe, rpc_port, "easytier").await?;
    let ip_str = snap
        .self_node
        .map(|s| s.ip4)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::Other("EasyTier 尚未分配虚拟 IPv4 地址".to_string()))?;
    ip_str
        .parse::<Ipv4Addr>()
        .map_err(|e| AppError::Other(format!("解析 EasyTier 虚拟 IPv4 失败: {e}")))
}

pub async fn ping_peer(
    cli_exe: &Path,
    rpc_port: u16,
    target_ip: &str,
    network_name: &str,
) -> AppResult<PingResult> {
    let (snap, _) = fetch_status(cli_exe, rpc_port, network_name).await?;
    let peer = snap
        .peers
        .into_iter()
        .find(|p| p.ip4 == target_ip)
        .ok_or_else(|| AppError::NotFound(format!("EasyTier 网络中未找到节点 {target_ip}")))?;
    let raw = format!(
        "EasyTier {:?} latency={}ms",
        peer.link,
        peer.latency_ms
            .map(|v| v.to_string())
            .unwrap_or_else(|| "-".to_string())
    );
    Ok(PingResult {
        target_ip: target_ip.to_string(),
        link: peer.link,
        latency_ms: peer.latency_ms,
        raw_output: raw,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_easytier_v264_peer_and_filters_public_relays() {
        let sample_peers = r#"[
          {
            "cidr": "10.126.126.2/24",
            "ipv4": "10.126.126.2",
            "hostname": "CLIENT-B",
            "cost": "Local",
            "lat_ms": "-",
            "loss_rate": "-",
            "rx_bytes": "-",
            "tx_bytes": "-",
            "tunnel_proto": "-",
            "nat_type": "PortRestricted",
            "id": "1820880335",
            "version": "2.6.4-8428a89d"
          },
          {
            "cidr": "10.126.126.1/24",
            "ipv4": "10.126.126.1",
            "hostname": "HOST-A",
            "cost": "p2p",
            "lat_ms": "0.11",
            "loss_rate": "0.0%",
            "rx_bytes": "1.31 kB",
            "tx_bytes": "1.43 kB",
            "tunnel_proto": "udp",
            "nat_type": "PortRestricted",
            "id": "644672061",
            "version": "2.6.4-8428a89d"
          },
          {
            "cidr": "10.126.126.9/24",
            "ipv4": "10.126.126.9",
            "hostname": "OFFICE-PC",
            "cost": "relay(1)",
            "lat_ms": "48.6",
            "loss_rate": "0.2%",
            "rx_bytes": "12 kB",
            "tx_bytes": "8 kB",
            "tunnel_proto": "tcp",
            "nat_type": "Symmetric",
            "id": "999111222",
            "version": "2.6.4-8428a89d"
          },
          {
            "cidr": "",
            "ipv4": "",
            "hostname": "PublicServer_CN_Shanghai",
            "cost": "p2p",
            "lat_ms": "21.0",
            "loss_rate": "0.0%",
            "rx_bytes": "1 kB",
            "tx_bytes": "1 kB",
            "tunnel_proto": "tcp",
            "nat_type": "NoPAT",
            "id": "5555555",
            "version": "2.6.4"
          }
        ]"#;

        let (snap, nat) = parse_easytier_status_json(sample_peers, None, "rhine-home").unwrap();
        assert!(snap.logged_in);
        assert_eq!(nat, "PortRestricted");
        assert_eq!(snap.self_node.as_ref().unwrap().ip4, "10.126.126.2");
        assert_eq!(snap.peers.len(), 2);

        let host_a = snap.peers.iter().find(|p| p.hostname == "HOST-A").unwrap();
        assert_eq!(host_a.latency_ms, Some(1));
        assert!(host_a.link.is_direct());

        let office = snap.peers.iter().find(|p| p.hostname == "OFFICE-PC").unwrap();
        assert_eq!(office.latency_ms, Some(49));
        assert!(matches!(office.link, LinkKind::Relay { .. }));
    }

    #[test]
    fn parses_real_easytier_v264_connector_json() {
        let sample = r#"[
          { "url": { "url": "tcp://et1.fuis.top:11010" }, "status": 0 },
          { "url": { "url": "tcp://public.easytier.top:11010" }, "status": 1 },
          { "url": { "url": "tcp://easytier.weiai.org.cn:11010" }, "status": 2 }
        ]"#;
        let parsed = parse_easytier_connectors_json(sample);
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].url, "tcp://et1.fuis.top:11010");
        assert_eq!(parsed[0].status, "connected");
        assert_eq!(parsed[1].status, "disconnected");
        assert_eq!(parsed[2].status, "connecting");
    }
}
