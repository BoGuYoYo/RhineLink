use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "UPPERCASE")]
pub enum VideoCodec {
    #[serde(rename = "H.264")]
    H264,
    #[serde(rename = "HEVC")]
    Hevc,
    #[serde(rename = "AV1")]
    Av1,
    #[serde(rename = "auto")]
    Auto,
}

impl VideoCodec {
    pub fn as_moonlight_arg(&self) -> &'static str {
        match self {
            VideoCodec::H264 => "H.264",
            VideoCodec::Hevc => "HEVC",
            VideoCodec::Av1 => "AV1",
            VideoCodec::Auto => "auto",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DisplayMode {
    Fullscreen,
    Borderless,
    Windowed,
}

impl DisplayMode {
    pub fn as_moonlight_arg(&self) -> &'static str {
        match self {
            DisplayMode::Fullscreen => "fullscreen",
            DisplayMode::Borderless => "borderless",
            DisplayMode::Windowed => "windowed",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CaptureSystemKeys {
    Never,
    Fullscreen,
    Always,
}

impl CaptureSystemKeys {
    pub fn as_moonlight_arg(&self) -> &'static str {
        match self {
            CaptureSystemKeys::Never => "never",
            CaptureSystemKeys::Fullscreen => "fullscreen",
            CaptureSystemKeys::Always => "always",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum AudioConfig {
    #[serde(rename = "stereo")]
    Stereo,
    #[serde(rename = "5.1-surround")]
    Surround51,
    #[serde(rename = "7.1-surround")]
    Surround71,
}

impl AudioConfig {
    pub fn as_moonlight_arg(&self) -> &'static str {
        match self {
            AudioConfig::Stereo => "stereo",
            AudioConfig::Surround51 => "5.1-surround",
            AudioConfig::Surround71 => "7.1-surround",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub builtin: bool,
    /// "native" 表示跟随客户端主屏分辨率，或 "1920x1080" / "2560x1440"
    pub resolution: String,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub codec: VideoCodec,
    pub yuv444: bool,
    pub vsync: bool,
    pub frame_pacing: bool,
    pub absolute_mouse: bool,
    pub display_mode: DisplayMode,
    #[serde(default = "default_capture_keys")]
    pub capture_system_keys: CaptureSystemKeys,
    #[serde(default = "default_audio")]
    pub audio_config: AudioConfig,
    #[serde(default)]
    pub multi_controller: bool,
    #[serde(default)]
    pub background_gamepad: bool,
    #[serde(default)]
    pub performance_overlay: bool,
    #[serde(default)]
    pub quit_after: bool,
    #[serde(default = "default_true")]
    pub keep_awake: bool,
    pub host_app: String,
    #[serde(default)]
    pub host_actions: Vec<String>,
}

fn default_capture_keys() -> CaptureSystemKeys {
    CaptureSystemKeys::Fullscreen
}

fn default_audio() -> AudioConfig {
    AudioConfig::Stereo
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProfileOverrides {
    pub resolution: Option<String>,
    pub fps: Option<u32>,
    pub bitrate_kbps: Option<u32>,
    pub codec: Option<VideoCodec>,
    pub yuv444: Option<bool>,
    pub display_mode: Option<DisplayMode>,
    pub performance_overlay: Option<bool>,
    pub host_app: Option<String>,
}

impl Profile {
    /// 严格校验预设参数范围，防止 Moonlight Qt CLI 参数注入（如 `-` 前缀）或越界码率/分辨率
    pub fn validate(&self) -> AppResult<()> {
        if self.id.is_empty()
            || self.id.len() > 64
            || !self
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return Err(AppError::InvalidInput(format!(
                "预设 ID 仅允许 1-64 位字母数字/短横线/下划线: {}",
                self.id
            )));
        }
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(|c| c.is_control()) {
            return Err(AppError::InvalidInput("预设名称必须为 1-64 个可打印字符".to_string()));
        }
        validate_resolution_spec(&self.resolution)?;
        if self.fps == 0 || self.fps > 500 {
            return Err(AppError::InvalidInput(format!(
                "帧率必须在 1..=500 之间（收到 {}）",
                self.fps
            )));
        }
        if self.bitrate_kbps < 500 || self.bitrate_kbps > 500_000 {
            return Err(AppError::InvalidInput(format!(
                "码率必须在 500..=500000 kbps 之间（收到 {}）",
                self.bitrate_kbps
            )));
        }
        validate_host_app_name(&self.host_app)?;
        Ok(())
    }

    pub fn apply_overrides(&self, ov: &ProfileOverrides) -> Self {
        let mut p = self.clone();
        if let Some(r) = &ov.resolution {
            p.resolution = r.clone();
        }
        if let Some(f) = ov.fps {
            p.fps = f;
        }
        if let Some(b) = ov.bitrate_kbps {
            p.bitrate_kbps = b;
        }
        if let Some(c) = &ov.codec {
            p.codec = c.clone();
        }
        if let Some(y) = ov.yuv444 {
            p.yuv444 = y;
        }
        if let Some(d) = &ov.display_mode {
            p.display_mode = d.clone();
        }
        if let Some(po) = ov.performance_overlay {
            p.performance_overlay = po;
        }
        if let Some(app) = &ov.host_app {
            p.host_app = app.clone();
        }
        p
    }
}

pub fn validate_resolution_spec(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("native") {
        return Ok("native".to_string());
    }
    let Some((w_s, h_s)) = trimmed.split_once('x').or_else(|| trimmed.split_once('X')) else {
        return Err(AppError::InvalidInput(format!(
            "分辨率格式无效（需为 native 或 宽x高）: {raw}"
        )));
    };
    let w: u32 = w_s
        .parse()
        .map_err(|_| AppError::InvalidInput(format!("分辨率宽度无效: {raw}")))?;
    let h: u32 = h_s
        .parse()
        .map_err(|_| AppError::InvalidInput(format!("分辨率高度无效: {raw}")))?;
    if !(320..=7680).contains(&w) || !(240..=4320).contains(&h) {
        return Err(AppError::InvalidInput(format!(
            "分辨率超出支持范围 (320x240 .. 7680x4320): {w}x{h}"
        )));
    }
    Ok(format!("{w}x{h}"))
}

pub fn validate_host_app_name(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().count() > 128
        || trimmed.starts_with('-')
        || trimmed.chars().any(|c| c.is_control())
    {
        return Err(AppError::InvalidInput(format!(
            "非法的远程应用名（不可为空、不可包含控制字符、不可由 '-' 开头）: {raw:?}"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn builtin_profiles() -> Vec<Profile> {
    vec![
        Profile {
            id: "office".to_string(),
            name: "办公".to_string(),
            description: "原生分辨率 + YUV 4:4:4 色度清晰文字 + 绝对鼠标指针 + 剪贴板同步"
                .to_string(),
            builtin: true,
            resolution: "native".to_string(),
            fps: 60,
            bitrate_kbps: 20_000,
            codec: VideoCodec::Hevc,
            yuv444: true,
            vsync: true,
            frame_pacing: true,
            absolute_mouse: true,
            display_mode: DisplayMode::Borderless,
            capture_system_keys: CaptureSystemKeys::Fullscreen,
            audio_config: AudioConfig::Stereo,
            multi_controller: false,
            background_gamepad: false,
            performance_overlay: false,
            quit_after: false,
            keep_awake: true,
            host_app: "RL·Desktop".to_string(),
            host_actions: vec!["keep_awake".to_string()],
        },
        Profile {
            id: "game".to_string(),
            name: "游戏".to_string(),
            description: "1080p 120fps 高码率 + 关闭垂直同步与帧节奏 + 相对鼠标 + 手柄直通"
                .to_string(),
            builtin: true,
            resolution: "1920x1080".to_string(),
            fps: 120,
            bitrate_kbps: 80_000,
            codec: VideoCodec::Hevc,
            yuv444: false,
            vsync: false,
            frame_pacing: false,
            absolute_mouse: false,
            display_mode: DisplayMode::Fullscreen,
            capture_system_keys: CaptureSystemKeys::Fullscreen,
            audio_config: AudioConfig::Stereo,
            multi_controller: true,
            background_gamepad: true,
            performance_overlay: false,
            quit_after: false,
            keep_awake: true,
            host_app: "RL·Game".to_string(),
            host_actions: vec![
                "keep_awake".to_string(),
                "focus_assist".to_string(),
                "high_perf_power".to_string(),
                "match_refresh".to_string(),
            ],
        },
        Profile {
            id: "weak".to_string(),
            name: "弱网".to_string(),
            description: "720p 60fps 6Mbps 低带宽容错，适合 DERP 中继或校园网/移动热点"
                .to_string(),
            builtin: true,
            resolution: "1280x720".to_string(),
            fps: 60,
            bitrate_kbps: 6_000,
            codec: VideoCodec::Hevc,
            yuv444: false,
            vsync: true,
            frame_pacing: true,
            absolute_mouse: true,
            display_mode: DisplayMode::Windowed,
            capture_system_keys: CaptureSystemKeys::Never,
            audio_config: AudioConfig::Stereo,
            multi_controller: false,
            background_gamepad: false,
            performance_overlay: false,
            quit_after: false,
            keep_awake: true,
            host_app: "RL·Desktop".to_string(),
            host_actions: vec!["keep_awake".to_string()],
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileRecommendation {
    pub profile_id: String,
    pub reason: String,
    pub game_ready: bool,
    pub suggested_bitrate_kbps: u32,
}

pub fn recommend_for_link(is_direct: bool, latency_ms: Option<u32>) -> ProfileRecommendation {
    match (is_direct, latency_ms) {
        (true, Some(ms)) if ms < 20 => ProfileRecommendation {
            profile_id: "game".to_string(),
            reason: format!("Tailscale 直连且延迟仅 {ms}ms，适合游戏（120fps）与高清晰办公"),
            game_ready: true,
            suggested_bitrate_kbps: 80_000,
        },
        (true, Some(ms)) if ms <= 60 => ProfileRecommendation {
            profile_id: "office".to_string(),
            reason: format!("Tailscale 直连延迟 {ms}ms，推荐办公模式；游戏建议码率 40-50Mbps"),
            game_ready: true,
            suggested_bitrate_kbps: 45_000,
        },
        (true, None) => ProfileRecommendation {
            profile_id: "office".to_string(),
            reason: "Tailscale 已直连，延迟尚未测量，默认推荐办公模式".to_string(),
            game_ready: true,
            suggested_bitrate_kbps: 20_000,
        },
        (false, Some(ms)) => ProfileRecommendation {
            profile_id: "weak".to_string(),
            reason: format!(
                "当前走 DERP 中继（延迟 {ms}ms），带宽受限，建议弱网预设或开放 UDP 41641"
            ),
            game_ready: false,
            suggested_bitrate_kbps: 6_000,
        },
        _ => ProfileRecommendation {
            profile_id: "weak".to_string(),
            reason: "链路未直连或延迟高于 60ms，推荐弱网预设以保证操作流畅".to_string(),
            game_ready: false,
            suggested_bitrate_kbps: 6_000,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_profiles_has_three_presets() {
        let profiles = builtin_profiles();
        assert_eq!(profiles.len(), 3);
        assert_eq!(profiles[0].id, "office");
        assert!(profiles[0].yuv444);
        assert!(profiles[0].absolute_mouse);
        assert_eq!(profiles[1].id, "game");
        assert_eq!(profiles[1].fps, 120);
        assert!(!profiles[1].vsync);
        assert!(!profiles[1].absolute_mouse);
        assert_eq!(profiles[2].id, "weak");
        assert_eq!(profiles[2].bitrate_kbps, 6_000);
    }

    #[test]
    fn recommend_thresholds_work() {
        let r1 = recommend_for_link(true, Some(11));
        assert_eq!(r1.profile_id, "game");
        assert!(r1.game_ready);

        let r2 = recommend_for_link(true, Some(38));
        assert_eq!(r2.profile_id, "office");
        assert!(r2.game_ready);

        let r3 = recommend_for_link(false, Some(85));
        assert_eq!(r3.profile_id, "weak");
        assert!(!r3.game_ready);
    }

    #[test]
    fn overrides_apply_cleanly() {
        let office = &builtin_profiles()[0];
        let modified = office.apply_overrides(&ProfileOverrides {
            fps: Some(90),
            yuv444: Some(false),
            bitrate_kbps: Some(30_000),
            ..Default::default()
        });
        assert_eq!(modified.fps, 90);
        assert!(!modified.yuv444);
        assert_eq!(modified.bitrate_kbps, 30_000);
        assert_eq!(modified.host_app, "RL·Desktop");
    }
}
