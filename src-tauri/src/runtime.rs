use crate::error::{AppError, AppResult};
use chrono::Utc;
use directories::BaseDirs;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024; // 256 MiB 下载上限（兼容最新 Tailscale MSI）
const MAX_EXTRACTED_BYTES: u64 = 600 * 1024 * 1024; // 600 MiB 解压防炸弹上限
const MAX_EXTRACTED_FILES: usize = 5000;
const USER_AGENT: &str = "RhineLink-RuntimeManager/0.1";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeComponent {
    Moonlight,
    Sunshine,
    SunshineMsi,
    EasyTier,
    Tailscale,
}

impl RuntimeComponent {
    pub fn as_str(&self) -> &'static str {
        match self {
            RuntimeComponent::Moonlight => "moonlight",
            RuntimeComponent::Sunshine => "sunshine",
            RuntimeComponent::SunshineMsi => "sunshine_msi",
            RuntimeComponent::EasyTier => "easytier",
            RuntimeComponent::Tailscale => "tailscale",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            RuntimeComponent::Moonlight => "Moonlight 便携客户端",
            RuntimeComponent::Sunshine => "Sunshine 便携被控端",
            RuntimeComponent::SunshineMsi => "Sunshine 系统服务版 (含手柄驱动)",
            RuntimeComponent::EasyTier => "EasyTier 绿色免装 P2P 组网",
            RuntimeComponent::Tailscale => "Tailscale 组网客户端",
        }
    }

    fn lock_bucket(&self) -> &'static str {
        match self {
            RuntimeComponent::Moonlight => "moonlight",
            RuntimeComponent::Sunshine | RuntimeComponent::SunshineMsi => "sunshine",
            RuntimeComponent::EasyTier => "easytier",
            RuntimeComponent::Tailscale => "tailscale",
        }
    }
}

fn component_install_lock(component: RuntimeComponent) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<&'static str, Arc<tokio::sync::Mutex<()>>>>> =
        OnceLock::new();
    let registry = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = registry.lock().unwrap();
    map.entry(component.lock_bucket())
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedReceipt {
    pub component: String,
    pub version: String,
    pub asset_name: String,
    pub sha256: String,
    pub executable_rel: String,
    pub installed_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseAssetSpec {
    pub component: RuntimeComponent,
    pub version: String,
    pub asset_name: String,
    pub download_url: String,
    pub size_bytes: Option<u64>,
    pub expected_sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeComponentStatus {
    pub component: RuntimeComponent,
    pub display_name: String,
    pub managed_installed: bool,
    pub managed_version: Option<String>,
    pub managed_exe_path: Option<String>,
    pub bundled_installed: bool,
    pub bundled_version: Option<String>,
    pub latest_version: Option<String>,
    pub latest_size_bytes: Option<u64>,
    pub update_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeDownloadProgress {
    pub component: String,
    /// "resolving" | "downloading" | "verifying" | "extracting" | "installing" | "done" | "error"
    pub stage: String,
    pub version: Option<String>,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub percent: f32,
    pub message: String,
}

/// 托管运行环境根目录：`%LOCALAPPDATA%\RhineLink\runtime`
pub fn runtime_root_dir() -> PathBuf {
    if let Some(base) = BaseDirs::new() {
        base.data_local_dir().join("RhineLink").join("runtime")
    } else {
        PathBuf::from(".rhinelink-runtime")
    }
}

pub fn managed_component_dir(component: RuntimeComponent) -> PathBuf {
    match component {
        RuntimeComponent::Moonlight => runtime_root_dir().join("moonlight"),
        RuntimeComponent::Sunshine | RuntimeComponent::SunshineMsi => {
            runtime_root_dir().join("sunshine")
        }
        RuntimeComponent::EasyTier => runtime_root_dir().join("easytier"),
        RuntimeComponent::Tailscale => runtime_root_dir().join("tailscale"),
    }
}

/// All-in-One 离线安装包内嵌的运行环境目录：`<exe_dir>\bundled-runtime`
pub fn bundled_runtime_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    for candidate in [
        exe_dir.join("bundled-runtime"),
        exe_dir.join("resources").join("bundled-runtime"),
    ] {
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

pub fn bundled_component_dir(component: RuntimeComponent) -> Option<PathBuf> {
    let root = bundled_runtime_dir()?;
    let sub = match component {
        RuntimeComponent::Moonlight => root.join("moonlight"),
        RuntimeComponent::Sunshine | RuntimeComponent::SunshineMsi => root.join("sunshine"),
        RuntimeComponent::EasyTier => root.join("easytier"),
        RuntimeComponent::Tailscale => root.join("installers"),
    };
    if sub.is_dir() { Some(sub) } else { None }
}

/// 剥离 Windows `fs::canonicalize()` 产生的 `\\?\C:\...` verbatim 前缀（标准路径 < 260 字符时），
/// 防止 msiexec Error 1619、Rust Path::starts_with 前缀不匹配以及 UI 显示丑陋路径。
pub fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            if !rest.starts_with("UNC\\") && rest.len() < 260 {
                return PathBuf::from(rest);
            }
        }
    }
    path
}

fn strip_utf8_bom(raw: &str) -> &str {
    raw.trim_start_matches('\u{feff}')
}

pub fn find_bundled_executable_in(bundle_root: &Path, component: RuntimeComponent) -> Option<PathBuf> {
    let dir = match component {
        RuntimeComponent::Moonlight => bundle_root.join("moonlight"),
        RuntimeComponent::Sunshine | RuntimeComponent::SunshineMsi => bundle_root.join("sunshine"),
        RuntimeComponent::EasyTier => bundle_root.join("easytier"),
        RuntimeComponent::Tailscale => return None,
    };
    if !dir.is_dir() {
        return None;
    }
    if let Ok(raw) = fs::read_to_string(dir.join("managed.json")) {
        if let Ok(receipt) = serde_json::from_str::<ManagedReceipt>(strip_utf8_bom(&raw)) {
            if let Some(confined) = resolve_confined_executable(&dir, &receipt.executable_rel) {
                return Some(confined);
            }
        }
    }
    let exe_names: &[&str] = match component {
        RuntimeComponent::Moonlight => &["Moonlight.exe"],
        RuntimeComponent::EasyTier => &["easytier-core.exe"],
        _ => &["sunshine.exe", "Sunshine.exe"],
    };
    find_exe_recursive(&dir, exe_names, 2)
}

pub fn find_bundled_executable(component: RuntimeComponent) -> Option<PathBuf> {
    let root = bundled_runtime_dir()?;
    find_bundled_executable_in(&root, component)
}

pub fn read_bundled_receipt(component: RuntimeComponent) -> Option<ManagedReceipt> {
    if matches!(component, RuntimeComponent::Tailscale) {
        let root = bundled_runtime_dir()?;
        let (msi_path, version, sha256) = find_verified_bundled_tailscale_msi(&root)?;
        return Some(ManagedReceipt {
            component: "tailscale".to_string(),
            version,
            asset_name: msi_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("tailscale-setup-amd64.msi")
                .to_string(),
            sha256,
            executable_rel: String::new(),
            installed_at: String::new(),
        });
    }
    let dir = bundled_component_dir(component)?;
    let raw = fs::read_to_string(dir.join("managed.json")).ok()?;
    serde_json::from_str(strip_utf8_bom(&raw)).ok()
}

/// 查找并校验离线内嵌的 Tailscale MSI（严格按 BUNDLE_MANIFEST.json 中的 SHA-256 核验，自动剥离 UTF-8 BOM）
pub fn find_verified_bundled_tailscale_msi(
    bundle_root: &Path,
) -> Option<(PathBuf, String, String)> {
    let manifest_raw = fs::read_to_string(bundle_root.join("BUNDLE_MANIFEST.json")).ok()?;
    let manifest: serde_json::Value = serde_json::from_str(strip_utf8_bom(&manifest_raw)).ok()?;
    let rel = manifest.pointer("/tailscale/bundled_rel")?.as_str()?;
    let expected_sha = manifest.pointer("/tailscale/sha256")?.as_str()?;
    let version = manifest
        .pointer("/tailscale/version")
        .and_then(|v| v.as_str())
        .unwrap_or("bundled")
        .to_string();

    let msi_path = resolve_confined_executable(bundle_root, rel)?;
    if !msi_path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|n| n.to_ascii_lowercase().ends_with(".msi"))
        .unwrap_or(false)
    {
        return None;
    }

    // 校验离线 MSI 的实际 SHA-256 与清单一致（Fail-Closed）
    let mut f = File::open(&msi_path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = io::Read::read(&mut f, &mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual_sha = hex::encode(hasher.finalize());
    if !actual_sha.eq_ignore_ascii_case(expected_sha) {
        tracing::warn!("离线内嵌 Tailscale MSI SHA-256 不匹配，已拒绝使用");
        return None;
    }

    Some((msi_path, version, actual_sha))
}

/// 仅读取 `%LOCALAPPDATA%\RhineLink\runtime` 托管目录中的回执，不与内嵌离线包混淆
pub fn read_managed_receipt_only(component: RuntimeComponent) -> Option<ManagedReceipt> {
    let p = managed_component_dir(component).join("managed.json");
    let raw = fs::read_to_string(p).ok()?;
    serde_json::from_str(strip_utf8_bom(&raw)).ok()
}

pub fn read_managed_receipt(component: RuntimeComponent) -> Option<ManagedReceipt> {
    read_managed_receipt_only(component).or_else(|| read_bundled_receipt(component))
}

/// 校验回执中的 `executable_rel` 严格位于托管目录之内（拒绝绝对路径、`..` 与越界符号链接）
pub fn resolve_confined_executable(root_dir: &Path, executable_rel: &str) -> Option<PathBuf> {
    let rel_path = Path::new(executable_rel);
    if executable_rel.trim().is_empty() || rel_path.is_absolute() {
        return None;
    }
    if rel_path
        .components()
        .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_) | Component::RootDir))
    {
        return None;
    }
    let canon_root = fs::canonicalize(root_dir).ok()?;
    let canon_candidate = fs::canonicalize(root_dir.join(rel_path)).ok()?;
    if !canon_candidate.is_file() || !canon_candidate.starts_with(&canon_root) {
        return None;
    }
    Some(strip_verbatim_prefix(canon_candidate))
}

pub fn find_managed_executable(component: RuntimeComponent) -> Option<PathBuf> {
    let dir = managed_component_dir(component);
    if !dir.is_dir() {
        return None;
    }
    if let Some(receipt) = read_managed_receipt_only(component) {
        if let Some(confined) = resolve_confined_executable(&dir, &receipt.executable_rel) {
            return Some(confined);
        }
        tracing::warn!(
            "忽略越界或无效的托管回执路径 ({:?}): {}",
            component,
            receipt.executable_rel
        );
    }
    let exe_names: &[&str] = match component {
        RuntimeComponent::Moonlight => &["Moonlight.exe"],
        RuntimeComponent::Sunshine | RuntimeComponent::SunshineMsi => {
            &["sunshine.exe", "Sunshine.exe"]
        }
        RuntimeComponent::EasyTier => &["easytier-core.exe"],
        RuntimeComponent::Tailscale => &["tailscale.exe"],
    };
    find_exe_recursive(&dir, exe_names, 2)
}

fn find_exe_recursive(dir: &Path, names: &[&str], max_depth: usize) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                if names.iter().any(|n| fname.eq_ignore_ascii_case(n)) {
                    return Some(p);
                }
            }
        } else if p.is_dir() && max_depth > 0 {
            subdirs.push(p);
        }
    }
    for sub in subdirs {
        if let Some(found) = find_exe_recursive(&sub, names, max_depth - 1) {
            return Some(found);
        }
    }
    None
}

/// 清理上次升级中断遗留的 `.stage-*`、`.old-*`、`.keep-cfg-*` 临时目录
pub fn cleanup_stale_runtime_temp_dirs(root: &Path) -> usize {
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with(".stage-")
            || name.starts_with(".old-")
            || name.starts_with(".keep-cfg-")
        {
            if fs::remove_dir_all(&p).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// 校验并应用可选的 GitHub 下载加速镜像前缀（仅允许 HTTPS 前缀，SHA-256 仍严格按官方 API 校验）
pub fn apply_github_mirror(official_url: &str, mirror_prefix: Option<&str>) -> AppResult<String> {
    if !official_url.starts_with("https://") {
        return Err(AppError::InvalidInput("仅允许 HTTPS 下载地址".to_string()));
    }
    let Some(raw) = mirror_prefix.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(official_url.to_string());
    };
    if !official_url.starts_with("https://github.com/") {
        return Ok(official_url.to_string());
    }
    if !raw.starts_with("https://") || raw.contains(char::is_whitespace) {
        return Err(AppError::InvalidInput(
            "GitHub 加速镜像前缀必须以 https:// 开头且不含空格".to_string(),
        ));
    }
    let prefix = if raw.ends_with('/') {
        raw.to_string()
    } else {
        format!("{raw}/")
    };
    Ok(format!("{prefix}{official_url}"))
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    size: u64,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

fn parse_sha256_digest(digest: Option<&str>) -> Option<String> {
    let raw = digest?.trim();
    let hex_part = raw.strip_prefix("sha256:").unwrap_or(raw).trim();
    if hex_part.len() == 64 && hex_part.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex_part.to_ascii_lowercase())
    } else {
        None
    }
}

pub fn parse_easytier_release_json(json_str: &str) -> AppResult<ReleaseAssetSpec> {
    let rel: GhRelease = serde_json::from_str(json_str)
        .map_err(|e| AppError::Other(format!("解析 EasyTier Release JSON 失败: {e}")))?;
    let asset = rel
        .assets
        .into_iter()
        .find(|a| {
            let l = a.name.to_ascii_lowercase();
            l.contains("windows") && l.contains("x86_64") && l.ends_with(".zip") && !l.contains("gui")
        })
        .ok_or_else(|| {
            AppError::NotFound("未在 EasyTier 最新版本中找到 windows-x86_64 便携 ZIP".to_string())
        })?;

    Ok(ReleaseAssetSpec {
        component: RuntimeComponent::EasyTier,
        version: rel.tag_name,
        asset_name: asset.name,
        download_url: asset.browser_download_url,
        size_bytes: Some(asset.size),
        expected_sha256: parse_sha256_digest(asset.digest.as_deref()),
    })
}

pub fn parse_moonlight_release_json(json_str: &str) -> AppResult<ReleaseAssetSpec> {
    let rel: GhRelease = serde_json::from_str(json_str)
        .map_err(|e| AppError::Other(format!("解析 Moonlight Release JSON 失败: {e}")))?;
    let asset = rel
        .assets
        .into_iter()
        .find(|a| {
            let l = a.name.to_ascii_lowercase();
            l.contains("portable") && l.contains("x64") && l.ends_with(".zip")
        })
        .ok_or_else(|| AppError::NotFound("未在 Moonlight 最新版本中找到 x64 便携 ZIP".to_string()))?;

    Ok(ReleaseAssetSpec {
        component: RuntimeComponent::Moonlight,
        version: rel.tag_name,
        asset_name: asset.name,
        download_url: asset.browser_download_url,
        size_bytes: Some(asset.size),
        expected_sha256: parse_sha256_digest(asset.digest.as_deref()),
    })
}

pub fn parse_sunshine_release_json(json_str: &str, msi: bool) -> AppResult<ReleaseAssetSpec> {
    let rel: GhRelease = serde_json::from_str(json_str)
        .map_err(|e| AppError::Other(format!("解析 Sunshine Release JSON 失败: {e}")))?;
    let asset = rel
        .assets
        .into_iter()
        .find(|a| {
            let l = a.name.to_ascii_lowercase();
            if msi {
                // 仅匹配真正的 .msi 安装包，禁止误选 .exe 交给 msiexec
                l.contains("windows") && l.contains("amd64") && l.ends_with(".msi")
            } else {
                (l.contains("windows") && l.contains("amd64") && l.ends_with(".zip") && !l.contains("debug"))
                    || (l.contains("portable") && l.ends_with(".zip"))
            }
        })
        .ok_or_else(|| {
            AppError::NotFound(if msi {
                "未在 Sunshine 最新版本中找到 Windows AMD64 .msi 安装包".to_string()
            } else {
                "未在 Sunshine 最新版本中找到适配的 Windows x64 便携 ZIP".to_string()
            })
        })?;

    Ok(ReleaseAssetSpec {
        component: if msi {
            RuntimeComponent::SunshineMsi
        } else {
            RuntimeComponent::Sunshine
        },
        version: rel.tag_name,
        asset_name: asset.name,
        download_url: asset.browser_download_url,
        size_bytes: Some(asset.size),
        expected_sha256: parse_sha256_digest(asset.digest.as_deref()),
    })
}

#[derive(Debug, Deserialize)]
struct TsStableManifest {
    #[serde(rename = "MSIsVersion", default)]
    msis_version: String,
    #[serde(rename = "Version", default)]
    version: String,
    #[serde(rename = "MSIs", default)]
    msis: TsMsiMap,
}

#[derive(Debug, Default, Deserialize)]
struct TsMsiMap {
    #[serde(default)]
    amd64: String,
}

pub fn parse_tailscale_manifest_json(
    json_str: &str,
    expected_sha256: Option<String>,
) -> AppResult<ReleaseAssetSpec> {
    let manifest: TsStableManifest = serde_json::from_str(json_str)
        .map_err(|e| AppError::Other(format!("解析 Tailscale 稳定版清单失败: {e}")))?;
    let filename = manifest.msis.amd64.trim().to_string();
    if filename.is_empty() || !filename.to_ascii_lowercase().ends_with(".msi") {
        return Err(AppError::NotFound("Tailscale 清单缺少有效的 amd64 .msi".to_string()));
    }
    let version = if !manifest.msis_version.is_empty() {
        manifest.msis_version
    } else {
        manifest.version
    };
    Ok(ReleaseAssetSpec {
        component: RuntimeComponent::Tailscale,
        version: format!("v{version}"),
        asset_name: filename.clone(),
        download_url: format!("https://pkgs.tailscale.com/stable/{filename}"),
        size_bytes: None,
        expected_sha256,
    })
}

/// 强制校验：所有可执行运行时组件在下载/安装前必须具备有效的官方 64 位 SHA-256 摘要（Fail-Closed）
pub fn require_expected_sha256(spec: &ReleaseAssetSpec) -> AppResult<&str> {
    let sha = spec
        .expected_sha256
        .as_deref()
        .ok_or_else(|| {
            AppError::Auth(format!(
                "官方发布 {} ({}) 缺少 SHA-256 校验摘要，为确保安全拒绝下载与安装",
                spec.asset_name, spec.version
            ))
        })?;
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(AppError::Auth(format!(
            "官方发布 {} 的 SHA-256 摘要格式无效，拒绝安装",
            spec.asset_name
        )));
    }
    Ok(sha)
}

/// 强制核验下载结果与声明大小、Content-Length 及官方 SHA-256 完全一致
pub fn verify_downloaded_artifact(
    spec: &ReleaseAssetSpec,
    content_length: Option<u64>,
    downloaded_bytes: u64,
    actual_sha256: &str,
) -> AppResult<()> {
    let expected_sha = require_expected_sha256(spec)?;
    if let Some(expected_size) = spec.size_bytes {
        if let Some(cl) = content_length {
            if cl != expected_size {
                return Err(AppError::Auth(format!(
                    "安装包 {} 的 Content-Length ({cl}) 与官方声明大小 ({expected_size}) 不一致",
                    spec.asset_name
                )));
            }
        }
        if downloaded_bytes != expected_size {
            return Err(AppError::Auth(format!(
                "安装包 {} 实际下载大小 ({downloaded_bytes}) 与官方声明 ({expected_size}) 不一致",
                spec.asset_name
            )));
        }
    } else if let Some(cl) = content_length {
        if downloaded_bytes != cl {
            return Err(AppError::Auth(format!(
                "安装包 {} 下载不完整（已下载 {downloaded_bytes} / 期望 {cl}）",
                spec.asset_name
            )));
        }
    }

    if !actual_sha256.eq_ignore_ascii_case(expected_sha) {
        return Err(AppError::Auth(format!(
            "安装包 {} SHA-256 校验失败（文件可能已损坏或被镜像篡改）！期望 {expected_sha}，实际 {actual_sha256}",
            spec.asset_name
        )));
    }
    Ok(())
}

fn build_http_client() -> AppResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(AppError::Http)
}

pub async fn resolve_latest_release(
    component: RuntimeComponent,
    require_digest: bool,
) -> AppResult<ReleaseAssetSpec> {
    let http = build_http_client()?;
    let spec = match component {
        RuntimeComponent::Moonlight => {
            let resp = http
                .get("https://api.github.com/repos/moonlight-stream/moonlight-qt/releases/latest")
                .header("Accept", "application/vnd.github+json")
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(AppError::Other(format!(
                    "查询 Moonlight 最新版本失败: HTTP {}",
                    resp.status()
                )));
            }
            parse_moonlight_release_json(&resp.text().await?)?
        }
        RuntimeComponent::Sunshine | RuntimeComponent::SunshineMsi => {
            let resp = http
                .get("https://api.github.com/repos/SunshineStream/Sunshine/releases/latest")
                .header("Accept", "application/vnd.github+json")
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(AppError::Other(format!(
                    "查询 Sunshine 最新版本失败: HTTP {}",
                    resp.status()
                )));
            }
            parse_sunshine_release_json(
                &resp.text().await?,
                matches!(component, RuntimeComponent::SunshineMsi),
            )?
        }
        RuntimeComponent::EasyTier => {
            let resp = http
                .get("https://api.github.com/repos/EasyTier/EasyTier/releases/latest")
                .header("Accept", "application/vnd.github+json")
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(AppError::Other(format!(
                    "查询 EasyTier 最新版本失败: HTTP {}",
                    resp.status()
                )));
            }
            parse_easytier_release_json(&resp.text().await?)?
        }
        RuntimeComponent::Tailscale => {
            let resp = http
                .get("https://pkgs.tailscale.com/stable/?mode=json")
                .send()
                .await?;
            if !resp.status().is_success() {
                return Err(AppError::Other(format!(
                    "查询 Tailscale 最新版本失败: HTTP {}",
                    resp.status()
                )));
            }
            let manifest_text = resp.text().await?;
            let preliminary = parse_tailscale_manifest_json(&manifest_text, None)?;
            let sha_url = format!("{}.sha256", preliminary.download_url);
            let sha_resp = http.get(&sha_url).send().await;
            let sha = match sha_resp {
                Ok(r) if r.status().is_success() => {
                    let body = r.text().await.unwrap_or_default();
                    let first_tok = body.split_whitespace().next();
                    parse_sha256_digest(first_tok)
                }
                _ => None,
            };
            if require_digest && sha.is_none() {
                return Err(AppError::Auth(format!(
                    "无法获取或解析 Tailscale 官方校验文件 ({sha_url})，拒绝安装"
                )));
            }
            parse_tailscale_manifest_json(&manifest_text, sha)?
        }
    };

    if require_digest {
        require_expected_sha256(&spec)?;
    }
    Ok(spec)
}

/// 列出本地托管与内置离线状态，并可选向官方源检查最新版本
pub async fn list_runtime_statuses(check_remote: bool) -> Vec<RuntimeComponentStatus> {
    let components = [
        RuntimeComponent::EasyTier,
        RuntimeComponent::Moonlight,
        RuntimeComponent::Sunshine,
        RuntimeComponent::Tailscale,
    ];
    let mut out = Vec::with_capacity(components.len());

    for comp in components {
        let managed_exe = find_managed_executable(comp);
        let managed_receipt = if managed_exe.is_some() {
            read_managed_receipt_only(comp)
        } else {
            None
        };
        let bundled_exe = find_bundled_executable(comp);
        let bundled_receipt = read_bundled_receipt(comp);
        let bundled_installed = if matches!(comp, RuntimeComponent::Tailscale) {
            bundled_receipt.is_some()
        } else {
            bundled_exe.is_some()
        };
        let bundled_version = bundled_receipt.as_ref().map(|r| r.version.clone());

        let managed_installed = managed_exe.is_some();
        let managed_version = managed_receipt.as_ref().map(|r| r.version.clone());
        let active_version = managed_version.as_ref().or(bundled_version.as_ref());
        let display_exe = managed_exe.or(bundled_exe);

        let remote = if check_remote {
            resolve_latest_release(comp, false).await.ok()
        } else {
            None
        };

        let latest_version = remote.as_ref().map(|r| r.version.clone());
        let update_available = match (active_version, &latest_version) {
            (Some(cur), Some(lat)) => cur != lat,
            _ => false,
        };

        out.push(RuntimeComponentStatus {
            component: comp,
            display_name: comp.display_name().to_string(),
            managed_installed,
            managed_version,
            managed_exe_path: display_exe.map(|p| p.to_string_lossy().to_string()),
            bundled_installed,
            bundled_version,
            latest_version,
            latest_size_bytes: remote.and_then(|r| r.size_bytes),
            update_available,
        });
    }

    out
}

fn emit_progress(app: Option<&AppHandle>, p: RuntimeDownloadProgress) {
    if let Some(a) = app {
        let _ = a.emit("runtime://progress", &p);
    }
}

/// 流式下载文件、实时推送进度、强制要求并核对官方 SHA-256 与声明大小（Fail-Closed）
async fn download_and_verify(
    spec: &ReleaseAssetSpec,
    mirror_prefix: Option<&str>,
    dest_file: &Path,
    app: Option<&AppHandle>,
) -> AppResult<String> {
    // 发起下载前先 fail-closed 检查必须有合法 SHA-256
    require_expected_sha256(spec)?;

    let url = apply_github_mirror(&spec.download_url, mirror_prefix)?;
    let http = build_http_client()?;

    emit_progress(
        app,
        RuntimeDownloadProgress {
            component: spec.component.as_str().to_string(),
            stage: "downloading".to_string(),
            version: Some(spec.version.clone()),
            bytes_downloaded: 0,
            total_bytes: spec.size_bytes.unwrap_or(0),
            percent: 0.0,
            message: format!("正在下载 {} ({})...", spec.asset_name, spec.version),
        },
    );

    let resp = http.get(&url).send().await?;
    if !resp.status().is_success() {
        return Err(AppError::Other(format!(
            "下载 {} 失败: HTTP {}",
            spec.asset_name,
            resp.status()
        )));
    }

    let content_length = resp.content_length();
    if let (Some(expected_size), Some(cl)) = (spec.size_bytes, content_length) {
        if cl != expected_size {
            return Err(AppError::Auth(format!(
                "响应 Content-Length ({cl}) 与官方声明大小 ({expected_size}) 不匹配，已中止下载"
            )));
        }
    }

    let total_bytes = content_length.or(spec.size_bytes).unwrap_or(0);
    if total_bytes > MAX_ARCHIVE_BYTES {
        return Err(AppError::Transfer(format!(
            "安装包体积超出上限 ({} MB)",
            MAX_ARCHIVE_BYTES / (1024 * 1024)
        )));
    }

    if let Some(parent) = dest_file.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut file = File::create(dest_file)?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_emit_bytes: u64 = 0;
    let mut stream = resp.bytes_stream();

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res?;
        downloaded = downloaded
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| AppError::Transfer("下载计数溢出".to_string()))?;
        if downloaded > MAX_ARCHIVE_BYTES {
            drop(file);
            let _ = fs::remove_file(dest_file);
            return Err(AppError::Transfer("下载文件超出 200MB 安全上限，已中止".to_string()));
        }
        file.write_all(&chunk)?;
        hasher.update(&chunk);

        if downloaded - last_emit_bytes >= 256 * 1024
            || (total_bytes > 0 && downloaded >= total_bytes)
        {
            last_emit_bytes = downloaded;
            let pct = if total_bytes > 0 {
                (downloaded as f32 / total_bytes as f32) * 100.0
            } else {
                0.0
            };
            emit_progress(
                app,
                RuntimeDownloadProgress {
                    component: spec.component.as_str().to_string(),
                    stage: "downloading".to_string(),
                    version: Some(spec.version.clone()),
                    bytes_downloaded: downloaded,
                    total_bytes,
                    percent: pct.min(99.0),
                    message: format!(
                        "下载中 {:.1} / {:.1} MB",
                        downloaded as f64 / (1024.0 * 1024.0),
                        total_bytes as f64 / (1024.0 * 1024.0)
                    ),
                },
            );
        }
    }

    file.flush()?;
    file.sync_all()?;
    drop(file);

    let actual_sha = hex::encode(hasher.finalize());
    emit_progress(
        app,
        RuntimeDownloadProgress {
            component: spec.component.as_str().to_string(),
            stage: "verifying".to_string(),
            version: Some(spec.version.clone()),
            bytes_downloaded: downloaded,
            total_bytes: total_bytes.max(downloaded),
            percent: 99.0,
            message: "正在校验官方 SHA-256 指纹与文件大小...".to_string(),
        },
    );

    if let Err(e) = verify_downloaded_artifact(spec, content_length, downloaded, &actual_sha) {
        let _ = fs::remove_file(dest_file);
        return Err(e);
    }

    Ok(actual_sha)
}

/// 防 Zip-Slip 与防解压炸弹的安全 ZIP 解压；若归档内存在单一顶层包装目录则自动拍平
pub fn extract_zip_safely(zip_path: &Path, dest_dir: &Path) -> AppResult<()> {
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| AppError::Other(format!("打开 ZIP 压缩包失败: {e}")))?;

    if archive.len() > MAX_EXTRACTED_FILES {
        return Err(AppError::Transfer(format!(
            "ZIP 内文件数 ({}) 超出上限 ({MAX_EXTRACTED_FILES})",
            archive.len()
        )));
    }

    let mut single_root: Option<String> = None;
    let mut all_under_single_root = !archive.is_empty();
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| AppError::Other(format!("读取 ZIP 条目失败: {e}")))?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(AppError::Auth(format!(
                "ZIP 包含非法路径穿越条目: {}",
                entry.name()
            )));
        };
        let mut comps = rel.components();
        let first = comps
            .next()
            .and_then(|c| c.as_os_str().to_str())
            .map(|s| s.to_string());
        let has_more = comps.next().is_some();
        match (&single_root, first) {
            (None, Some(f)) if has_more || entry.is_dir() => single_root = Some(f),
            (Some(existing), Some(f)) if existing == &f => {}
            _ => {
                all_under_single_root = false;
                break;
            }
        }
    }
    let strip_prefix = if all_under_single_root {
        single_root
    } else {
        None
    };

    fs::create_dir_all(dest_dir)?;
    let mut total_written: u64 = 0;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| AppError::Other(format!("读取 ZIP 条目失败: {e}")))?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(AppError::Auth(format!(
                "ZIP 包含非法路径穿越条目: {}",
                entry.name()
            )));
        };

        let target_rel = if let Some(ref root) = strip_prefix {
            match rel.strip_prefix(root) {
                Ok(stripped) if !stripped.as_os_str().is_empty() => stripped.to_path_buf(),
                _ => continue,
            }
        } else {
            rel.to_path_buf()
        };

        let out_path = dest_dir.join(&target_rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create(&out_path)?;
            let mut buf = [0u8; 64 * 1024];
            loop {
                let n = io::Read::read(&mut entry, &mut buf)?;
                if n == 0 {
                    break;
                }
                total_written = total_written
                    .checked_add(n as u64)
                    .ok_or_else(|| AppError::Transfer("解压大小溢出".to_string()))?;
                if total_written > MAX_EXTRACTED_BYTES {
                    return Err(AppError::Transfer("ZIP 解压总大小超出 600MB 安全上限".to_string()));
                }
                out.write_all(&buf[..n])?;
            }
        }
    }

    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> AppResult<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// 原子切换托管目录（带失败回滚与配置保留）：
/// 1. 若旧目录存在 `config/`，先复制到新 stage 目录（不破坏旧目录）；
/// 2. 将旧目录 rename 至 `.old-<uuid>`；
/// 3. 将 stage 目录 rename 至目标目录；若失败立即把 `.old` 回滚到目标目录；
/// 4. 全部成功后再清理 `.old`。
pub fn atomic_swap_runtime_dir(
    stage_dir: &Path,
    target_dir: &Path,
    runtime_root: &Path,
    comp_key: &str,
) -> AppResult<()> {
    if let Some(parent) = target_dir.parent() {
        fs::create_dir_all(parent)?;
    }

    // 保留现有配置与便携数据目录（兼容 Sunshine `config/` 与 Moonlight `Moonlight Game Streaming Project/`），
    // 若首次从离线内置版升级到在线托管版，也会平滑迁移内嵌目录中的既有配置与配对证书。
    for subdir in ["config", "Moonlight Game Streaming Project"] {
        let src_existing = target_dir.join(subdir);
        let fallback_bundled = match comp_key {
            "sunshine" => bundled_component_dir(RuntimeComponent::Sunshine).map(|d| d.join(subdir)),
            "moonlight" => {
                bundled_component_dir(RuntimeComponent::Moonlight).map(|d| d.join(subdir))
            }
            _ => None,
        };
        let preserve_src = if src_existing.is_dir() {
            Some(src_existing)
        } else {
            fallback_bundled.filter(|p| p.is_dir())
        };
        if let Some(src) = preserve_src {
            let dst = stage_dir.join(subdir);
            if dst.exists() {
                let _ = fs::remove_dir_all(&dst);
            }
            copy_dir_recursive(&src, &dst)?;
        }
    }

    let backup_dir = runtime_root.join(format!(
        ".old-{comp_key}-{}",
        uuid::Uuid::new_v4().simple()
    ));

    let moved_old = if target_dir.exists() {
        fs::rename(target_dir, &backup_dir).map_err(|e| {
            AppError::Other(format!(
                "无法切换旧版本目录（请先关闭正在运行的 {} 程序）: {e}",
                comp_key
            ))
        })?;
        true
    } else {
        false
    };

    if let Err(e) = fs::rename(stage_dir, target_dir) {
        // 失败立即回滚旧目录
        if moved_old && backup_dir.exists() {
            let _ = fs::rename(&backup_dir, target_dir);
        }
        let _ = fs::remove_dir_all(stage_dir);
        return Err(AppError::Other(format!(
            "切换新版本目录失败，已自动回滚旧版本: {e}"
        )));
    }

    if moved_old {
        let _ = fs::remove_dir_all(&backup_dir);
    }

    Ok(())
}

/// 一键下载、校验并安装指定运行环境组件（带组件级安装互斥锁与 Fail-Closed SHA-256 校验）
pub async fn install_managed_component(
    component: RuntimeComponent,
    mirror_prefix: Option<&str>,
    app: Option<&AppHandle>,
) -> AppResult<ManagedReceipt> {
    let lock = component_install_lock(component);
    let _install_guard = lock.lock().await;

    let root = runtime_root_dir();
    cleanup_stale_runtime_temp_dirs(&root);

    let comp_key = component.as_str().to_string();

    // 方案 B 离线优先：若是 Tailscale 且安装包已内嵌通过 SHA-256 校验的离线 MSI，直接离线静默安装
    if matches!(component, RuntimeComponent::Tailscale) {
        if let Some(bundle_root) = bundled_runtime_dir() {
            if let Some((bundled_msi, version, sha256)) =
                find_verified_bundled_tailscale_msi(&bundle_root)
            {
                emit_progress(
                    app,
                    RuntimeDownloadProgress {
                        component: comp_key.clone(),
                        stage: "installing".to_string(),
                        version: Some(version.clone()),
                        bytes_downloaded: 1,
                        total_bytes: 1,
                        percent: 95.0,
                        message: "已通过离线安装包 SHA-256 校验，正在启动内嵌 Tailscale MSI（请确认 UAC）..."
                            .to_string(),
                    },
                );
                let msi_arg = strip_verbatim_prefix(bundled_msi)
                    .to_string_lossy()
                    .to_string();
                let status = tokio::task::spawn_blocking(move || {
                    Command::new(crate::secrets::system32_exe("msiexec.exe"))
                        .args(["/i", &msi_arg, "/qb", "/norestart"])
                        .status()
                })
                .await
                .map_err(|e| AppError::Other(format!("等待离线 MSI 安装任务异常: {e}")))?
                .map_err(|e| AppError::Other(format!("启动 msiexec.exe 失败: {e}")))?;

                let code = status.code().unwrap_or(-1);
                if code != 0 && code != 3010 {
                    let msg = format!("离线 Tailscale MSI 安装未完成或被取消（退出码 {code}）");
                    emit_progress(
                        app,
                        RuntimeDownloadProgress {
                            component: comp_key,
                            stage: "error".to_string(),
                            version: Some(version),
                            bytes_downloaded: 0,
                            total_bytes: 0,
                            percent: 0.0,
                            message: msg.clone(),
                        },
                    );
                    return Err(AppError::Other(msg));
                }

                let receipt = ManagedReceipt {
                    component: comp_key.clone(),
                    version: version.clone(),
                    asset_name: "tailscale-setup-amd64.msi".to_string(),
                    sha256,
                    executable_rel: String::new(),
                    installed_at: Utc::now().to_rfc3339(),
                };
                emit_progress(
                    app,
                    RuntimeDownloadProgress {
                        component: comp_key,
                        stage: "done".to_string(),
                        version: Some(version),
                        bytes_downloaded: 1,
                        total_bytes: 1,
                        percent: 100.0,
                        message: "离线内嵌 Tailscale MSI 安装完成".to_string(),
                    },
                );
                return Ok(receipt);
            }
        }
    }

    emit_progress(
        app,
        RuntimeDownloadProgress {
            component: comp_key.clone(),
            stage: "resolving".to_string(),
            version: None,
            bytes_downloaded: 0,
            total_bytes: 0,
            percent: 0.0,
            message: format!("正在获取 {} 最新官方发布信息与 SHA-256...", component.display_name()),
        },
    );

    let spec = match resolve_latest_release(component, true).await {
        Ok(s) => s,
        Err(e) => {
            emit_progress(
                app,
                RuntimeDownloadProgress {
                    component: comp_key,
                    stage: "error".to_string(),
                    version: None,
                    bytes_downloaded: 0,
                    total_bytes: 0,
                    percent: 0.0,
                    message: e.to_string(),
                },
            );
            return Err(e);
        }
    };

    let downloads_dir = root.join("downloads");
    let archive_path = downloads_dir.join(format!(
        "{}-{}.part",
        component.as_str(),
        uuid::Uuid::new_v4().simple()
    ));

    let actual_sha = match download_and_verify(&spec, mirror_prefix, &archive_path, app).await {
        Ok(sha) => sha,
        Err(e) => {
            let _ = fs::remove_file(&archive_path);
            emit_progress(
                app,
                RuntimeDownloadProgress {
                    component: comp_key,
                    stage: "error".to_string(),
                    version: Some(spec.version),
                    bytes_downloaded: 0,
                    total_bytes: 0,
                    percent: 0.0,
                    message: e.to_string(),
                },
            );
            return Err(e);
        }
    };

    match component {
        RuntimeComponent::Moonlight | RuntimeComponent::Sunshine | RuntimeComponent::EasyTier => {
            emit_progress(
                app,
                RuntimeDownloadProgress {
                    component: comp_key.clone(),
                    stage: "extracting".to_string(),
                    version: Some(spec.version.clone()),
                    bytes_downloaded: spec.size_bytes.unwrap_or(0),
                    total_bytes: spec.size_bytes.unwrap_or(0),
                    percent: 99.0,
                    message: "正在解压便携运行环境...".to_string(),
                },
            );

            let stage_dir = root.join(format!(
                ".stage-{}-{}",
                component.as_str(),
                uuid::Uuid::new_v4().simple()
            ));
            let extract_res = extract_zip_safely(&archive_path, &stage_dir);
            let _ = fs::remove_file(&archive_path);
            if let Err(e) = extract_res {
                let _ = fs::remove_dir_all(&stage_dir);
                emit_progress(
                    app,
                    RuntimeDownloadProgress {
                        component: comp_key,
                        stage: "error".to_string(),
                        version: Some(spec.version),
                        bytes_downloaded: 0,
                        total_bytes: 0,
                        percent: 0.0,
                        message: e.to_string(),
                    },
                );
                return Err(e);
            }

            // 解压后先验证主程序存在于 stage 目录中，再执行原子替换（防止空包毁掉旧版）
            let exe_names: &[&str] = match component {
                RuntimeComponent::Moonlight => &["Moonlight.exe"],
                RuntimeComponent::EasyTier => &["easytier-core.exe"],
                _ => &["sunshine.exe", "Sunshine.exe"],
            };
            let staged_exe = match find_exe_recursive(&stage_dir, exe_names, 2) {
                Some(p) => p,
                None => {
                    let _ = fs::remove_dir_all(&stage_dir);
                    let err = AppError::NotFound(format!(
                        "解压后的安装包 {} 中未找到主程序",
                        spec.asset_name
                    ));
                    emit_progress(
                        app,
                        RuntimeDownloadProgress {
                            component: comp_key,
                            stage: "error".to_string(),
                            version: Some(spec.version),
                            bytes_downloaded: 0,
                            total_bytes: 0,
                            percent: 0.0,
                            message: err.to_string(),
                        },
                    );
                    return Err(err);
                }
            };
            let rel_exe = staged_exe
                .strip_prefix(&stage_dir)
                .map_err(|_| AppError::Auth("主程序路径不在解压目录内".to_string()))?
                .to_string_lossy()
                .to_string();

            let receipt = ManagedReceipt {
                component: comp_key.clone(),
                version: spec.version.clone(),
                asset_name: spec.asset_name,
                sha256: actual_sha,
                executable_rel: rel_exe,
                installed_at: Utc::now().to_rfc3339(),
            };
            fs::write(
                stage_dir.join("managed.json"),
                serde_json::to_string_pretty(&receipt)?,
            )?;

            let target_dir = managed_component_dir(component);
            if let Err(e) = atomic_swap_runtime_dir(&stage_dir, &target_dir, &root, &comp_key) {
                emit_progress(
                    app,
                    RuntimeDownloadProgress {
                        component: comp_key,
                        stage: "error".to_string(),
                        version: Some(spec.version),
                        bytes_downloaded: 0,
                        total_bytes: 0,
                        percent: 0.0,
                        message: e.to_string(),
                    },
                );
                return Err(e);
            }

            let final_exe = find_managed_executable(component).ok_or_else(|| {
                AppError::NotFound(format!("切换完成后未能定位 {}", target_dir.display()))
            })?;

            emit_progress(
                app,
                RuntimeDownloadProgress {
                    component: comp_key,
                    stage: "done".to_string(),
                    version: Some(spec.version),
                    bytes_downloaded: spec.size_bytes.unwrap_or(0),
                    total_bytes: spec.size_bytes.unwrap_or(0),
                    percent: 100.0,
                    message: format!("已就绪: {}", final_exe.display()),
                },
            );

            Ok(receipt)
        }
        RuntimeComponent::Tailscale | RuntimeComponent::SunshineMsi => {
            if !spec.asset_name.to_ascii_lowercase().ends_with(".msi") {
                let _ = fs::remove_file(&archive_path);
                return Err(AppError::InvalidInput(format!(
                    "MSI 安装分支仅接受 .msi 文件，收到 {}",
                    spec.asset_name
                )));
            }

            // 忽略远程 asset_name 中的任意路径字符，固定在 downloads_dir 内生成安全临时 .msi 文件名
            let msi_path = downloads_dir.join(format!(
                "{}-{}.msi",
                comp_key,
                uuid::Uuid::new_v4().simple()
            ));
            if msi_path.exists() {
                let _ = fs::remove_file(&msi_path);
            }
            fs::rename(&archive_path, &msi_path)?;

            emit_progress(
                app,
                RuntimeDownloadProgress {
                    component: comp_key.clone(),
                    stage: "installing".to_string(),
                    version: Some(spec.version.clone()),
                    bytes_downloaded: spec.size_bytes.unwrap_or(0),
                    total_bytes: spec.size_bytes.unwrap_or(0),
                    percent: 99.0,
                    message: "SHA-256 校验通过，正在启动官方 MSI 安装程序（请确认 UAC）...".to_string(),
                },
            );

            let msi_arg = strip_verbatim_prefix(msi_path.clone())
                .to_string_lossy()
                .to_string();
            let status = tokio::task::spawn_blocking(move || {
                Command::new(crate::secrets::system32_exe("msiexec.exe"))
                    .args(["/i", &msi_arg, "/qb", "/norestart"])
                    .status()
            })
            .await
            .map_err(|e| AppError::Other(format!("等待 MSI 安装任务异常: {e}")))?
            .map_err(|e| AppError::Other(format!("启动 msiexec.exe 失败: {e}")))?;

            let _ = fs::remove_file(&msi_path);

            let code = status.code().unwrap_or(-1);
            if code != 0 && code != 3010 {
                let msg = format!("MSI 安装未完成或被取消（退出码 {code}）");
                emit_progress(
                    app,
                    RuntimeDownloadProgress {
                        component: comp_key,
                        stage: "error".to_string(),
                        version: Some(spec.version),
                        bytes_downloaded: 0,
                        total_bytes: 0,
                        percent: 0.0,
                        message: msg.clone(),
                    },
                );
                return Err(AppError::Other(msg));
            }

            let receipt = ManagedReceipt {
                component: comp_key.clone(),
                version: spec.version.clone(),
                asset_name: spec.asset_name,
                sha256: actual_sha,
                executable_rel: String::new(),
                installed_at: Utc::now().to_rfc3339(),
            };

            emit_progress(
                app,
                RuntimeDownloadProgress {
                    component: comp_key,
                    stage: "done".to_string(),
                    version: Some(spec.version),
                    bytes_downloaded: spec.size_bytes.unwrap_or(0),
                    total_bytes: spec.size_bytes.unwrap_or(0),
                    percent: 100.0,
                    message: "官方 MSI 安装完成".to_string(),
                },
            );

            Ok(receipt)
        }
    }
}

pub async fn remove_managed_component(component: RuntimeComponent) -> AppResult<()> {
    let lock = component_install_lock(component);
    let _guard = lock.lock().await;
    let dir = managed_component_dir(component);
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

/// 托管便携版 Sunshine 的用户态进程管理器（单锁原子检查与启动，杜绝并发孤儿进程）
#[derive(Default)]
pub struct ManagedSunshineRunner {
    child: Mutex<Option<Child>>,
}

impl ManagedSunshineRunner {
    pub fn is_running(&self) -> bool {
        let mut g = self.child.lock().unwrap();
        if let Some(ref mut child) = *g {
            match child.try_wait() {
                Ok(None) => return true,
                _ => {
                    *g = None;
                }
            }
        }
        false
    }

    pub fn start(&self, sunshine_exe: &Path) -> AppResult<u32> {
        if !sunshine_exe.is_file() {
            return Err(AppError::Sunshine(format!(
                "未找到 Sunshine 可执行文件: {}",
                sunshine_exe.display()
            )));
        }

        // 在同一把锁内完成运行检查、spawn 与句柄存储，防止并发启动双进程
        let mut guard = self.child.lock().unwrap();
        if let Some(ref mut existing) = *guard {
            match existing.try_wait() {
                Ok(None) => return Ok(existing.id()),
                _ => {
                    *guard = None;
                }
            }
        }

        let work_dir = sunshine_exe.parent().unwrap_or_else(|| Path::new("."));
        let mut cmd = Command::new(sunshine_exe);
        cmd.current_dir(work_dir);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let child = cmd
            .spawn()
            .map_err(|e| AppError::Sunshine(format!("启动便携托管版 Sunshine 失败: {e}")))?;
        let pid = child.id();
        *guard = Some(child);
        tracing::info!("已启动便携托管版 Sunshine (PID {pid}): {}", sunshine_exe.display());
        Ok(pid)
    }

    pub fn stop(&self) {
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    #[test]
    fn fail_closed_when_sha256_missing_or_size_mismatch() {
        let missing_digest = ReleaseAssetSpec {
            component: RuntimeComponent::Moonlight,
            version: "v6.2.0".to_string(),
            asset_name: "MoonlightPortable-x64-6.2.0.zip".to_string(),
            download_url: "https://github.com/a/b.zip".to_string(),
            size_bytes: Some(100),
            expected_sha256: None,
        };
        assert!(require_expected_sha256(&missing_digest).is_err());
        assert!(verify_downloaded_artifact(&missing_digest, Some(100), 100, &"a".repeat(64)).is_err());

        let valid_spec = ReleaseAssetSpec {
            expected_sha256: Some("a".repeat(64)),
            ..missing_digest
        };
        // 大小与 Content-Length 不一致必须失败
        assert!(verify_downloaded_artifact(&valid_spec, Some(99), 100, &"a".repeat(64)).is_err());
        assert!(verify_downloaded_artifact(&valid_spec, Some(100), 99, &"a".repeat(64)).is_err());
        // 摘要不匹配必须失败
        assert!(verify_downloaded_artifact(&valid_spec, Some(100), 100, &"b".repeat(64)).is_err());
        // 全部一致才通过
        assert!(verify_downloaded_artifact(&valid_spec, Some(100), 100, &"a".repeat(64)).is_ok());
    }

    #[test]
    fn sunshine_msi_parser_rejects_exe_installers() {
        let only_exe = r#"{
          "tag_name": "v1.0",
          "assets": [
            {"name": "sunshine-windows-installer.exe", "size": 1000, "browser_download_url": "https://github.com/a/b.exe", "digest": "sha256:1d7fed8beecd5889dc7ff14cf9f42d6d38f37c3066c13c6c2a5f4e91847e0ccf"}
          ]
        }"#;
        assert!(parse_sunshine_release_json(only_exe, true).is_err());
    }

    #[test]
    fn receipt_executable_rel_cannot_escape_managed_dir() {
        let base = std::env::temp_dir().join(format!("rl-confine-{}", uuid::Uuid::new_v4()));
        let managed = base.join("sunshine");
        fs::create_dir_all(&managed).unwrap();
        let inside = managed.join("sunshine.exe");
        let outside = base.join("evil.exe");
        fs::write(&inside, "ok").unwrap();
        fs::write(&outside, "evil").unwrap();

        assert!(resolve_confined_executable(&managed, "sunshine.exe").is_some());
        assert!(resolve_confined_executable(&managed, "../evil.exe").is_none());
        assert!(resolve_confined_executable(&managed, outside.to_str().unwrap()).is_none());

        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn atomic_upgrade_preserves_config_and_cleans_stale_dirs() {
        let root = std::env::temp_dir().join(format!("rl-swap-{}", uuid::Uuid::new_v4()));
        let target = root.join("sunshine");
        let stage = root.join(".stage-sunshine-new");
        fs::create_dir_all(target.join("config")).unwrap();
        fs::write(target.join("sunshine.exe"), "old").unwrap();
        fs::write(target.join("config").join("sunshine.conf"), "encoder = nvenc").unwrap();

        fs::create_dir_all(&stage).unwrap();
        fs::write(stage.join("sunshine.exe"), "new").unwrap();

        atomic_swap_runtime_dir(&stage, &target, &root, "sunshine").unwrap();
        assert_eq!(fs::read_to_string(target.join("sunshine.exe")).unwrap(), "new");
        assert_eq!(
            fs::read_to_string(target.join("config").join("sunshine.conf")).unwrap(),
            "encoder = nvenc"
        );

        // 遗留临时目录清理
        fs::create_dir_all(root.join(".old-sunshine-leftover")).unwrap();
        fs::create_dir_all(root.join(".stage-sunshine-leftover")).unwrap();
        assert_eq!(cleanup_stale_runtime_temp_dirs(&root), 2);

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn parses_real_moonlight_and_sunshine_and_tailscale_manifests() {
        let ml_json = r#"{
          "tag_name": "v6.2.0",
          "assets": [
            {"name": "MoonlightPortable-arm64-6.2.0.zip", "size": 34294086, "browser_download_url": "https://github.com/a/b.zip", "digest": "sha256:8f7f24fc0bc54871c01484387c3e480d6f21c599a86632b14dc65a8439182c6a"},
            {"name": "MoonlightPortable-x64-6.2.0.zip", "size": 37242232, "browser_download_url": "https://github.com/moonlight-stream/moonlight-qt/releases/download/v6.2.0/MoonlightPortable-x64-6.2.0.zip", "digest": "sha256:6f91d268b41ed5ca8066d9d7578dc403b8db190991ff48f00b1700465f8f7ebf"}
          ]
        }"#;
        let ml = parse_moonlight_release_json(ml_json).unwrap();
        assert_eq!(ml.version, "v6.2.0");
        assert_eq!(ml.asset_name, "MoonlightPortable-x64-6.2.0.zip");
        assert_eq!(
            ml.expected_sha256.as_deref(),
            Some("6f91d268b41ed5ca8066d9d7578dc403b8db190991ff48f00b1700465f8f7ebf")
        );

        let ss_json = r#"{
          "tag_name": "v2026.914.233613",
          "assets": [
            {"name": "Sunshine-Windows-AMD64-lite.zip", "size": 38060196, "browser_download_url": "https://github.com/SunshineStream/Sunshine/releases/download/v2026.914.233613/Sunshine-Windows-AMD64-lite.zip", "digest": "sha256:233008e46f4c0e501a586cbfd6c4fd4a4c0d414a0b5fc7f13c070eb92ec3824b"},
            {"name": "Sunshine-Windows-AMD64-installer.msi", "size": 33710080, "browser_download_url": "https://github.com/SunshineStream/Sunshine/releases/download/v2026.914.233613/Sunshine-Windows-AMD64-installer.msi", "digest": "sha256:1d7fed8beecd5889dc7ff14cf9f42d6d38f37c3066c13c6c2a5f4e91847e0ccf"}
          ]
        }"#;
        let ss = parse_sunshine_release_json(ss_json, false).unwrap();
        assert_eq!(ss.asset_name, "Sunshine-Windows-AMD64-lite.zip");
        let ss_msi = parse_sunshine_release_json(ss_json, true).unwrap();
        assert_eq!(ss_msi.asset_name, "Sunshine-Windows-AMD64-installer.msi");

        let ts_json = r#"{"MSIsVersion": "1.106.4", "MSIs": {"amd64": "tailscale-setup-1.106.4-amd64.msi"}}"#;
        let ts = parse_tailscale_manifest_json(ts_json, Some("9686848637e3f499532ef714bfe30709b15515f2b9a7173da95cc0ca549ac3ad".to_string())).unwrap();
        assert_eq!(ts.download_url, "https://pkgs.tailscale.com/stable/tailscale-setup-1.106.4-amd64.msi");
        assert_eq!(ts.version, "v1.106.4");
    }

    #[test]
    fn mirror_url_validates_https_only() {
        assert_eq!(
            apply_github_mirror("https://github.com/a/b.zip", Some("https://gh-proxy.com")).unwrap(),
            "https://gh-proxy.com/https://github.com/a/b.zip"
        );
        assert_eq!(
            apply_github_mirror("https://pkgs.tailscale.com/stable/a.msi", Some("https://gh-proxy.com")).unwrap(),
            "https://pkgs.tailscale.com/stable/a.msi"
        );
        assert!(apply_github_mirror("https://github.com/a/b.zip", Some("http://evil.com")).is_err());
        assert!(apply_github_mirror("https://github.com/a/b.zip", Some("https://a.com bad")).is_err());
    }

    #[test]
    fn safe_zip_extractor_flattens_wrapper_and_blocks_zip_slip() {
        let base = std::env::temp_dir().join(format!("rl-zip-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();

        let good_zip = base.join("good.zip");
        {
            let mut zw = zip::ZipWriter::new(File::create(&good_zip).unwrap());
            zw.start_file("Sunshine/sunshine.exe", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"MZ").unwrap();
            zw.start_file("Sunshine/config/sunshine.conf", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"encoder = nvenc").unwrap();
            zw.finish().unwrap();
        }
        let out_good = base.join("out_good");
        extract_zip_safely(&good_zip, &out_good).unwrap();
        assert!(out_good.join("sunshine.exe").is_file());
        assert!(out_good.join("config").join("sunshine.conf").is_file());

        let evil_zip = base.join("evil.zip");
        {
            let mut zw = zip::ZipWriter::new(File::create(&evil_zip).unwrap());
            zw.start_file("../../escaped.exe", SimpleFileOptions::default())
                .unwrap();
            zw.write_all(b"evil").unwrap();
            zw.finish().unwrap();
        }
        let out_evil = base.join("out_evil");
        assert!(extract_zip_safely(&evil_zip, &out_evil).is_err());
        assert!(!base.join("escaped.exe").exists());

        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn bundled_runtime_detection_and_offline_msi_sha256_verification() {
        let root = std::env::temp_dir().join(format!("rl-bundle-{}", uuid::Uuid::new_v4()));
        let ml = root.join("moonlight");
        let inst = root.join("installers");
        fs::create_dir_all(&ml).unwrap();
        fs::create_dir_all(&inst).unwrap();
        fs::write(ml.join("Moonlight.exe"), b"MZ").unwrap();

        let msi_bytes = b"dummy-tailscale-msi-payload";
        let msi_sha = hex::encode(Sha256::digest(msi_bytes));
        fs::write(inst.join("tailscale-setup-amd64.msi"), msi_bytes).unwrap();
        fs::write(
            root.join("BUNDLE_MANIFEST.json"),
            serde_json::json!({
                "tailscale": {
                    "version": "v1.106.4",
                    "bundled_rel": "installers/tailscale-setup-amd64.msi",
                    "sha256": msi_sha
                }
            })
            .to_string(),
        )
        .unwrap();

        assert!(find_bundled_executable_in(&root, RuntimeComponent::Moonlight).is_some());
        let verified = find_verified_bundled_tailscale_msi(&root).expect("msi verified");
        assert_eq!(verified.1, "v1.106.4");

        // 篡改离线 MSI 内容后必须 fail-closed 拒绝
        fs::write(inst.join("tailscale-setup-amd64.msi"), b"tampered").unwrap();
        assert!(find_verified_bundled_tailscale_msi(&root).is_none());

        let _ = fs::remove_dir_all(root);
    }
}
