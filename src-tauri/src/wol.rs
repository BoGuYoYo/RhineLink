use crate::error::{AppError, AppResult};
use crate::secrets::system32_exe;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::process::Command;
use std::sync::OnceLock;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 严格校验 MAC 地址格式（支持 AA:BB:CC:DD:EE:FF / AA-BB-CC-DD-EE-FF / AABB.CCDD.EEFF / 12位纯十六进制），
/// 拒绝杂乱字符混入、全零 MAC (`00:00:00:00:00:00`) 与广播 MAC (`FF:FF:FF:FF:FF:FF`)。
pub fn parse_mac(mac_str: &str) -> AppResult<[u8; 6]> {
    let trimmed = mac_str.trim();
    let hex_only = if trimmed.len() == 17 {
        let bytes = trimmed.as_bytes();
        let sep = bytes[2];
        if (sep != b':' && sep != b'-')
            || bytes[5] != sep
            || bytes[8] != sep
            || bytes[11] != sep
            || bytes[14] != sep
        {
            return Err(AppError::Power(format!("MAC 地址分隔符格式无效: {mac_str}")));
        }
        let mut s = String::with_capacity(12);
        for chunk in trimmed.split(sep as char) {
            if chunk.len() != 2 || !chunk.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(AppError::Power(format!("MAC 地址字节段无效: {mac_str}")));
            }
            s.push_str(chunk);
        }
        s
    } else if trimmed.len() == 14 && trimmed.as_bytes()[4] == b'.' && trimmed.as_bytes()[9] == b'.'
    {
        let mut s = String::with_capacity(12);
        for chunk in trimmed.split('.') {
            if chunk.len() != 4 || !chunk.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(AppError::Power(format!("Cisco 格式 MAC 无效: {mac_str}")));
            }
            s.push_str(chunk);
        }
        s
    } else if trimmed.len() == 12 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        trimmed.to_string()
    } else {
        return Err(AppError::Power(format!("MAC 地址格式无效: {mac_str}")));
    };

    let mut bytes = [0u8; 6];
    for i in 0..6 {
        bytes[i] = u8::from_str_radix(&hex_only[i * 2..i * 2 + 2], 16)
            .map_err(|_| AppError::Power(format!("MAC 地址字节解析失败: {mac_str}")))?;
    }
    if bytes == [0u8; 6] || bytes == [0xFF; 6] {
        return Err(AppError::Power(format!(
            "拒绝向全零或广播 MAC 发送唤醒包: {mac_str}"
        )));
    }
    Ok(bytes)
}

fn validate_wol_broadcast(raw: &str) -> AppResult<SocketAddrV4> {
    let addr: SocketAddrV4 = raw
        .trim()
        .parse()
        .map_err(|_| AppError::Power(format!("WOL 广播目标必须为 IPv4:Port 格式: {raw}")))?;
    if !matches!(addr.port(), 7 | 9) {
        return Err(AppError::Power(format!(
            "WOL 广播端口仅允许 7 或 9（收到 {}）",
            addr.port()
        )));
    }
    let ip = *addr.ip();
    if ip != Ipv4Addr::BROADCAST && !ip.is_private() {
        return Err(AppError::Power(format!(
            "拒绝向公网地址发送 WOL 广播包: {ip}"
        )));
    }
    Ok(addr)
}

/// 发送标准 Wake-on-LAN 魔术包（仅允许本局域网广播地址与 UDP 7/9 端口，无同步 DNS 解析）
pub fn send_wol_packet(mac_str: &str, broadcast_addr: Option<&str>) -> AppResult<()> {
    let mac = parse_mac(mac_str)?;
    let packet = wake_on_lan::MagicPacket::new(&mac);
    let target = match broadcast_addr.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => validate_wol_broadcast(raw)?,
        None => SocketAddrV4::new(Ipv4Addr::BROADCAST, 9),
    };
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_broadcast(true)?;
    socket.send_to(packet.magic_bytes(), target)?;
    tracing::info!("已向 {mac_str} 发送 WOL 魔术包 ({target})");
    Ok(())
}

/// 获取本机物理主网卡的 MAC 地址（使用完整 System32 PowerShell 路径 + CREATE_NO_WINDOW + 进程级缓存）
pub fn get_primary_mac_address() -> Option<String> {
    static CACHED_MAC: OnceLock<Option<String>> = OnceLock::new();
    CACHED_MAC
        .get_or_init(|| {
            let ps_exe = system32_exe(r"WindowsPowerShell\v1.0\powershell.exe");
            let mut cmd = Command::new(ps_exe);
            cmd.args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "Get-CimInstance Win32_NetworkAdapter -Filter \"NetEnabled=true AND PhysicalAdapter=true\" | Where-Object { $_.MACAddress -and $_.Name -notmatch 'Tailscale|VirtualBox|Radmin|Hyper-V|VMware|TAP|Loopback' } | Select-Object -First 1 -ExpandProperty MACAddress",
            ]);
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);

            let out = cmd.output().ok()?;
            let mac = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if parse_mac(&mac).is_ok() {
                Some(mac)
            } else {
                None
            }
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_strict_mac_and_rejects_malformed_or_public_broadcast() {
        assert_eq!(
            parse_mac("AA:BB:CC:DD:EE:FF").unwrap(),
            [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]
        );
        assert_eq!(
            parse_mac("aa-bb-cc-dd-ee-ff").unwrap(),
            [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]
        );
        assert_eq!(
            parse_mac("AABB.CCDD.EEFF").unwrap(),
            [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]
        );
        assert!(parse_mac("12:34").is_err());
        assert!(parse_mac("00:00:00:00:00:00").is_err());
        assert!(parse_mac("FF:FF:FF:FF:FF:FF").is_err());
        assert!(parse_mac("My PC 12:34:56:78:9A").is_err());

        assert!(validate_wol_broadcast("255.255.255.255:9").is_ok());
        assert!(validate_wol_broadcast("192.168.1.255:7").is_ok());
        assert!(validate_wol_broadcast("8.8.8.8:9").is_err());
        assert!(validate_wol_broadcast("192.168.1.255:53").is_err());
        assert!(validate_wol_broadcast("evil.example.com:9").is_err());
    }
}
