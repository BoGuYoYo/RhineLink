use crate::error::{AppError, AppResult};
use crate::tailscale::LinkKind;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::path::Path;
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingResult {
    pub target_ip: String,
    pub link: LinkKind,
    pub latency_ms: Option<u32>,
    pub raw_output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetcheckResult {
    pub udp: bool,
    pub ipv4: bool,
    pub ipv6: bool,
    pub mapping_varies_by_dest_ip: Option<bool>,
    pub nearest_derp: Option<String>,
    pub raw_output: String,
}

fn duration_to_ms(value: f64, unit: &str) -> f64 {
    match unit {
        "ns" => value / 1_000_000.0,
        "µs" | "us" | "μs" => value / 1_000.0,
        "ms" => value,
        "s" => value * 1_000.0,
        _ => value,
    }
}

pub fn parse_ping_output(target_ip: &str, stdout: &str) -> PingResult {
    // 示例行：
    // pong from home-3070 (100.101.102.103) via 192.168.1.50:41641 in 420µs
    // pong from home-3070 (100.101.102.103) via 192.168.1.50:41641 in 4ms
    // pong from office-mini (100.101.102.104) via DERP(hkg) in 1.2s
    let direct_re =
        Regex::new(r"via\s+([0-9a-fA-F\.\[\]:]+)\s+in\s+([0-9]+(?:\.[0-9]+)?)(ns|µs|μs|us|ms|s)\b")
            .unwrap();
    let derp_re =
        Regex::new(r"via\s+DERP\(([^)]+)\)\s+in\s+([0-9]+(?:\.[0-9]+)?)(ns|µs|μs|us|ms|s)\b")
            .unwrap();

    let mut link = LinkKind::Unknown;
    let mut latencies: Vec<f64> = Vec::new();

    for line in stdout.lines() {
        if let Some(cap) = derp_re.captures(line) {
            if !link.is_direct() {
                link = LinkKind::Relay {
                    region: cap[1].to_string(),
                };
            }
            if let Ok(v) = cap[2].parse::<f64>() {
                latencies.push(duration_to_ms(v, &cap[3]));
            }
        } else if let Some(cap) = direct_re.captures(line) {
            link = LinkKind::Direct {
                endpoint: cap[1].to_string(),
            };
            if let Ok(v) = cap[2].parse::<f64>() {
                latencies.push(duration_to_ms(v, &cap[3]));
            }
        }
    }

    let latency_ms = if latencies.is_empty() {
        None
    } else {
        let avg = latencies.iter().sum::<f64>() / latencies.len() as f64;
        Some(avg.round().max(1.0) as u32)
    };

    PingResult {
        target_ip: target_ip.to_string(),
        link,
        latency_ms,
        raw_output: stdout.to_string(),
    }
}

pub async fn ping_peer(tailscale_exe: &Path, target_ip: &str, count: u8) -> AppResult<PingResult> {
    let parsed_ip: IpAddr = target_ip
        .trim()
        .parse()
        .map_err(|_| AppError::Tailscale(format!("非法的 ping 目标 IP: {target_ip}")))?;
    let safe_ip = parsed_ip.to_string();
    let safe_count = count.clamp(1, 10);

    let mut cmd = Command::new(tailscale_exe);
    cmd.args([
        "ping",
        "-c",
        &safe_count.to_string(),
        "--timeout",
        "3s",
        "--",
        &safe_ip,
    ])
    .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let timeout_secs = (safe_count as u64) * 4 + 4;
    let output = tokio::time::timeout(Duration::from_secs(timeout_secs), cmd.output())
        .await
        .map_err(|_| AppError::Tailscale("执行 tailscale ping 超时".to_string()))?
        .map_err(|e| AppError::Tailscale(format!("执行 tailscale ping 失败: {e}")))?;

    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(parse_ping_output(&safe_ip, &combined))
}

pub fn parse_netcheck_output(stdout: &str) -> NetcheckResult {
    let mut udp = false;
    let mut ipv4 = false;
    let mut ipv6 = false;
    let mut mapping_varies = None;
    let mut nearest_derp = None;

    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("* UDP:") {
            udp = rest.trim().eq_ignore_ascii_case("true");
        } else if let Some(rest) = trimmed.strip_prefix("* IPv4:") {
            ipv4 = rest.trim().starts_with("yes");
        } else if let Some(rest) = trimmed.strip_prefix("* IPv6:") {
            ipv6 = rest.trim().starts_with("yes");
        } else if let Some(rest) = trimmed.strip_prefix("* MappingVariesByDestIP:") {
            let v = rest.trim();
            if v.eq_ignore_ascii_case("true") {
                mapping_varies = Some(true);
            } else if v.eq_ignore_ascii_case("false") {
                mapping_varies = Some(false);
            }
        } else if let Some(rest) = trimmed.strip_prefix("* Nearest DERP:") {
            nearest_derp = Some(rest.trim().to_string());
        }
    }

    NetcheckResult {
        udp,
        ipv4,
        ipv6,
        mapping_varies_by_dest_ip: mapping_varies,
        nearest_derp,
        raw_output: stdout.to_string(),
    }
}

pub async fn run_netcheck(tailscale_exe: &Path) -> AppResult<NetcheckResult> {
    let mut cmd = Command::new(tailscale_exe);
    cmd.arg("netcheck").kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(Duration::from_secs(12), cmd.output())
        .await
        .map_err(|_| AppError::Tailscale("执行 tailscale netcheck 超时".to_string()))?
        .map_err(|e| AppError::Tailscale(format!("执行 tailscale netcheck 失败: {e}")))?;

    if !output.status.success() {
        return Err(AppError::Tailscale(format!(
            "tailscale netcheck 执行失败: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_netcheck_output(&stdout))
}

/// 校验某个 Tailscale IP 的用户身份（tailscale whois）
pub async fn whois_user_login(tailscale_exe: &Path, ip: &str) -> AppResult<Option<String>> {
    let parsed_ip: IpAddr = ip
        .trim()
        .parse()
        .map_err(|_| AppError::Tailscale(format!("非法的 whois IP: {ip}")))?;
    let safe_ip = parsed_ip.to_string();

    let mut cmd = Command::new(tailscale_exe);
    cmd.args(["whois", "--json", "--", &safe_ip])
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(Duration::from_secs(8), cmd.output())
        .await
        .map_err(|_| AppError::Tailscale("执行 tailscale whois 超时".to_string()))?
        .map_err(|e| AppError::Tailscale(format!("执行 tailscale whois 失败: {e}")))?;
    if !output.status.success() {
        return Ok(None);
    }
    let v: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    Ok(v.pointer("/UserProfile/LoginName")
        .and_then(|s| s.as_str())
        .map(|s| s.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_direct_derp_subms_and_seconds_ping() {
        let direct_out = "\
pong from home-3070 (100.101.102.103) via DERP(hkg) in 54ms
pong from home-3070 (100.101.102.103) via 192.168.1.50:41641 in 4ms
pong from home-3070 (100.101.102.103) via 192.168.1.50:41641 in 6ms
";
        let res = parse_ping_output("100.101.102.103", direct_out);
        assert!(res.link.is_direct());
        assert_eq!(res.latency_ms, Some(21));

        let relay_out = "pong from office (100.101.102.104) via DERP(tok) in 82.4ms\n";
        let res2 = parse_ping_output("100.101.102.104", relay_out);
        assert_eq!(
            res2.link,
            LinkKind::Relay {
                region: "tok".to_string()
            }
        );
        assert_eq!(res2.latency_ms, Some(82));

        // 局域网亚毫秒 µs 与慢速秒级 s 单位必须正确解析
        let lan_us = "pong from lan (100.64.0.2) via 192.168.1.2:41641 in 420µs\n";
        let res3 = parse_ping_output("100.64.0.2", lan_us);
        assert!(res3.link.is_direct());
        assert_eq!(res3.latency_ms, Some(1));

        let slow_s = "pong from slow (100.64.0.3) via DERP(sfo) in 1.25s\n";
        let res4 = parse_ping_output("100.64.0.3", slow_s);
        assert_eq!(res4.latency_ms, Some(1250));
    }

    #[test]
    fn parse_netcheck_sample() {
        let out = "\
Report:
\t* UDP: true
\t* IPv4: yes, 171.36.22.35:41641
\t* IPv6: yes, [2408::1]:41641
\t* MappingVariesByDestIP: false
\t* Nearest DERP: Hong Kong
";
        let nc = parse_netcheck_output(out);
        assert!(nc.udp);
        assert!(nc.ipv4);
        assert!(nc.ipv6);
        assert_eq!(nc.mapping_varies_by_dest_ip, Some(false));
        assert_eq!(nc.nearest_derp.as_deref(), Some("Hong Kong"));
    }
}
