pub mod ping;
pub mod status;
pub mod taildrop;

use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LinkKind {
    Direct { endpoint: String },
    Relay { region: String },
    Unknown,
}

impl LinkKind {
    pub fn is_direct(&self) -> bool {
        matches!(self, LinkKind::Direct { .. })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentHelloInfo {
    pub hostname: String,
    pub version: String,
    pub sunshine_ready: bool,
    pub paired_with_client: bool,
    pub trusted: bool,
    pub capabilities: Vec<String>,
    pub mac_address: Option<String>,
    pub gpu_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TsPeer {
    pub id: String,
    pub hostname: String,
    pub dns_name: String,
    pub ip4: String,
    pub os: String,
    pub online: bool,
    pub is_self: bool,
    pub last_seen: Option<String>,
    pub link: LinkKind,
    pub latency_ms: Option<u32>,
    pub rhinelink: Option<AgentHelloInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TailscaleSnapshot {
    pub version: String,
    pub backend_state: String,
    pub logged_in: bool,
    pub self_node: Option<TsPeer>,
    pub peers: Vec<TsPeer>,
}

/// 校验 IP 是否属于 Tailscale CGNAT 网段 100.64.0.0/10
pub fn is_tailscale_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    octets[0] == 100 && (octets[1] & 0b1100_0000) == 64
}

pub fn is_tailscale_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_tailscale_ipv4(v4),
        IpAddr::V6(v6) => {
            // Tailscale IPv6 ULA fd7a:115c:a1e0::/48
            let segs = v6.segments();
            segs[0] == 0xfd7a && segs[1] == 0x115c && segs[2] == 0xa1e0
        }
    }
}

/// 校验 IP 是否属于允许的私网/虚拟组网网段：
/// - EasyTier / 局域网 RFC1918 私网（10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16）
/// - Tailscale CGNAT（100.64.0.0/10）与 Tailscale/ULA IPv6（fc00::/7）
/// - 本机回环（127.0.0.0/8, ::1）
/// 严格拒绝公网 IP、云元数据/链路本地地址（169.254.0.0/16, fe80::/10）、广播与组播地址。
pub fn is_private_or_mesh_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || is_tailscale_ipv4(v4) || v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback() || is_tailscale_ip(ip) || (v6.segments()[0] & 0xfe00) == 0xfc00
        }
    }
}

/// 并发探测对端是否运行了 RhineLink Host Agent：
/// 若提供本机 Ed25519 身份，优先调用签名 `/v1/hello-authed` 获取已验证主机状态；
/// 未互信（401）时回退至公开最小化的 `/v1/hello`。
pub async fn probe_agent(
    ip: &str,
    port: u16,
    identity: Option<&crate::agent::auth::DeviceIdentity>,
) -> Option<AgentHelloInfo> {
    let parsed_ip = crate::client::agent_client::validate_agent_host_ip(ip).ok()?;
    let addr = std::net::SocketAddr::new(parsed_ip, port);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(800))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .ok()?;

    if let Some(id) = identity {
        let path = "/v1/hello-authed";
        let empty = std::collections::BTreeMap::new();
        let h = id.sign_request("GET", path, &empty, &[]);
        if let Ok(resp) = client
            .get(format!("http://{addr}{path}"))
            .header("X-RL-Key", h.key_id)
            .header("X-RL-Ts", h.ts.to_string())
            .header("X-RL-Nonce", h.nonce)
            .header("X-RL-Sig", h.sig)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(info) = resp.json::<AgentHelloInfo>().await {
                    return Some(info);
                }
            }
        }
    }

    let url = format!("http://{addr}/v1/hello");
    let resp = client.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<AgentHelloInfo>().await.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailscale_cgnat_validation() {
        assert!(is_tailscale_ipv4(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(is_tailscale_ipv4(Ipv4Addr::new(100, 100, 15, 12)));
        assert!(is_tailscale_ipv4(Ipv4Addr::new(100, 127, 255, 254)));
        assert!(!is_tailscale_ipv4(Ipv4Addr::new(100, 63, 255, 255)));
        assert!(!is_tailscale_ipv4(Ipv4Addr::new(100, 128, 0, 1)));
        assert!(!is_tailscale_ipv4(Ipv4Addr::new(192, 168, 1, 10)));
        assert!(!is_tailscale_ipv4(Ipv4Addr::new(127, 0, 0, 1)));
    }
}
