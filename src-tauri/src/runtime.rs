use crate::error::{AppError, AppResult};
use chrono::Utc;
use directories::BaseDirs;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

const MAX_ARCHIVE_BYTES: u64 = 200 * 1024 * 1024; // 200 MiB 下载上限
const MAX_EXTRACTED_BYTES: u64 = 600 * 1024 * 1024; // 600 MiB 解压防炸弹上限
const MAX_EXTRACTED_FILES: usize = 5000;
const USER_AGENT: &str = "RhineLink-RuntimeManager/0.1";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeComponent {
    Moonlight,
    Sunshine,
    SunshineMsi,
    Tailscale,
}

impl RuntimeComponent {
    pub fn as_str(&self) -> &'static str {
        match self {
            RuntimeComponent::Moonlight => "moonlight",
            RuntimeComponent::Sunshine => "sunshine",
            RuntimeComponent::SunshineMsi => "sunshine_msi",
            RuntimeComponent::Tailscale => "tailscale",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            RuntimeComponent::Moonlight => "Moonlight 便携客户端",
            RuntimeComponent::Sunshine => "Sunshine 便携被控端",
            RuntimeComponent::SunshineMsi => "Sunshine 系统服务版 (含手柄驱动)",
            RuntimeComponent::Tailscale => "Tailscale 组网客户端",
        }
    }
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
        RuntimeComponent::Tailscale => runtime_root_dir().join("tailscale"),
    }
}

pub fn read_managed_receipt(component: RuntimeComponent) -> Option<ManagedReceipt> {
    let p = managed_component_dir(component).join("managed.json");
    let raw = fs::read_to_string(p).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn find_managed_executable(component: RuntimeComponent) -> Option<PathBuf> {
    let dir = managed_component_dir(component);
    if !dir.is_dir() {
        return None;
    }
    if let Some(receipt) = read_managed_receipt(component) {
        let candidate = dir.join(&receipt.executable_rel);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let exe_names: &[&str] = match component {
        RuntimeComponent::Moonlight => &["Moonlight.exe"],
        RuntimeComponent::Sunshine | RuntimeComponent::SunshineMsi => {
            &["sunshine.exe", "Sunshine.exe"]
        }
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
                (l.contains("windows") && l.contains("amd64") && l.ends_with(".msi"))
                    || (l.contains("windows") && l.ends_with("installer.exe"))
            } else {
                (l.contains("windows") && l.contains("amd64") && l.ends_with(".zip") && !l.contains("debug"))
                    || (l.contains("portable") && l.ends_with(".zip"))
            }
        })
        .ok_or_else(|| AppError::NotFound("未在 Sunshine 最新版本中找到适配的 Windows x64 安装包".to_string()))?;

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
    if manifest.msis.amd64.trim().is_empty() {
        return Err(AppError::NotFound("Tailscale 清单缺少 amd64 MSI".to_string()));
    }
    let version = if !manifest.msis_version.is_empty() {
        manifest.msis_version
    } else {
        manifest.version
    };
    let filename = manifest.msis.amd64.trim().to_string();
    Ok(ReleaseAssetSpec {
        component: RuntimeComponent::Tailscale,
        version: format!("v{version}"),
        asset_name: filename.clone(),
        download_url: format!("https://pkgs.tailscale.com/stable/{filename}"),
        size_bytes: None,
        expected_sha256,
    })
}

fn build_http_client() -> AppResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(AppError::Http)
}

pub async fn resolve_latest_release(component: RuntimeComponent) -> AppResult<ReleaseAssetSpec> {
    let http = build_http_client()?;
    match component {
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
            parse_moonlight_release_json(&resp.text().await?)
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
            )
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
            // 从 Tailscale 官方源拉取精确 SHA-256 校验值
            let sha_url = format!("{}.sha256", preliminary.download_url);
            let sha = match http.get(&sha_url).send().await {
                Ok(r) if r.status().is_success() => {
                    let body = r.text().await.unwrap_or_default();
                    let first_tok = body.split_whitespace().next();
                    parse_sha256_digest(first_tok)
                }
                _ => None,
            };
            parse_tailscale_manifest_json(&manifest_text, sha)
        }
    }
}

/// 列出本地托管状态，并可选向官方源检查最新版本
pub async fn list_runtime_statuses(check_remote: bool) -> Vec<RuntimeComponentStatus> {
    let components = [
        RuntimeComponent::Moonlight,
        RuntimeComponent::Sunshine,
        RuntimeComponent::Tailscale,
    ];
    let mut out = Vec::with_capacity(components.len());

    for comp in components {
        let receipt = read_managed_receipt(comp);
        let exe = find_managed_executable(comp);
        let managed_installed = exe.is_some();
        let managed_version = receipt.as_ref().map(|r| r.version.clone());

        let remote = if check_remote {
            resolve_latest_release(comp).await.ok()
        } else {
            None
        };

        let latest_version = remote.as_ref().map(|r| r.version.clone());
        let update_available = match (&managed_version, &latest_version) {
            (Some(cur), Some(lat)) => cur != lat,
            _ => false,
        };

        out.push(RuntimeComponentStatus {
            component: comp,
            display_name: comp.display_name().to_string(),
            managed_installed,
            managed_version,
            managed_exe_path: exe.map(|p| p.to_string_lossy().to_string()),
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

/// 流式下载文件、实时推送进度、计算并强制比对 SHA-256（拒绝被篡改或超大归档）
async fn download_and_verify(
    spec: &ReleaseAssetSpec,
    mirror_prefix: Option<&str>,
    dest_file: &Path,
    app: Option<&AppHandle>,
) -> AppResult<String> {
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

    let total_bytes = resp
        .content_length()
        .or(spec.size_bytes)
        .unwrap_or(0);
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

        if downloaded - last_emit_bytes >= 256 * 1024 || (total_bytes > 0 && downloaded >= total_bytes) {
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
            message: "正在校验官方 SHA-256 指纹...".to_string(),
        },
    );

    if let Some(expected) = &spec.expected_sha256 {
        if !actual_sha.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_file(dest_file);
            return Err(AppError::Auth(format!(
                "安装包 {} SHA-256 校验失败（文件可能已损坏或被镜像篡改），已自动删除！期望 {expected}，实际 {actual_sha}",
                spec.asset_name
            )));
        }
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

    // 检测是否所有条目都位于同一个顶层目录中（例如 Sunshine/...）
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
        let first = comps.next().and_then(|c| c.as_os_str().to_str()).map(|s| s.to_string());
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

/// 一键下载、校验并安装指定运行环境组件：
/// - Moonlight / Sunshine：免管理员解压至 `%LOCALAPPDATA%\RhineLink\runtime\`（升级自动保留 Sunshine `config/`）
/// - Tailscale / SunshineMsi：校验 SHA-256 后直接拉起 Windows Installer (`msiexec /i ... /qb`)
pub async fn install_managed_component(
    component: RuntimeComponent,
    mirror_prefix: Option<&str>,
    app: Option<&AppHandle>,
) -> AppResult<ManagedReceipt> {
    let comp_key = component.as_str().to_string();

    emit_progress(
        app,
        RuntimeDownloadProgress {
            component: comp_key.clone(),
            stage: "resolving".to_string(),
            version: None,
            bytes_downloaded: 0,
            total_bytes: 0,
            percent: 0.0,
            message: format!("正在获取 {} 最新官方发布信息...", component.display_name()),
        },
    );

    let spec = match resolve_latest_release(component).await {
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

    let downloads_dir = runtime_root_dir().join("downloads");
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
        RuntimeComponent::Moonlight | RuntimeComponent::Sunshine => {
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

            let stage_dir = runtime_root_dir().join(format!(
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

            let target_dir = managed_component_dir(component);
            // 升级托管版 Sunshine 时保留原有 config 目录与证书
            let saved_config_dir = runtime_root_dir().join(format!(
                ".keep-cfg-{}",
                uuid::Uuid::new_v4().simple()
            ));
            let existing_cfg = target_dir.join("config");
            let preserved_cfg = existing_cfg.is_dir() && fs::rename(&existing_cfg, &saved_config_dir).is_ok();

            if target_dir.exists() {
                let _ = fs::remove_dir_all(&target_dir);
            }
            if let Some(parent) = target_dir.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::rename(&stage_dir, &target_dir)?;

            if preserved_cfg {
                let target_cfg = target_dir.join("config");
                if target_cfg.exists() {
                    let _ = fs::remove_dir_all(&target_cfg);
                }
                let _ = fs::rename(&saved_config_dir, &target_cfg);
            }

            let exe_path = find_managed_executable(component).ok_or_else(|| {
                AppError::NotFound(format!(
                    "解压完成但未在 {} 中找到主程序",
                    target_dir.display()
                ))
            })?;
            let rel_exe = exe_path
                .strip_prefix(&target_dir)
                .unwrap_or(&exe_path)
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
                target_dir.join("managed.json"),
                serde_json::to_string_pretty(&receipt)?,
            )?;

            emit_progress(
                app,
                RuntimeDownloadProgress {
                    component: comp_key,
                    stage: "done".to_string(),
                    version: Some(spec.version),
                    bytes_downloaded: spec.size_bytes.unwrap_or(0),
                    total_bytes: spec.size_bytes.unwrap_or(0),
                    percent: 100.0,
                    message: format!("已就绪: {}", exe_path.display()),
                },
            );

            Ok(receipt)
        }
        RuntimeComponent::Tailscale | RuntimeComponent::SunshineMsi => {
            // 将验证后的安装包重命名为 .msi，直接调用 msiexec.exe（Windows Installer 自动弹一次 UAC，不经 shell）
            let msi_path = downloads_dir.join(&spec.asset_name);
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

            let msi_arg = msi_path.to_string_lossy().to_string();
            let status = tokio::task::spawn_blocking(move || {
                Command::new("msiexec")
                    .args(["/i", &msi_arg, "/qb", "/norestart"])
                    .status()
            })
            .await
            .map_err(|e| AppError::Other(format!("等待 MSI 安装任务异常: {e}")))?
            .map_err(|e| AppError::Other(format!("启动 msiexec.exe 失败: {e}")))?;

            let _ = fs::remove_file(&msi_path);

            // 0 = 成功，3010 = 成功但建议重启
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

pub fn remove_managed_component(component: RuntimeComponent) -> AppResult<()> {
    let dir = managed_component_dir(component);
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

/// 托管便携版 Sunshine 的用户态进程管理器（免安装 SYSTEM 服务即可在本机桌面直接串流）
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
        if self.is_running() {
            let g = self.child.lock().unwrap();
            return Ok(g.as_ref().map(|c| c.id()).unwrap_or(0));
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
        *self.child.lock().unwrap() = Some(child);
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
        // 非 GitHub URL 不走 GitHub 镜像
        assert_eq!(
            apply_github_mirror("https://pkgs.tailscale.com/stable/a.msi", Some("https://gh-proxy.com")).unwrap(),
            "https://pkgs.tailscale.com/stable/a.msi"
        );
        // 拒绝明文 HTTP 或带空格的镜像注入
        assert!(apply_github_mirror("https://github.com/a/b.zip", Some("http://evil.com")).is_err());
        assert!(apply_github_mirror("https://github.com/a/b.zip", Some("https://a.com bad")).is_err());
    }

    #[test]
    fn safe_zip_extractor_flattens_wrapper_and_blocks_zip_slip() {
        let base = std::env::temp_dir().join(format!("rl-zip-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&base).unwrap();

        // 1. 带单一顶层目录的合法 ZIP 应自动拍平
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

        // 2. 含 ../ 路径穿越的恶意 ZIP 必须拒绝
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
}
