use crate::error::{AppError, AppResult};
use crate::tailscale::{LinkKind, TailscaleSnapshot, TsPeer};
use serde::Deserialize;
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::Path;
use tokio::process::Command;

#[derive(Debug, Deserialize)]
struct RawStatus {
    #[serde(rename = "Version", default)]
    version: String,
    #[serde(rename = "BackendState", default)]
    backend_state: String,
    #[serde(rename = "Self")]
    self_node: Option<RawNode>,
    #[serde(rename = "Peer", default)]
    peer: Option<HashMap<String, RawNode>>,
}

#[derive(Debug, Deserialize)]
struct RawNode {
    #[serde(rename = "ID", default)]
    id: String,
    #[serde(rename = "HostName", default)]
    host_name: String,
    #[serde(rename = "DNSName", default)]
    dns_name: String,
    #[serde(rename = "OS", default)]
    os: String,
    #[serde(rename = "TailscaleIPs", default)]
    tailscale_ips: Option<Vec<String>>,
    #[serde(rename = "Online", default)]
    online: bool,
    #[serde(rename = "LastSeen")]
    last_seen: Option<String>,
    #[serde(rename = "CurAddr", default)]
    cur_addr: String,
    #[serde(rename = "Relay", default)]
    relay: String,
}

fn first_ipv4(ips: &[String]) -> Option<String> {
    ips.iter()
        .find(|ip| ip.parse::<Ipv4Addr>().is_ok())
        .cloned()
}

fn convert_node(raw: RawNode, is_self: bool) -> Option<TsPeer> {
    let ip4 = first_ipv4(raw.tailscale_ips.as_deref().unwrap_or(&[]))?;
    let link = if is_self {
        LinkKind::Direct {
            endpoint: "local".to_string(),
        }
    } else if !raw.cur_addr.trim().is_empty() {
        LinkKind::Direct {
            endpoint: raw.cur_addr.clone(),
        }
    } else if !raw.relay.trim().is_empty() {
        LinkKind::Relay {
            region: raw.relay.clone(),
        }
    } else {
        LinkKind::Unknown
    };

    Some(TsPeer {
        id: raw.id,
        hostname: raw.host_name,
        dns_name: raw.dns_name.trim_end_matches('.').to_string(),
        ip4,
        os: raw.os,
        online: if is_self { true } else { raw.online },
        is_self,
        last_seen: raw.last_seen,
        link,
        latency_ms: None,
        rhinelink: None,
    })
}

pub fn parse_status_json(json_str: &str) -> AppResult<TailscaleSnapshot> {
    let raw: RawStatus = serde_json::from_str(json_str)
        .map_err(|e| AppError::Tailscale(format!("解析 tailscale status --json 失败: {e}")))?;

    let logged_in = raw.backend_state.eq_ignore_ascii_case("Running");
    let self_node = raw.self_node.and_then(|n| convert_node(n, true));
    let mut peers: Vec<TsPeer> = raw
        .peer
        .unwrap_or_default()
        .into_values()
        .filter_map(|n| convert_node(n, false))
        .collect();

    peers.sort_by(|a, b| {
        b.online
            .cmp(&a.online)
            .then_with(|| a.hostname.to_lowercase().cmp(&b.hostname.to_lowercase()))
    });

    Ok(TailscaleSnapshot {
        version: raw.version,
        backend_state: raw.backend_state,
        logged_in,
        self_node,
        peers,
    })
}

pub async fn fetch_status(tailscale_exe: &Path) -> AppResult<TailscaleSnapshot> {
    let mut cmd = Command::new(tailscale_exe);
    cmd.args(["status", "--json"]).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let output = tokio::time::timeout(std::time::Duration::from_secs(8), cmd.output())
        .await
        .map_err(|_| AppError::Tailscale("执行 tailscale status 超时（>8s）".to_string()))?
        .map_err(|e| AppError::Tailscale(format!("执行 tailscale status 失败: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::Tailscale(format!(
            "tailscale status 返回错误: {}",
            stderr.trim()
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_status_json(&stdout)
}

pub async fn get_self_ipv4(tailscale_exe: &Path) -> AppResult<Ipv4Addr> {
    let mut cmd = Command::new(tailscale_exe);
    cmd.args(["ip", "-4"]).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(std::time::Duration::from_secs(6), cmd.output())
        .await
        .map_err(|_| AppError::Tailscale("执行 tailscale ip -4 超时".to_string()))?
        .map_err(|e| AppError::Tailscale(format!("执行 tailscale ip -4 失败: {e}")))?;
    if !output.status.success() {
        return Err(AppError::Tailscale(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    let ip_str = String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    ip_str
        .parse::<Ipv4Addr>()
        .map_err(|e| AppError::Tailscale(format!("解析本机 Tailscale IPv4 失败 ({ip_str}): {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_JSON: &str = r#"{
      "Version": "1.106.4-demo",
      "BackendState": "Running",
      "Self": {
        "ID": "self-node-1",
        "HostName": "Workstation",
        "DNSName": "workstation.tail000000.ts.net.",
        "OS": "windows",
        "TailscaleIPs": ["100.64.0.10", "fd7a:115c:a1e0::10"],
        "Online": true
      },
      "Peer": {
        "nodekey:1": {
          "ID": "peer1",
          "HostName": "Home-3070",
          "DNSName": "home-3070.tail000000.ts.net.",
          "OS": "windows",
          "TailscaleIPs": ["100.101.102.103"],
          "Online": true,
          "CurAddr": "192.168.1.50:41641",
          "Relay": "hkg"
        },
        "nodekey:2": {
          "ID": "peer2",
          "HostName": "Office-Mini",
          "DNSName": "office-mini.tail000000.ts.net.",
          "OS": "windows",
          "TailscaleIPs": ["100.101.102.104"],
          "Online": true,
          "CurAddr": "",
          "Relay": "hkg"
        }
      }
    }"#;

    #[test]
    fn parse_real_tailscale_status() {
        let snap = parse_status_json(SAMPLE_JSON).expect("parse ok");
        assert!(snap.logged_in);
        assert_eq!(snap.self_node.as_ref().unwrap().ip4, "100.64.0.10");
        assert_eq!(snap.peers.len(), 2);
        let home = snap.peers.iter().find(|p| p.hostname == "Home-3070").unwrap();
        assert!(home.link.is_direct());
        let office = snap
            .peers
            .iter()
            .find(|p| p.hostname == "Office-Mini")
            .unwrap();
        assert_eq!(
            office.link,
            LinkKind::Relay {
                region: "hkg".to_string()
            }
        );
    }

    #[test]
    fn parse_needs_login_with_null_tailscale_ips() {
        let needs_login_json = r#"{
          "Version": "1.106.4",
          "BackendState": "NeedsLogin",
          "Self": {
            "ID": "self-0",
            "HostName": "FreshPC",
            "TailscaleIPs": null,
            "Online": false
          },
          "Peer": null
        }"#;
        let snap = parse_status_json(needs_login_json).expect("null TailscaleIPs should parse");
        assert!(!snap.logged_in);
        assert!(snap.self_node.is_none());
        assert!(snap.peers.is_empty());
    }
}
