use crate::config::ToolPathsConfig;
use crate::error::{AppError, AppResult};
use crate::runtime::{
    find_bundled_executable, find_managed_executable, strip_verbatim_prefix, RuntimeComponent,
};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PathSource {
    Configured,
    ManagedRuntime,
    BundledRuntime,
    Registry,
    DefaultPath,
    PathEnv,
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    pub found: bool,
    pub managed: bool,
    pub path: Option<String>,
    pub source: PathSource,
    pub winget_id: String,
    pub download_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedTools {
    pub easytier: ToolInfo,
    pub tailscale: ToolInfo,
    pub sunshine: ToolInfo,
    pub moonlight: ToolInfo,
}

impl DetectedTools {
    pub fn all_found(&self) -> bool {
        (self.easytier.found || self.tailscale.found) && self.sunshine.found && self.moonlight.found
    }

    pub fn all_found_for_mode(&self, mode: crate::config::NetworkMode) -> bool {
        let net_ok = match mode {
            crate::config::NetworkMode::Easytier => self.easytier.found,
            crate::config::NetworkMode::Tailscale => self.tailscale.found,
            crate::config::NetworkMode::Direct => true,
        };
        net_ok && self.sunshine.found && self.moonlight.found
    }
}

/// 根据 `easytier-core.exe` 所在目录推导同级 `easytier-cli.exe`
pub fn easytier_cli_for_core(core_exe: &Path) -> Option<PathBuf> {
    let dir = core_exe.parent()?;
    let cli = dir.join("easytier-cli.exe");
    if cli.is_file() {
        Some(strip_verbatim_prefix(cli))
    } else {
        None
    }
}

/// 标准化路径用于跨 verbatim (`\\?\C:\...`) 与大小写比较
pub fn normalize_path_for_cmp(p: &Path) -> String {
    let cleaned = strip_verbatim_prefix(p.to_path_buf());
    #[cfg(windows)]
    {
        cleaned.to_string_lossy().to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        cleaned.to_string_lossy().to_string()
    }
}

/// 校验用户手动配置的外部程序路径：空字符串允许（自动探测），非空必须为匹配预期可执行文件名的绝对普通文件
pub fn validate_configured_tool_path(raw: &str, expected_exe_name: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.contains('\0') {
        return Err(AppError::InvalidInput("程序路径包含非法空字符".to_string()));
    }
    let p = Path::new(trimmed);
    if !p.is_absolute() || p.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(AppError::InvalidInput(format!(
            "程序路径必须为绝对路径且不得包含 .. : {trimmed}"
        )));
    }
    let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if !fname.eq_ignore_ascii_case(expected_exe_name) {
        return Err(AppError::InvalidInput(format!(
            "程序路径文件名必须为 {expected_exe_name}（收到 {fname}）"
        )));
    }
    let meta = std::fs::symlink_metadata(p).map_err(|_| {
        AppError::InvalidInput(format!("配置的程序路径不存在: {trimmed}"))
    })?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(AppError::InvalidInput(format!(
            "程序路径必须指向普通可执行文件（拒绝符号链接）: {trimmed}"
        )));
    }
    Ok(strip_verbatim_prefix(p.to_path_buf())
        .to_string_lossy()
        .to_string())
}

/// 若本机已安装 Windows 系统服务 `SunshineService`，读取其服务注册表 ImagePath 并解析对应根目录下的 `sunshine.exe`，
/// 防止方案 B 内嵌便携版与系统服务版 Sunshine 产生配置/证书脑裂。
#[cfg(windows)]
pub fn query_sunshine_service_exe() -> Option<PathBuf> {
    use winreg::enums::*;
    use winreg::RegKey;

    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SYSTEM\CurrentControlSet\Services\SunshineService")
        .ok()?;
    let image_path: String = key.get_value("ImagePath").ok()?;
    let trimmed = image_path.trim();
    let exe_str = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        trimmed.split_whitespace().next().unwrap_or("")
    };
    let svc_path = Path::new(exe_str);
    // SunshineService ImagePath 通常指向 `<root>\tools\sunshinesvc.exe` 或 `<root>\sunshine.exe`
    if svc_path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.eq_ignore_ascii_case("sunshine.exe"))
        .unwrap_or(false)
        && svc_path.is_file()
    {
        return Some(strip_verbatim_prefix(svc_path.to_path_buf()));
    }
    let mut dir = svc_path.parent()?;
    for _ in 0..2 {
        let candidate = dir.join("sunshine.exe");
        if candidate.is_file() {
            return Some(strip_verbatim_prefix(candidate));
        }
        dir = dir.parent()?;
    }
    None
}

#[cfg(not(windows))]
pub fn query_sunshine_service_exe() -> Option<PathBuf> {
    None
}

pub fn detect_all_tools(configured: &ToolPathsConfig) -> DetectedTools {
    DetectedTools {
        easytier: detect_tool(
            "EasyTier",
            RuntimeComponent::EasyTier,
            &configured.easytier,
            &["EasyTier"],
            &[r"C:\Program Files\EasyTier\easytier-core.exe"],
            "easytier-core.exe",
            "",
            "https://github.com/EasyTier/EasyTier/releases",
        ),
        tailscale: detect_tool(
            "Tailscale",
            RuntimeComponent::Tailscale,
            &configured.tailscale,
            &["Tailscale"],
            &[
                r"C:\Program Files\Tailscale\tailscale.exe",
                r"C:\Program Files\Tailscale IPN\tailscale.exe",
                r"C:\Program Files (x86)\Tailscale\tailscale.exe",
            ],
            "tailscale.exe",
            "Tailscale.Tailscale",
            "https://tailscale.com/download/windows",
        ),
        sunshine: detect_tool(
            "Sunshine",
            RuntimeComponent::Sunshine,
            &configured.sunshine,
            &["Sunshine"],
            &[
                r"C:\Program Files\Sunshine\sunshine.exe",
                r"C:\Program Files (x86)\Sunshine\sunshine.exe",
            ],
            "sunshine.exe",
            "LizardByte.Sunshine",
            "https://github.com/SunshineStream/Sunshine/releases",
        ),
        moonlight: detect_tool(
            "Moonlight",
            RuntimeComponent::Moonlight,
            &configured.moonlight,
            &["Moonlight"],
            &[
                r"C:\Program Files\Moonlight Game Streaming\Moonlight.exe",
                r"C:\Program Files (x86)\Moonlight Game Streaming\Moonlight.exe",
            ],
            "Moonlight.exe",
            "MoonlightGameStreamingProject.Moonlight",
            "https://github.com/moonlight-stream/moonlight-qt/releases",
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn detect_tool(
    name: &str,
    component: RuntimeComponent,
    configured: &str,
    reg_keywords: &[&str],
    defaults: &[&str],
    exe_name: &str,
    winget_id: &str,
    download_url: &str,
) -> ToolInfo {
    let managed_exe = find_managed_executable(component);
    let bundled_exe = find_bundled_executable(component);

    // 1. Sunshine 特殊防脑裂策略：若系统已安装 SunshineService 服务版，优先绑定到系统服务版实例，
    //    避免 47990 端口由系统服务监听而 RhineLink 却去读写内嵌便携版目录造成 TLS 证书与配置不匹配。
    if matches!(component, RuntimeComponent::Sunshine) {
        if let Some(svc_exe) = query_sunshine_service_exe() {
            return ToolInfo {
                name: name.to_string(),
                found: true,
                managed: false,
                path: Some(svc_exe.to_string_lossy().to_string()),
                source: PathSource::Registry,
                winget_id: winget_id.to_string(),
                download_url: download_url.to_string(),
            };
        }
    }

    // 2. 用户手动配置路径（校验文件名匹配后才采纳，防止配置注入执行任意程序）
    if !configured.trim().is_empty() {
        if let Ok(valid_path) = validate_configured_tool_path(configured, exe_name) {
            let cmp_cfg = normalize_path_for_cmp(Path::new(&valid_path));
            let is_managed = managed_exe
                .as_ref()
                .map(|m| normalize_path_for_cmp(m) == cmp_cfg)
                .unwrap_or(false);
            let is_bundled = bundled_exe
                .as_ref()
                .map(|b| normalize_path_for_cmp(b) == cmp_cfg)
                .unwrap_or(false);
            return ToolInfo {
                name: name.to_string(),
                found: true,
                managed: is_managed || is_bundled,
                path: Some(valid_path),
                source: if is_managed {
                    PathSource::ManagedRuntime
                } else if is_bundled {
                    PathSource::BundledRuntime
                } else {
                    PathSource::Configured
                },
                winget_id: winget_id.to_string(),
                download_url: download_url.to_string(),
            };
        }
    }

    // 3. RhineLink 在线升级托管目录 (%LOCALAPPDATA%\RhineLink\runtime\)
    if let Some(found) = managed_exe {
        return ToolInfo {
            name: name.to_string(),
            found: true,
            managed: true,
            path: Some(found.to_string_lossy().to_string()),
            source: PathSource::ManagedRuntime,
            winget_id: winget_id.to_string(),
            download_url: download_url.to_string(),
        };
    }

    // 4. All-in-One 离线安装包内嵌目录 (<exe_dir>\bundled-runtime\)
    if let Some(found) = bundled_exe {
        return ToolInfo {
            name: name.to_string(),
            found: true,
            managed: true,
            path: Some(found.to_string_lossy().to_string()),
            source: PathSource::BundledRuntime,
            winget_id: winget_id.to_string(),
            download_url: download_url.to_string(),
        };
    }

    // 5. 注册表卸载项
    if let Some(found) = search_registry_uninstall(reg_keywords, exe_name) {
        return ToolInfo {
            name: name.to_string(),
            found: true,
            managed: false,
            path: Some(found.to_string_lossy().to_string()),
            source: PathSource::Registry,
            winget_id: winget_id.to_string(),
            download_url: download_url.to_string(),
        };
    }

    // 6. 常见默认路径
    for candidate in defaults {
        if Path::new(candidate).is_file() {
            return ToolInfo {
                name: name.to_string(),
                found: true,
                managed: false,
                path: Some((*candidate).to_string()),
                source: PathSource::DefaultPath,
                winget_id: winget_id.to_string(),
                download_url: download_url.to_string(),
            };
        }
    }

    // 7. PATH 环境变量
    if let Some(found) = search_in_path(exe_name) {
        return ToolInfo {
            name: name.to_string(),
            found: true,
            managed: false,
            path: Some(found.to_string_lossy().to_string()),
            source: PathSource::PathEnv,
            winget_id: winget_id.to_string(),
            download_url: download_url.to_string(),
        };
    }

    ToolInfo {
        name: name.to_string(),
        found: false,
        managed: false,
        path: None,
        source: PathSource::Missing,
        winget_id: winget_id.to_string(),
        download_url: download_url.to_string(),
    }
}

fn search_in_path(exe_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(windows)]
fn search_registry_uninstall(keywords: &[&str], exe_name: &str) -> Option<PathBuf> {
    use winreg::enums::*;
    use winreg::RegKey;

    let roots = [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ];

    for (hive, subkey_path) in roots {
        let Ok(root) = RegKey::predef(hive).open_subkey(subkey_path) else {
            continue;
        };
        for name in root.enum_keys().flatten() {
            let Ok(entry) = root.open_subkey(&name) else {
                continue;
            };
            let display_name: String = entry.get_value("DisplayName").unwrap_or_default();
            if !keywords
                .iter()
                .any(|kw| display_name.to_lowercase().contains(&kw.to_lowercase()))
            {
                continue;
            }
            if let Ok(loc) = entry.get_value::<String, _>("InstallLocation") {
                let candidate = Path::new(loc.trim_matches('"')).join(exe_name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
            if let Ok(icon) = entry.get_value::<String, _>("DisplayIcon") {
                let cleaned = icon
                    .split(',')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches('"');
                let p = Path::new(cleaned);
                if p.is_file()
                    && p.file_name()
                        .and_then(|f| f.to_str())
                        .map(|f| f.eq_ignore_ascii_case(exe_name))
                        .unwrap_or(false)
                {
                    return Some(p.to_path_buf());
                }
                if let Some(parent) = p.parent() {
                    let candidate = parent.join(exe_name);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    None
}

#[cfg(not(windows))]
fn search_registry_uninstall(_keywords: &[&str], _exe_name: &str) -> Option<PathBuf> {
    None
}

pub fn sunshine_config_dir(sunshine_exe: &Path) -> PathBuf {
    sunshine_exe
        .parent()
        .map(|p| p.join("config"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\Sunshine\config"))
}

pub fn sunshine_dxgi_info_exe(sunshine_exe: &Path) -> PathBuf {
    sunshine_exe
        .parent()
        .map(|p| p.join("tools").join("dxgi-info.exe"))
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\Sunshine\tools\dxgi-info.exe"))
}
