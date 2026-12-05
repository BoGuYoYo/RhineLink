pub mod runner;
pub mod status;

use crate::config::{app_data_dir, EasyTierConfig};
use crate::error::{AppError, AppResult};
use crate::runtime::runtime_root_dir;
use crate::secrets::{dpapi_protect, dpapi_unprotect, write_restricted_secret_file};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;

/// 经实测可用的默认公共发现/中继节点池（仅用于 NAT 打洞与握手，端到端流量由房间密钥 AES-GCM 加密）
pub const DEFAULT_PUBLIC_NODES: &[&str] = &[
    "tcp://et1.fuis.top:11010",
    "tcp://et-cn-02.kivotos.online:11010",
    "tcp://easytier.weiai.org.cn:11010",
    "tcp://net.vpspersonxu.xyz:11010",
];
pub const DEFAULT_RPC_PORT: u16 = 15898;

pub fn default_public_nodes() -> Vec<String> {
    DEFAULT_PUBLIC_NODES
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

/// 判断节点地址是否属于已失效的早期默认官方公共节点（用于旧版 v1 配置自动迁移）
pub fn is_legacy_broken_public_node(uri: &str) -> bool {
    let lower = uri.trim().to_ascii_lowercase();
    lower.contains("public.easytier.top")
        || lower.contains("public.easytier.cn")
        || lower.contains("public2.easytier.cn")
        || lower.contains("public.easytier.net")
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EasyTierConnectorStatus {
    pub url: String,
    /// "connected" | "connecting" | "disconnected"
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EasyTierRuntimeStatus {
    pub running: bool,
    pub elevated_supervisor: bool,
    pub version: Option<String>,
    pub virtual_ipv4: Option<String>,
    pub hostname: Option<String>,
    pub network_name: String,
    pub has_secret: bool,
    pub nat_type: String,
    pub peer_count: usize,
    pub rpc_port: u16,
    #[serde(default)]
    pub connectors: Vec<EasyTierConnectorStatus>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EasyTierInvitePayload {
    pub network_name: String,
    pub network_secret: String,
    #[serde(default)]
    pub public_nodes: Vec<String>,
}

/// EasyTier 房间密钥（DPAPI 加密存储，绝不以明文存入 config.toml）
pub fn secret_file_path() -> PathBuf {
    app_data_dir().join("easytier_secret.dpapi")
}

/// EasyTier 固定设备 ID（确保同一台电脑重连后保持稳定身份）
pub fn machine_id_file_path() -> PathBuf {
    app_data_dir().join("easytier_machine_id")
}

/// 运行期临时生成的受限权限 EasyTier TOML 配置路径
pub fn runtime_config_path() -> PathBuf {
    runtime_root_dir()
        .parent()
        .map(|p| p.join("easytier").join("runtime.toml"))
        .unwrap_or_else(|| PathBuf::from(".rhinelink-easytier").join("runtime.toml"))
}

pub fn load_or_create_machine_id() -> AppResult<String> {
    let path = machine_id_file_path();
    if let Ok(existing) = fs::read_to_string(&path) {
        let trimmed = existing.trim();
        if uuid::Uuid::parse_str(trimmed).is_ok() {
            return Ok(trimmed.to_string());
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    write_restricted_secret_file(&path, id.as_bytes())?;
    Ok(id)
}

pub fn save_network_secret(secret: &str) -> AppResult<()> {
    let trimmed = secret.trim();
    validate_network_secret(trimmed)?;
    let encrypted = dpapi_protect(trimmed.as_bytes())?;
    write_restricted_secret_file(&secret_file_path(), &encrypted)
}

pub fn load_network_secret() -> AppResult<Option<String>> {
    let path = secret_file_path();
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = fs::read(&path)?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let plain = dpapi_unprotect(&bytes)?;
    let s = String::from_utf8(plain)
        .map_err(|_| AppError::Auth("EasyTier 密钥解密后不是有效 UTF-8".to_string()))?;
    let trimmed = s.trim().to_string();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed))
    }
}

pub fn has_network_secret() -> bool {
    load_network_secret().ok().flatten().is_some()
}

pub fn validate_network_name(name: &str) -> AppResult<()> {
    let trimmed = name.trim();
    if trimmed.len() < 3 || trimmed.len() > 64 {
        return Err(AppError::InvalidInput(
            "组网房间名长度需在 3 到 64 个字符之间".to_string(),
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(AppError::InvalidInput(
            "组网房间名仅允许字母、数字及 - _ . 字符".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_network_secret(secret: &str) -> AppResult<()> {
    let trimmed = secret.trim();
    if trimmed.len() < 6 || trimmed.len() > 128 {
        return Err(AppError::InvalidInput(
            "组网房间密钥长度需在 6 到 128 个字符之间".to_string(),
        ));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '\\')
    {
        return Err(AppError::InvalidInput(
            "组网房间密钥不得包含空白、引号、反斜杠或控制字符".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_peer_uri(uri: &str) -> AppResult<String> {
    let trimmed = uri.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return Err(AppError::InvalidInput("公共节点地址长度非法".to_string()));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '\'')
    {
        return Err(AppError::InvalidInput(format!(
            "公共节点地址包含非法字符: {trimmed}"
        )));
    }
    let port_required_schemes = ["tcp://", "udp://", "wg://", "quic://", "faketcp://"];
    let optional_port_schemes = ["ws://", "wss://", "https://", "txt://", "srv://"];

    if let Some(rest) = port_required_schemes
        .iter()
        .find_map(|s| trimmed.strip_prefix(s))
    {
        if !rest.contains(':') || rest.starts_with(':') || rest.ends_with(':') {
            return Err(AppError::InvalidInput(format!(
                "节点地址必须包含主机名与端口: {trimmed}"
            )));
        }
        return Ok(trimmed.to_string());
    }

    if let Some(rest) = optional_port_schemes
        .iter()
        .find_map(|s| trimmed.strip_prefix(s))
    {
        let host = rest.split('/').next().unwrap_or("");
        if host.is_empty() || host.starts_with(':') || host.ends_with(':') {
            return Err(AppError::InvalidInput(format!(
                "节点地址缺少有效主机名: {trimmed}"
            )));
        }
        return Ok(trimmed.to_string());
    }

    Err(AppError::InvalidInput(format!(
        "节点协议不支持（需以 tcp:// udp:// wss:// https:// 等开头）: {trimmed}"
    )))
}

/// 校验可选静态虚拟 IPv4（留空表示启用 DHCP 自动分配，非空必须为私网 IPv4 或 CIDR）
pub fn validate_virtual_ipv4_opt(raw: &str) -> AppResult<Option<String>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let (ip_str, prefix) = match trimmed.split_once('/') {
        Some((ip, pfx)) => {
            let bits: u8 = pfx.parse().map_err(|_| {
                AppError::InvalidInput(format!("非法 CIDR 掩码长度: {trimmed}"))
            })?;
            if !(8..=30).contains(&bits) {
                return Err(AppError::InvalidInput(format!(
                    "CIDR 掩码需在 /8 到 /30 之间: {trimmed}"
                )));
            }
            (ip, bits)
        }
        None => (trimmed, 24),
    };
    let ip: Ipv4Addr = ip_str
        .parse()
        .map_err(|_| AppError::InvalidInput(format!("非法虚拟 IPv4 地址: {trimmed}")))?;
    if !(ip.is_private() || crate::tailscale::is_tailscale_ipv4(ip)) {
        return Err(AppError::InvalidInput(format!(
            "虚拟 IPv4 必须属于私网段（如 10.126.126.x）: {ip}"
        )));
    }
    Ok(Some(format!("{ip}/{prefix}")))
}

/// 生成一组随机且易读的组网房间名与高熵密钥
pub fn generate_random_room() -> (String, String) {
    const ROOM_CHARS: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    const SECRET_CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghjkmnpqrstuvwxyz23456789-_";
    let mut rng = rand::thread_rng();
    let suffix: String = (0..6)
        .map(|_| ROOM_CHARS[rng.gen_range(0..ROOM_CHARS.len())] as char)
        .collect();
    let secret: String = (0..20)
        .map(|_| SECRET_CHARS[rng.gen_range(0..SECRET_CHARS.len())] as char)
        .collect();
    (format!("rhine-{suffix}"), secret)
}

/// 将房间名、密钥与公共节点打包为一键复制口令（rhinelink-et://...）
pub fn encode_invite_code(payload: &EasyTierInvitePayload) -> AppResult<String> {
    validate_network_name(&payload.network_name)?;
    validate_network_secret(&payload.network_secret)?;
    let mut clean_nodes = Vec::new();
    for n in &payload.public_nodes {
        if !n.trim().is_empty() {
            clean_nodes.push(validate_peer_uri(n)?);
        }
    }
    let normalized = EasyTierInvitePayload {
        network_name: payload.network_name.trim().to_string(),
        network_secret: payload.network_secret.trim().to_string(),
        public_nodes: if clean_nodes.is_empty() {
            default_public_nodes()
        } else {
            clean_nodes
        },
    };
    let json = serde_json::to_vec(&normalized)?;
    Ok(format!("rhinelink-et://{}", URL_SAFE_NO_PAD.encode(json)))
}

pub fn decode_invite_code(code: &str) -> AppResult<EasyTierInvitePayload> {
    let trimmed = code.trim();
    let b64 = trimmed.strip_prefix("rhinelink-et://").ok_or_else(|| {
        AppError::InvalidInput("无效的组网口令（需以 rhinelink-et:// 开头）".to_string())
    })?;
    if b64.len() > 2048 {
        return Err(AppError::InvalidInput("组网口令长度超出限制".to_string()));
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(b64)
        .map_err(|_| AppError::InvalidInput("组网口令 Base64 解码失败".to_string()))?;
    let payload: EasyTierInvitePayload = serde_json::from_slice(&bytes)
        .map_err(|_| AppError::InvalidInput("组网口令 JSON 格式损坏".to_string()))?;
    validate_network_name(&payload.network_name)?;
    validate_network_secret(&payload.network_secret)?;
    let mut nodes = Vec::new();
    for n in &payload.public_nodes {
        if !n.trim().is_empty() {
            nodes.push(validate_peer_uri(n)?);
        }
    }
    Ok(EasyTierInvitePayload {
        network_name: payload.network_name.trim().to_string(),
        network_secret: payload.network_secret.trim().to_string(),
        public_nodes: if nodes.is_empty() {
            default_public_nodes()
        } else {
            nodes
        },
    })
}

#[derive(Serialize)]
struct EtTomlIdentity<'a> {
    network_name: &'a str,
    network_secret: &'a str,
}

#[derive(Serialize)]
struct EtTomlPeer {
    uri: String,
}

#[derive(Serialize)]
struct EtTomlFlags {
    dev_name: String,
    latency_first: bool,
    multi_thread: bool,
    enable_kcp_proxy: bool,
    private_mode: bool,
    relay_network_whitelist: String,
}

#[derive(Serialize)]
struct EtTomlRoot<'a> {
    instance_name: &'a str,
    hostname: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    ipv4: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    dhcp: bool,
    listeners: Vec<String>,
    network_identity: EtTomlIdentity<'a>,
    #[serde(rename = "peer", skip_serializing_if = "Vec::is_empty")]
    peers: Vec<EtTomlPeer>,
    flags: EtTomlFlags,
}

/// 生成 EasyTier TOML 配置内容（通过 `toml` 序列化，完全杜绝键值注入）
pub fn render_easytier_toml(
    cfg: &EasyTierConfig,
    secret: &str,
    hostname: &str,
) -> AppResult<String> {
    let name = cfg.network_name.trim();
    validate_network_name(name)?;
    validate_network_secret(secret)?;
    let static_ip = validate_virtual_ipv4_opt(&cfg.virtual_ipv4)?;

    let mut peers = Vec::new();
    let raw_nodes = if cfg.public_nodes.is_empty() {
        default_public_nodes()
    } else {
        cfg.public_nodes.clone()
    };
    for node in raw_nodes {
        let trimmed = node.trim();
        if !trimmed.is_empty() {
            peers.push(EtTomlPeer {
                uri: validate_peer_uri(trimmed)?,
            });
        }
    }

    let safe_host: String = hostname
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(48)
        .collect();
    let host_ref = if safe_host.is_empty() {
        "RhineLink-PC"
    } else {
        safe_host.as_str()
    };

    let doc = EtTomlRoot {
        instance_name: "rhinelink",
        hostname: host_ref,
        dhcp: static_ip.is_none(),
        ipv4: static_ip,
        listeners: vec![
            "tcp://0.0.0.0:11010".to_string(),
            "udp://0.0.0.0:11010".to_string(),
        ],
        network_identity: EtTomlIdentity {
            network_name: name,
            network_secret: secret.trim(),
        },
        peers,
        flags: EtTomlFlags {
            dev_name: "RhineLinkET".to_string(),
            latency_first: cfg.latency_first,
            multi_thread: true,
            enable_kcp_proxy: cfg.enable_kcp_proxy,
            private_mode: cfg.private_mode,
            // 仅转发自身网络，拒绝为公共网络陌生节点消耗本机上传带宽
            relay_network_whitelist: name.to_string(),
        },
    };

    toml::to_string_pretty(&doc)
        .map_err(|e| AppError::Config(format!("序列化 EasyTier 运行配置失败: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_room_credentials_and_renders_safe_toml() {
        assert!(validate_network_name("ab").is_err());
        assert!(validate_network_name("bad name\ninject").is_err());
        assert!(validate_network_name("rhine-home01").is_ok());

        assert!(validate_network_secret("short").is_err());
        assert!(validate_network_secret("bad\"quote").is_err());
        assert!(validate_network_secret("StrongSecret-2026").is_ok());

        assert!(validate_peer_uri("http://evil.example:80").is_err());
        assert!(validate_peer_uri("tcp://et1.fuis.top:11010").is_ok());
        assert!(validate_peer_uri("wss://relay.example.com").is_ok());
        assert!(validate_peer_uri("https://discovery.example.com/nodes").is_ok());
        assert!(validate_peer_uri("txt://et.example.com").is_ok());

        assert!(validate_virtual_ipv4_opt("8.8.8.8/24").is_err());
        assert_eq!(
            validate_virtual_ipv4_opt("10.126.126.5").unwrap().as_deref(),
            Some("10.126.126.5/24")
        );
        assert_eq!(validate_virtual_ipv4_opt("").unwrap(), None);

        let mut cfg = EasyTierConfig::default();
        assert!(
            !cfg.private_mode,
            "默认必须关闭 private_mode，否则会拒绝所有公共发现/中继节点"
        );
        cfg.network_name = "rhine-demo".to_string();
        let toml_out = render_easytier_toml(&cfg, "SecretKey-9999", "DESKTOP-702").unwrap();
        assert!(toml_out.contains("network_name = \"rhine-demo\""));
        assert!(toml_out.contains("dhcp = true"));
        assert!(toml_out.contains("private_mode = false"));
        assert!(toml_out.contains("dev_name = \"RhineLinkET\""));
        assert!(toml_out.contains("tcp://et1.fuis.top:11010"));
    }

    #[test]
    fn invite_code_roundtrip_and_rejection() {
        let (room, secret) = generate_random_room();
        let code = encode_invite_code(&EasyTierInvitePayload {
            network_name: room.clone(),
            network_secret: secret.clone(),
            public_nodes: default_public_nodes(),
        })
        .unwrap();
        assert!(code.starts_with("rhinelink-et://"));
        let decoded = decode_invite_code(&code).unwrap();
        assert_eq!(decoded.network_name, room);
        assert_eq!(decoded.network_secret, secret);
        assert!(decode_invite_code("https://evil.example/join").is_err());
    }
}
