use crate::error::{AppError, AppResult};
use crate::tailscale::LinkKind;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;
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

pub fn parse_ping_output(target_ip: &str, stdout: &str) -> PingResult {
    // 示例行：
    // pong from home-3070 (100.101.102.103) via 192.168.1.50:41641 in 4ms
    // pong from office-mini (100.101.102.104) via DERP(hkg) in 68ms
    let direct_re = Regex::new(r"via\s+([0-9a-fA-F\.\[\]:]+)\s+in\s+([0-9]+(?:\.[0-9]+)?)ms").unwrap();
    let derp_re = Regex::new(r"via\s+DERP\(([^)]+)\)\s+in\s+([0-9]+(?:\.[0-9]+)?)ms").unwrap();

    let mut link = LinkKind::Unknown;
    let mut latencies: Vec<f64> = Vec::new();

    for line in stdout.lines() {
        if let Some(cap) = derp_re.captures(line) {
            if !link.is_direct() {
                link = LinkKind::Relay {
                    region: cap[1].to_string(),
                };
            }
            if let Ok(ms) = cap[2].parse::<f64>() {
                latencies.push(ms);
            }
        } else if let Some(cap) = direct_re.captures(line) {
            link = LinkKind::Direct {
                endpoint: cap[1].to_string(),
            };
            if let Ok(ms) = cap[2].parse::<f64>() {
                latencies.push(ms);
            }
        }
    }

    let latency_ms = if latencies.is_empty() {
        None
    } else {
        // 取后半段（直连协商稳定后）或平均值
        let avg = latencies.iter().sum::<f64>() / latencies.len() as f64;
        Some(avg.round() as u32)
    };

    PingResult {
        target_ip: target_ip.to_string(),
        link,
        latency_ms,
        raw_output: stdout.to_string(),
    }
}

pub async fn ping_peer(tailscale_exe: &Path, target_ip: &str, count: u8) -> AppResult<PingResult> {
    let mut cmd = Command::new(tailscale_exe);
    cmd.args(["ping", "-c", &count.to_string(), "--timeout", "3s", target_ip]);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = cmd
        .output()
        .await
        .map_err(|e| AppError::Tailscale(format!("执行 tailscale ping 失败: {e}")))?;

    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(parse_ping_output(target_ip, &combined))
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
    cmd.arg("netcheck");
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = cmd
        .output()
        .await
        .map_err(|e| AppError::Tailscale(format!("执行 tailscale netcheck 失败: {e}")))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_netcheck_output(&stdout))
}

/// 校验某个 Tailscale IP 的用户身份（tailscale whois）
pub async fn whois_user_login(tailscale_exe: &Path, ip: &str) -> AppResult<Option<String>> {
    let mut cmd = Command::new(tailscale_exe);
    cmd.args(["whois", "--json", ip]);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = cmd
        .output()
        .await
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
    fn parse_direct_and_derp_ping() {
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
