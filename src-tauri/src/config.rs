use crate::error::{AppError, AppResult};
use crate::profiles::{builtin_profiles, Profile};
use directories::BaseDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AppRole {
    Host,
    Client,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NetworkMode {
    Easytier,
    Tailscale,
    Direct,
}

impl Default for NetworkMode {
    fn default() -> Self {
        NetworkMode::Easytier
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EasyTierConfig {
    pub enabled: bool,
    pub network_name: String,
    /// 公共发现/中继节点列表（支持官方公共节点或用户自建节点）
    pub public_nodes: Vec<String>,
    /// 空字符串表示自动 DHCP（默认 10.126.126.x/24），或手动指定如 "10.126.126.10/24"
    pub virtual_ipv4: String,
    pub rpc_port: u16,
    pub latency_first: bool,
    pub enable_kcp_proxy: bool,
    pub private_mode: bool,
}

impl Default for EasyTierConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            network_name: String::new(),
            public_nodes: crate::easytier::default_public_nodes(),
            virtual_ipv4: String::new(),
            rpc_port: 15898,
            latency_first: true,
            enable_kcp_proxy: false,
            // 注意：private_mode=true 会拒绝连接一切异网公共发现/中继节点，仅适用于自建同密钥私服
            private_mode: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ToolPathsConfig {
    #[serde(default)]
    pub easytier: String,
    #[serde(default)]
    pub tailscale: String,
    #[serde(default)]
    pub sunshine: String,
    #[serde(default)]
    pub moonlight: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_agent_port")]
    pub agent_port: u16,
    #[serde(default)]
    pub adapter_name: String,
    #[serde(default)]
    pub output_name: String,
    /// "parsec" | "vdd" | "none"
    #[serde(default = "default_virtual_display")]
    pub virtual_display: String,
    #[serde(default = "default_download_dir")]
    pub download_dir: String,
    /// 白名单允许远程下载的根目录
    #[serde(default)]
    pub allowed_download_roots: Vec<String>,
    #[serde(default = "default_sunshine_user")]
    pub sunshine_user: String,
    /// 是否向未互信的同 Tailnet 节点暴露 GPU/MAC/Sunshine 指纹（默认关闭以最小化信息泄露）
    #[serde(default)]
    pub expose_device_fingerprint: bool,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            agent_port: default_agent_port(),
            adapter_name: String::new(),
            output_name: String::new(),
            virtual_display: default_virtual_display(),
            download_dir: default_download_dir(),
            allowed_download_roots: vec![default_download_dir()],
            sunshine_user: default_sunshine_user(),
            expose_device_fingerprint: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientConfig {
    #[serde(default = "default_profile_id")]
    pub default_profile: String,
    /// "both" | "to_host" | "from_host" | "off"
    #[serde(default = "default_clipboard_mode")]
    pub clipboard_sync: String,
    #[serde(default = "default_true")]
    pub show_session_overlay: bool,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            default_profile: default_profile_id(),
            clipboard_sync: default_clipboard_mode(),
            show_session_overlay: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedDevice {
    pub name: String,
    pub ts_ip: String,
    #[serde(default)]
    pub mac: String,
    #[serde(default)]
    pub wol_relay: String,
    #[serde(default = "default_profile_id")]
    pub last_profile: String,
    #[serde(default)]
    pub last_connected_at: Option<String>,
    /// 是否由用户手动添加（局域网/IPv6/已有内网直连设备，无需 Tailscale 或 EasyTier）
    #[serde(default)]
    pub manual: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedPeer {
    pub key_id: String,
    pub name: String,
    pub public_key_b64: String,
    pub added_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_roles")]
    pub role: Vec<AppRole>,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_log_level")]
    pub log_level: String,
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    #[serde(default)]
    pub onboarding_completed: bool,
    /// 组网引擎模式："easytier"（默认免安装绿色内置）| "tailscale" | "direct"（纯局域网/直连）
    #[serde(default)]
    pub network_mode: NetworkMode,
    /// 内置 EasyTier 绿色组网配置（房间密钥经 DPAPI 单独加密落盘，绝不以明文存入 config.toml）
    #[serde(default)]
    pub easytier: EasyTierConfig,
    /// 可选的 GitHub Releases 下载加速镜像前缀（仅允许 HTTPS，下载后仍按官方 SHA-256 严格校验）
    #[serde(default)]
    pub github_mirror: String,
    #[serde(default)]
    pub paths: ToolPathsConfig,
    #[serde(default)]
    pub host: HostConfig,
    #[serde(default)]
    pub client: ClientConfig,
    #[serde(default)]
    pub devices: Vec<SavedDevice>,
    #[serde(default = "builtin_profiles")]
    pub profile: Vec<Profile>,
    #[serde(default)]
    pub trusted_clients: Vec<TrustedPeer>,
}

fn default_true() -> bool {
    true
}
fn default_version() -> u32 {
    2
}
fn default_agent_port() -> u16 {
    47100
}
fn default_virtual_display() -> String {
    "parsec".to_string()
}
fn default_download_dir() -> String {
    "%USERPROFILE%\\Downloads\\RhineLink".to_string()
}
fn default_sunshine_user() -> String {
    "rhinelink".to_string()
}
fn default_profile_id() -> String {
    "office".to_string()
}
fn default_clipboard_mode() -> String {
    "both".to_string()
}
fn default_roles() -> Vec<AppRole> {
    vec![AppRole::Host, AppRole::Client]
}
fn default_language() -> String {
    "zh-CN".to_string()
}
fn default_log_level() -> String {
    "info".to_string()
}
fn default_hotkey() -> String {
    "Ctrl+Alt+Shift+R".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: default_version(),
            role: default_roles(),
            autostart: false,
            language: default_language(),
            log_level: default_log_level(),
            hotkey: default_hotkey(),
            onboarding_completed: false,
            network_mode: NetworkMode::default(),
            easytier: EasyTierConfig::default(),
            github_mirror: String::new(),
            paths: ToolPathsConfig::default(),
            host: HostConfig::default(),
            client: ClientConfig::default(),
            devices: Vec::new(),
            profile: builtin_profiles(),
            trusted_clients: Vec::new(),
        }
    }
}

impl AppConfig {
    pub fn find_profile(&self, id: &str) -> Option<&Profile> {
        self.profile.iter().find(|p| p.id == id)
    }

    pub fn upsert_device(&mut self, device: SavedDevice) {
        self.devices.retain(|d| d.ts_ip != device.ts_ip);
        self.devices.insert(0, device);
    }
}

/// 返回 `%APPDATA%\RhineLink`（非 Windows 下回退到 config_dir/RhineLink）
pub fn app_data_dir() -> PathBuf {
    if let Some(base) = BaseDirs::new() {
        base.config_dir().join("RhineLink")
    } else {
        PathBuf::from(".rhinelink")
    }
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.toml")
}

pub fn log_dir() -> PathBuf {
    app_data_dir().join("logs")
}

pub fn display_backup_path() -> PathBuf {
    app_data_dir().join("display_backup.json")
}

pub fn upload_staging_dir() -> PathBuf {
    app_data_dir().join("staging")
}

pub fn load_or_create_config() -> AppResult<AppConfig> {
    load_or_create_config_at(&config_path())
}

/// 自动升级旧版配置：
/// - v1 曾错误默认开启 `private_mode = true` 且仅配置已失效的 `tcp://public.easytier.top:11010`，
///   会导致 EasyTier 拒绝连接异网公共节点从而一直卡在「DHCP 分配中」。
/// - 迁移到 v2 时自动修复该旧默认配置，同时完整保留用户自建的私有中继节点。
fn migrate_config(cfg: &mut AppConfig) -> bool {
    let mut changed = false;
    if cfg.profile.is_empty() {
        cfg.profile = builtin_profiles();
        changed = true;
    }
    if cfg.version < 2 {
        let all_legacy_or_empty = cfg.easytier.public_nodes.is_empty()
            || cfg
                .easytier
                .public_nodes
                .iter()
                .all(|n| crate::easytier::is_legacy_broken_public_node(n));
        if all_legacy_or_empty {
            cfg.easytier.public_nodes = crate::easytier::default_public_nodes();
            cfg.easytier.private_mode = false;
        } else if cfg.easytier.private_mode
            && cfg.easytier.public_nodes.iter().any(|n| {
                crate::easytier::is_legacy_broken_public_node(n)
                    || crate::easytier::DEFAULT_PUBLIC_NODES
                        .iter()
                        .any(|d| d.eq_ignore_ascii_case(n.trim()))
            })
        {
            cfg.easytier.private_mode = false;
        }
        cfg.version = 2;
        changed = true;
    }
    changed
}

pub fn load_or_create_config_at(path: &Path) -> AppResult<AppConfig> {
    let bak_path = backup_path_for(path);
    if path.exists() {
        let primary_res = fs::read_to_string(path)
            .map_err(|e| format!("读取主配置失败: {e}"))
            .and_then(|content| {
                toml::from_str::<AppConfig>(&content).map_err(|e| format!("解析主配置失败: {e}"))
            });

        match primary_res {
            Ok(mut cfg) => {
                if migrate_config(&mut cfg) {
                    let _ = save_config_at(path, &cfg);
                }
                return Ok(cfg);
            }
            Err(primary_err) => {
                // 主配置读取失败（含非法 UTF-8 截断）或 TOML 损坏时，自动尝试从 .bak 恢复
                if bak_path.is_file() {
                    if let Ok(bak_content) = fs::read_to_string(&bak_path) {
                        if let Ok(mut recovered) = toml::from_str::<AppConfig>(&bak_content) {
                            tracing::warn!(
                                "主配置 {} 损坏 ({primary_err})，已从备份 {} 自动恢复",
                                path.display(),
                                bak_path.display()
                            );
                            migrate_config(&mut recovered);
                            let _ = save_config_at(path, &recovered);
                            return Ok(recovered);
                        }
                    }
                }
                return Err(AppError::Config(format!("加载 config.toml 失败: {primary_err}")));
            }
        }
    } else if bak_path.is_file() {
        let bak_content = fs::read_to_string(&bak_path)?;
        let mut recovered: AppConfig = toml::from_str(&bak_content)
            .map_err(|e| AppError::Config(format!("从备份恢复 config.toml 失败: {e}")))?;
        migrate_config(&mut recovered);
        save_config_at(path, &recovered)?;
        Ok(recovered)
    } else {
        let cfg = AppConfig::default();
        save_config_at(path, &cfg)?;
        Ok(cfg)
    }
}

fn backup_path_for(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("config.toml");
    path.with_file_name(format!("{name}.bak"))
}

pub fn save_config(cfg: &AppConfig) -> AppResult<()> {
    save_config_at(&config_path(), cfg)
}

fn config_save_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// 原子写入配置：进程级互斥串行 -> 同目录临时文件 flush + sync_all -> 原子更新 .bak -> 原子替换目标文件
pub fn save_config_at(path: &Path, cfg: &AppConfig) -> AppResult<()> {
    use std::io::Write;

    let _guard = config_save_lock()
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let rendered = toml::to_string_pretty(cfg)
        .map_err(|e| AppError::Config(format!("序列化 config.toml 失败: {e}")))?;

    let tmp_path = path.with_file_name(format!(
        ".config.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));

    let write_res = (|| -> AppResult<()> {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(rendered.as_bytes())?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    // 仅在旧主配置可正常解析为 AppConfig 时原子更新 .bak 备份，避免损坏主配置污染有效备份
    if path.is_file() {
        let bak_path = backup_path_for(path);
        let bak_tmp = path.with_file_name(format!(
            ".config-bak.{}.tmp",
            uuid::Uuid::new_v4().simple()
        ));
        if let Ok(prev_text) = fs::read_to_string(path) {
            if toml::from_str::<AppConfig>(&prev_text).is_ok() {
                let bak_ok = (|| -> AppResult<()> {
                    let mut f = fs::File::create(&bak_tmp)?;
                    f.write_all(prev_text.as_bytes())?;
                    f.flush()?;
                    f.sync_all()?;
                    atomic_replace_file(&bak_tmp, &bak_path)?;
                    Ok(())
                })();
                if bak_ok.is_err() {
                    let _ = fs::remove_file(&bak_tmp);
                }
            }
        }
    }

    if let Err(e) = atomic_replace_file(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }

    Ok(())
}

#[cfg(windows)]
fn atomic_replace_file(src: &Path, dst: &Path) -> AppResult<()> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let src_h = HSTRING::from(src.as_os_str());
    let dst_h = HSTRING::from(dst.as_os_str());
    unsafe {
        MoveFileExW(
            PCWSTR(src_h.as_ptr()),
            PCWSTR(dst_h.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
        .map_err(|e| AppError::Config(format!("原子替换配置文件失败: {e}")))?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn atomic_replace_file(src: &Path, dst: &Path) -> AppResult<()> {
    fs::rename(src, dst)?;
    Ok(())
}

pub fn expand_env_path(raw: &str) -> PathBuf {
    let mut s = raw.to_string();
    for var in ["USERPROFILE", "APPDATA", "LOCALAPPDATA", "PROGRAMFILES", "TEMP"] {
        let needle = format!("%{var}%");
        let needle_lower = needle.to_ascii_lowercase();
        while let Some(pos) = s.to_ascii_lowercase().find(&needle_lower) {
            if let Ok(val) = std::env::var(var) {
                s.replace_range(pos..pos + needle.len(), &val);
            } else {
                break;
            }
        }
    }
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_toml() {
        let dir = std::env::temp_dir().join(format!("rhinelink-test-{}", uuid::Uuid::new_v4()));
        let cfg_file = dir.join("config.toml");

        let mut cfg = AppConfig::default();
        cfg.host.adapter_name = "NVIDIA GeForce RTX 3070".to_string();
        cfg.upsert_device(SavedDevice {
            name: "Home-3070".to_string(),
            ts_ip: "100.64.0.10".to_string(),
            mac: "AA:BB:CC:DD:EE:FF".to_string(),
            wol_relay: "nas".to_string(),
            last_profile: "game".to_string(),
            last_connected_at: None,
            manual: false,
        });

        save_config_at(&cfg_file, &cfg).expect("save config");
        let loaded = load_or_create_config_at(&cfg_file).expect("load config");
        assert_eq!(loaded.host.adapter_name, "NVIDIA GeForce RTX 3070");
        assert_eq!(loaded.devices.len(), 1);
        assert_eq!(loaded.profile.len(), 3);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn atomic_config_writes_backup_and_recovers_from_corruption() {
        let dir = std::env::temp_dir().join(format!("rhinelink-bak-{}", uuid::Uuid::new_v4()));
        let cfg_file = dir.join("config.toml");

        let mut v1 = AppConfig::default();
        v1.host.adapter_name = "NVIDIA GeForce RTX 3070".to_string();
        save_config_at(&cfg_file, &v1).unwrap();

        let mut v2 = v1.clone();
        v2.host.agent_port = 47200;
        save_config_at(&cfg_file, &v2).unwrap();

        // 确认 .bak 已保留上一份配置
        assert!(dir.join("config.toml.bak").is_file());

        // 模拟写入中断导致主配置损坏截断
        fs::write(&cfg_file, "version = 1\n[host\nbroken_toml =").unwrap();

        let recovered = load_or_create_config_at(&cfg_file).expect("should recover from .bak");
        assert_eq!(recovered.host.adapter_name, "NVIDIA GeForce RTX 3070");

        // 模拟写入中断导致主配置出现非法 UTF-8 截断字节，同样必须从 .bak 恢复
        fs::write(&cfg_file, &[0xFF, 0xFE, 0x80, 0x99]).unwrap();
        let recovered_utf8 =
            load_or_create_config_at(&cfg_file).expect("should recover from invalid UTF-8 via .bak");
        assert_eq!(recovered_utf8.host.adapter_name, "NVIDIA GeForce RTX 3070");

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn upsert_device_keeps_most_recent_at_index_zero() {
        let mut cfg = AppConfig::default();
        cfg.upsert_device(SavedDevice {
            name: "First".to_string(),
            ts_ip: "100.64.0.1".to_string(),
            mac: String::new(),
            wol_relay: String::new(),
            last_profile: "office".to_string(),
            last_connected_at: None,
            manual: false,
        });
        cfg.upsert_device(SavedDevice {
            name: "Second".to_string(),
            ts_ip: "100.64.0.2".to_string(),
            mac: String::new(),
            wol_relay: String::new(),
            last_profile: "game".to_string(),
            last_connected_at: None,
            manual: false,
        });
        assert_eq!(cfg.devices[0].name, "Second");
        cfg.upsert_device(SavedDevice {
            name: "First-Updated".to_string(),
            ts_ip: "100.64.0.1".to_string(),
            mac: String::new(),
            wol_relay: String::new(),
            last_profile: "office".to_string(),
            last_connected_at: None,
            manual: false,
        });
        assert_eq!(cfg.devices.len(), 2);
        assert_eq!(cfg.devices[0].name, "First-Updated");
    }

    #[test]
    fn migrates_v1_broken_easytier_defaults_while_preserving_custom_self_hosted() {
        let dir = std::env::temp_dir().join(format!("rhinelink-mig-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();

        // 1) 旧 v1 默认配置（private_mode=true + 失效的 public.easytier.top）应自动迁移修复
        let v1_default_path = dir.join("v1_default.toml");
        fs::write(
            &v1_default_path,
            r#"
version = 1
network_mode = "easytier"

[easytier]
enabled = true
network_name = "bogu"
public_nodes = ["tcp://public.easytier.top:11010"]
private_mode = true
"#,
        )
        .unwrap();
        let migrated = load_or_create_config_at(&v1_default_path).unwrap();
        assert_eq!(migrated.version, 2);
        assert!(!migrated.easytier.private_mode);
        assert_eq!(
            migrated.easytier.public_nodes,
            crate::easytier::default_public_nodes()
        );
        assert_eq!(migrated.easytier.network_name, "bogu");

        // 2) 用户自建私有中继节点应完整保留，不被覆盖
        let v1_custom_path = dir.join("v1_custom.toml");
        fs::write(
            &v1_custom_path,
            r#"
version = 1
network_mode = "easytier"

[easytier]
enabled = true
network_name = "mycorp"
public_nodes = ["tcp://198.51.100.10:11010"]
private_mode = true
"#,
        )
        .unwrap();
        let custom = load_or_create_config_at(&v1_custom_path).unwrap();
        assert_eq!(custom.version, 2);
        assert!(custom.easytier.private_mode);
        assert_eq!(
            custom.easytier.public_nodes,
            vec!["tcp://198.51.100.10:11010".to_string()]
        );

        let _ = fs::remove_dir_all(dir);
    }
}
