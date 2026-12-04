use crate::config::ToolPathsConfig;
use crate::runtime::{find_bundled_executable, find_managed_executable, RuntimeComponent};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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
    pub tailscale: ToolInfo,
    pub sunshine: ToolInfo,
    pub moonlight: ToolInfo,
}

impl DetectedTools {
    pub fn all_found(&self) -> bool {
        self.tailscale.found && self.sunshine.found && self.moonlight.found
    }
}

pub fn detect_all_tools(configured: &ToolPathsConfig) -> DetectedTools {
    DetectedTools {
        tailscale: detect_tool(
            "Tailscale",
            RuntimeComponent::Tailscale,
            &configured.tailscale,
            &["Tailscale"],
            &[
                r"C:\Program Files\Tailscale\tailscale.exe",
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

    // 1. 用户手动配置路径（如果指向托管或内嵌离线目录则同时标为 managed）
    if !configured.trim().is_empty() && Path::new(configured).is_file() {
        let is_managed = managed_exe
            .as_ref()
            .map(|m| m == Path::new(configured))
            .unwrap_or(false);
        let is_bundled = bundled_exe
            .as_ref()
            .map(|b| b == Path::new(configured))
            .unwrap_or(false);
        return ToolInfo {
            name: name.to_string(),
            found: true,
            managed: is_managed || is_bundled,
            path: Some(configured.to_string()),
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

    // 2. RhineLink 在线升级托管目录 (%LOCALAPPDATA%\RhineLink\runtime\)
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

    // 3. All-in-One 离线安装包内嵌目录 (<exe_dir>\bundled-runtime\)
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

    // 3. 注册表卸载项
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

    // 4. 常见默认路径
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

    // 5. PATH 环境变量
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
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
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
