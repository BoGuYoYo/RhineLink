use crate::error::{AppError, AppResult};
use std::net::UdpSocket;
use std::process::Command;

pub fn parse_mac(mac_str: &str) -> AppResult<[u8; 6]> {
    let cleaned: String = mac_str
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect();
    if cleaned.len() != 12 {
        return Err(AppError::Power(format!("MAC 地址格式无效: {mac_str}")));
    }
    let mut bytes = [0u8; 6];
    for i in 0..6 {
        bytes[i] = u8::from_str_radix(&cleaned[i * 2..i * 2 + 2], 16)
            .map_err(|_| AppError::Power(format!("MAC 地址字节解析失败: {mac_str}")))?;
    }
    Ok(bytes)
}

/// 发送标准 Wake-on-LAN 魔术包（UDP 广播端口 9）
pub fn send_wol_packet(mac_str: &str, broadcast_addr: Option<&str>) -> AppResult<()> {
    let mac = parse_mac(mac_str)?;
    let packet = wake_on_lan::MagicPacket::new(&mac);
    let target = broadcast_addr.unwrap_or("255.255.255.255:9");
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_broadcast(true)?;
    socket.send_to(packet.magic_bytes(), target)?;
    tracing::info!("已向 {mac_str} 发送 WOL 魔术包 ({target})");
    Ok(())
}

/// 获取本机物理主网卡的 MAC 地址（排除 Tailscale / VirtualBox / Radmin 等虚拟网卡）
pub fn get_primary_mac_address() -> Option<String> {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "Get-CimInstance Win32_NetworkAdapter -Filter \"NetEnabled=true AND PhysicalAdapter=true\" | Where-Object { $_.MACAddress -and $_.Name -notmatch 'Tailscale|VirtualBox|Radmin|Hyper-V|VMware|TAP|Loopback' } | Select-Object -First 1 -ExpandProperty MACAddress",
        ])
        .output()
        .ok()?;
    let mac = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if parse_mac(&mac).is_ok() {
        Some(mac)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colon_and_dash_mac() {
        assert_eq!(
            parse_mac("AA:BB:CC:DD:EE:FF").unwrap(),
            [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]
        );
        assert_eq!(
            parse_mac("aa-bb-cc-dd-ee-ff").unwrap(),
            [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]
        );
        assert!(parse_mac("12:34").is_err());
    }
}
