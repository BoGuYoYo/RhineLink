use crate::error::{AppError, AppResult};
use crate::profiles::{validate_host_app_name, validate_resolution_spec, Profile};
use std::net::IpAddr;

fn bool_flag(flag: &str, enabled: bool) -> String {
    if enabled {
        format!("--{flag}")
    } else {
        format!("--no-{flag}")
    }
}

fn validate_moonlight_host_ip(host_ip: &str) -> AppResult<String> {
    let ip: IpAddr = host_ip
        .trim()
        .parse()
        .map_err(|_| AppError::InvalidInput(format!("非法的串流目标 IP: {host_ip}")))?;
    Ok(ip.to_string())
}

/// 将 RhineLink 场景预设映射为已严格校验的 Moonlight CLI 参数列表（防 QCommandLineParser 参数注入）
pub fn build_stream_args(
    host_ip: &str,
    profile: &Profile,
    native_resolution: Option<(u32, u32)>,
) -> AppResult<Vec<String>> {
    let safe_ip = validate_moonlight_host_ip(host_ip)?;
    profile.validate()?;
    let safe_app = validate_host_app_name(&profile.host_app)?;

    let resolved_res = if profile.resolution.trim().eq_ignore_ascii_case("native") {
        native_resolution
            .map(|(w, h)| format!("{w}x{h}"))
            .unwrap_or_else(|| "1920x1080".to_string())
    } else {
        validate_resolution_spec(&profile.resolution)?
    };

    let mut args = vec!["stream".to_string(), safe_ip, safe_app];

    args.push("--resolution".to_string());
    args.push(resolved_res);

    args.push("--fps".to_string());
    args.push(profile.fps.to_string());

    args.push("--bitrate".to_string());
    args.push(profile.bitrate_kbps.to_string());

    args.push("--video-codec".to_string());
    args.push(profile.codec.as_moonlight_arg().to_string());

    args.push(bool_flag("yuv444", profile.yuv444));
    args.push(bool_flag("vsync", profile.vsync));
    args.push(bool_flag("frame-pacing", profile.frame_pacing));
    args.push(bool_flag("absolute-mouse", profile.absolute_mouse));

    args.push("--display-mode".to_string());
    args.push(profile.display_mode.as_moonlight_arg().to_string());

    args.push("--capture-system-keys".to_string());
    args.push(profile.capture_system_keys.as_moonlight_arg().to_string());

    args.push("--audio-config".to_string());
    args.push(profile.audio_config.as_moonlight_arg().to_string());

    args.push(bool_flag("multi-controller", profile.multi_controller));
    args.push(bool_flag("background-gamepad", profile.background_gamepad));
    args.push(bool_flag("performance-overlay", profile.performance_overlay));
    args.push(bool_flag("quit-after", profile.quit_after));
    args.push(bool_flag("keep-awake", profile.keep_awake));

    Ok(args)
}

pub fn build_pair_args(host_ip: &str, pin: &str) -> AppResult<Vec<String>> {
    let safe_ip = validate_moonlight_host_ip(host_ip)?;
    if pin.len() != 4 || !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err(AppError::InvalidInput("配对 PIN 必须为 4 位数字".to_string()));
    }
    Ok(vec![
        "pair".to_string(),
        safe_ip,
        "--pin".to_string(),
        pin.to_string(),
    ])
}

pub fn build_quit_args(host_ip: &str) -> AppResult<Vec<String>> {
    let safe_ip = validate_moonlight_host_ip(host_ip)?;
    Ok(vec!["quit".to_string(), safe_ip])
}

pub fn build_list_args(host_ip: &str) -> AppResult<Vec<String>> {
    let safe_ip = validate_moonlight_host_ip(host_ip)?;
    Ok(vec!["list".to_string(), safe_ip])
}

/// 解码 Windows 控制台/Qt 子进程输出（优先 UTF-8，回退 Windows 本地 ANSI 代码页如 GBK/CP936，杜绝中文报错乱码）
pub fn decode_console_output(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if let Ok(utf8) = std::str::from_utf8(bytes) {
        return utf8.to_string();
    }
    #[cfg(windows)]
    {
        use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
        unsafe {
            let needed = MultiByteToWideChar(
                CP_ACP,
                MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
                bytes,
                None,
            );
            if needed > 0 {
                let mut wide = vec![0u16; needed as usize];
                let written = MultiByteToWideChar(
                    CP_ACP,
                    MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
                    bytes,
                    Some(&mut wide),
                );
                if written > 0 {
                    return String::from_utf16_lossy(&wide[..written as usize]);
                }
            }
        }
    }
    String::from_utf8_lossy(bytes).to_string()
}

/// 根据被控端 Sunshine 实际已发布的应用列表解析最终启动应用名：
/// 1. 优先精确匹配预设请求的应用（例如 RL·Desktop / RL·Game）；
/// 2. 若宿主机尚未点击「同步 RhineLink 应用」，自动回退到原生 "Desktop" / "桌面"；
/// 3. 否则回退到列表首个应用，避免刚配对完又因找不到 RL·Desktop 而启动失败。
pub fn resolve_effective_host_app(requested: &str, available_apps: &[String]) -> String {
    if available_apps.is_empty() {
        return requested.to_string();
    }
    if let Some(exact) = available_apps
        .iter()
        .find(|a| a.eq_ignore_ascii_case(requested.trim()))
    {
        return exact.clone();
    }
    if let Some(desktop) = available_apps.iter().find(|a| {
        let l = a.trim().to_ascii_lowercase();
        l == "desktop" || a.trim() == "桌面" || l.contains("desktop")
    }) {
        return desktop.clone();
    }
    available_apps[0].clone()
}

/// 将 Moonlight 进程异常输出翻译为易于理解的中文提示（兼容中/英文 Qt 输出）
pub fn translate_moonlight_error(exit_code: Option<i32>, combined_output: &str) -> String {
    let lower = combined_output.to_lowercase();
    if lower.contains("failed to connect")
        || lower.contains("connection refused")
        || combined_output.contains("无法连接")
        || combined_output.contains("连接失败")
    {
        return "无法连接到被控端 Sunshine（47989/47984），请检查被控端 Sunshine 是否已运行以及防火墙是否放行虚拟网段（10.126.0.0/16 或 100.64.0.0/10）".to_string();
    }
    if lower.contains("already paired") || combined_output.contains("已配对") {
        return "该主机已与本机 Moonlight 完成配对".to_string();
    }
    if lower.contains("not paired")
        || combined_output.contains("未配对")
        || combined_output.contains("尚未配对")
        || (lower.contains("pair") && lower.contains("failed"))
    {
        return "主机尚未完成配对或拒绝配对，请先建立双机互信（或在被控端完成 Sunshine 凭据初始化/手动 PIN 配对）后再连接".to_string();
    }
    if lower.contains("unable to find app")
        || lower.contains("app not found")
        || combined_output.contains("找不到")
    {
        return "在被控端 Sunshine 中未找到目标应用（RL·Desktop / RL·Game），请在被控端设置页点击「同步 RhineLink 应用」".to_string();
    }
    if lower.contains("4:4:4") || lower.contains("yuv444") {
        return "当前显卡或解码器不支持 HEVC 4:4:4，请在办公预设中关闭 YUV 4:4:4 或切换编码器".to_string();
    }
    match exit_code {
        Some(0) => "串流已正常结束".to_string(),
        Some(code) => {
            let snippet = combined_output.trim();
            if snippet.is_empty() {
                format!("Moonlight 异常退出（退出码 {code}）")
            } else {
                format!("Moonlight 异常退出（码 {code}）: {snippet}")
            }
        }
        None => "Moonlight 进程已被终止".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::builtin_profiles;

    #[test]
    fn office_profile_maps_to_expected_moonlight_cli() {
        let office = &builtin_profiles()[0];
        let args = build_stream_args("100.64.0.10", office, Some((2560, 1440))).unwrap();
        assert_eq!(args[0], "stream");
        assert_eq!(args[1], "100.64.0.10");
        assert_eq!(args[2], "RL·Desktop");
        assert!(args.contains(&"2560x1440".to_string()));
        assert!(args.contains(&"--yuv444".to_string()));
        assert!(args.contains(&"--absolute-mouse".to_string()));
        assert!(args.contains(&"--vsync".to_string()));
        assert!(args.contains(&"borderless".to_string()));
    }

    #[test]
    fn game_profile_maps_to_low_latency_cli() {
        let game = &builtin_profiles()[1];
        let args = build_stream_args("100.64.0.10", game, Some((1920, 1080))).unwrap();
        assert_eq!(args[2], "RL·Game");
        assert!(args.contains(&"120".to_string()));
        assert!(args.contains(&"80000".to_string()));
        assert!(args.contains(&"--no-yuv444".to_string()));
        assert!(args.contains(&"--no-vsync".to_string()));
        assert!(args.contains(&"--no-frame-pacing".to_string()));
        assert!(args.contains(&"--no-absolute-mouse".to_string()));
        assert!(args.contains(&"--multi-controller".to_string()));
        assert!(args.contains(&"fullscreen".to_string()));
    }

    #[test]
    fn blocks_moonlight_cli_argument_injection() {
        let mut evil = builtin_profiles()[0].clone();
        evil.host_app = "--quit-after".to_string();
        assert!(build_stream_args("100.64.0.10", &evil, None).is_err());

        let office = &builtin_profiles()[0];
        assert!(build_stream_args("--help", office, None).is_err());
        assert!(build_pair_args("100.64.0.10", "12ab").is_err());
    }

    #[test]
    fn error_translation_is_actionable() {
        let msg = translate_moonlight_error(Some(1), "Unable to find app RL·Game");
        assert!(msg.contains("未找到目标应用"));

        let zh_unpaired = translate_moonlight_error(
            Some(-1),
            "主机 Zephyr 未配对，请在查看游戏列表前使用 Moonlight 配对。",
        );
        assert!(zh_unpaired.contains("尚未完成配对"));

        assert_eq!(
            build_list_args("10.126.126.2").unwrap(),
            vec!["list".to_string(), "10.126.126.2".to_string()]
        );
        assert_eq!(
            resolve_effective_host_app("RL·Desktop", &["Desktop".to_string()]),
            "Desktop"
        );
        assert_eq!(
            resolve_effective_host_app(
                "RL·Game",
                &["Desktop".to_string(), "RL·Game".to_string()]
            ),
            "RL·Game"
        );
    }
}
