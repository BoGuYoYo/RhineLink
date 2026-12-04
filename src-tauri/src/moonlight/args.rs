use crate::profiles::Profile;

fn bool_flag(flag: &str, enabled: bool) -> String {
    if enabled {
        format!("--{flag}")
    } else {
        format!("--no-{flag}")
    }
}

/// 将 RhineLink 场景预设映射为已校验的 Moonlight 6.1.0 CLI 参数列表
pub fn build_stream_args(
    host_ip: &str,
    profile: &Profile,
    native_resolution: Option<(u32, u32)>,
) -> Vec<String> {
    let mut args = vec![
        "stream".to_string(),
        host_ip.to_string(),
        profile.host_app.clone(),
    ];

    let resolved_res = if profile.resolution.eq_ignore_ascii_case("native") {
        native_resolution
            .map(|(w, h)| format!("{w}x{h}"))
            .unwrap_or_else(|| "1920x1080".to_string())
    } else {
        profile.resolution.clone()
    };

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

    args
}

pub fn build_pair_args(host_ip: &str, pin: &str) -> Vec<String> {
    vec![
        "pair".to_string(),
        host_ip.to_string(),
        "--pin".to_string(),
        pin.to_string(),
    ]
}

pub fn build_quit_args(host_ip: &str) -> Vec<String> {
    vec!["quit".to_string(), host_ip.to_string()]
}

/// 将 Moonlight 进程异常输出翻译为易于理解的中文提示
pub fn translate_moonlight_error(exit_code: Option<i32>, combined_output: &str) -> String {
    let lower = combined_output.to_lowercase();
    if lower.contains("failed to connect") || lower.contains("connection refused") {
        return "无法连接到被控端 Sunshine（47989/47984），请检查 Sunshine 是否已运行以及防火墙是否放行 Tailscale 100.64.0.0/10".to_string();
    }
    if lower.contains("not paired") || lower.contains("pair") && lower.contains("failed") {
        return "主机尚未完成配对或拒绝配对，请确保已在被控端批准 RhineLink 互信并重新连接".to_string();
    }
    if lower.contains("unable to find app") || lower.contains("app not found") {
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
        let args = build_stream_args("100.64.0.10", office, Some((2560, 1440)));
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
        let args = build_stream_args("100.64.0.10", game, Some((1920, 1080)));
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
    fn error_translation_is_actionable() {
        let msg = translate_moonlight_error(Some(1), "Unable to find app RL·Game");
        assert!(msg.contains("未找到目标应用"));
    }
}
