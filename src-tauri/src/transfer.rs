use crate::client::agent_client::AgentClient;
use crate::config::upload_staging_dir;
use crate::error::{AppError, AppResult};
use crate::tailscale::taildrop::send_file_via_taildrop;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{AppHandle, Emitter};

pub const CHUNK_SIZE_BYTES: usize = 4 * 1024 * 1024; // 4MB 分片
pub const MAX_TOTAL_CHUNKS: u32 = 4096; // 最多 4096 分片（单文件上限 16 GiB < 20GB）
pub const MAX_FILE_BYTES: u64 = (MAX_TOTAL_CHUNKS as u64) * (CHUNK_SIZE_BYTES as u64);
pub const STAGING_TTL_SECS: i64 = 3600; // 1 小时过期自动清理
pub const MAX_ACTIVE_UPLOADS: usize = 32;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkUploadMeta {
    pub upload_id: String,
    pub filename: String,
    pub chunk_index: u32,
    pub total_chunks: u32,
    pub total_size: u64,
    pub chunk_sha256: String,
    pub client_key_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UploadManifest {
    upload_id: String,
    filename: String,
    total_chunks: u32,
    total_size: u64,
    client_key_id: String,
    created_at_ts: i64,
    received_chunks: BTreeSet<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkUploadResponse {
    pub upload_id: String,
    pub received_chunk: u32,
    pub completed: bool,
    pub saved_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferProgress {
    pub transfer_id: String,
    pub filename: String,
    pub target_host: String,
    pub method: String, // "agent" | "taildrop"
    pub bytes_sent: u64,
    pub total_bytes: u64,
    pub percent: f32,
    pub status: String, // "running" | "completed" | "failed"
    pub message: Option<String>,
}

fn upload_lock_for(upload_id: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let registry = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = registry.lock().unwrap_or_else(|e| e.into_inner());
    if map.len() > 256 {
        map.retain(|_, v| Arc::strong_count(v) > 1);
    }
    map.entry(upload_id.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

fn dest_commit_lock() -> &'static Mutex<()> {
    static DEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    DEST_LOCK.get_or_init(|| Mutex::new(()))
}

fn is_windows_reserved_stem(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn sanitize_filename(raw: &str) -> String {
    let base = Path::new(raw)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file.bin");
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .take(180)
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return "file.bin".to_string();
    }
    let stem = trimmed.split('.').next().unwrap_or("");
    if is_windows_reserved_stem(stem) {
        format!("_{trimmed}")
    } else {
        trimmed
    }
}

fn validate_upload_id(raw: &str) -> AppResult<String> {
    if raw.len() < 8
        || raw.len() > 64
        || !raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(AppError::Transfer(
            "upload_id 必须为 8-64 位字母数字/下划线/连字符".to_string(),
        ));
    }
    Ok(raw.to_string())
}

fn validate_sha256_hex(sha: &str) -> AppResult<()> {
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(AppError::Transfer(
            "缺少有效的 64 位十六进制 X-Chunk-Sha256 校验值".to_string(),
        ));
    }
    Ok(())
}

fn write_manifest_atomic(manifest_path: &Path, manifest: &UploadManifest) -> AppResult<()> {
    let bytes = serde_json::to_vec(manifest)?;
    let tmp = manifest_path.with_file_name(format!(
        ".manifest.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    let write_res = (|| -> AppResult<()> {
        let mut f = File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.flush()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, manifest_path) {
        if manifest_path.exists() {
            let _ = fs::remove_file(manifest_path);
            fs::rename(&tmp, manifest_path)?;
        } else {
            let _ = fs::remove_file(&tmp);
            return Err(AppError::Io(e));
        }
    }
    Ok(())
}

/// 清理 staging 目录中已超过 1 小时 TTL 的未完成上传（对正在上传的目录使用 try_lock 跳过，防删活跃分片与死锁）
pub fn cleanup_expired_staging(base_dir: &Path, now_ts: i64) -> usize {
    let Ok(entries) = fs::read_dir(base_dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(id_name) = dir.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let lock = upload_lock_for(id_name);
        let Ok(_guard) = lock.try_lock() else {
            continue;
        };

        let manifest_path = dir.join("manifest.json");
        let expired = if let Ok(raw) = fs::read_to_string(&manifest_path) {
            match serde_json::from_str::<UploadManifest>(&raw) {
                Ok(m) => now_ts.saturating_sub(m.created_at_ts) > STAGING_TTL_SECS,
                Err(_) => dir_mtime_expired(&dir),
            }
        } else {
            dir_mtime_expired(&dir)
        };
        if expired && fs::remove_dir_all(&dir).is_ok() {
            removed += 1;
        }
    }
    removed
}

fn dir_mtime_expired(dir: &Path) -> bool {
    fs::metadata(dir)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .map(|d| d.as_secs() as i64 > STAGING_TTL_SECS)
        .unwrap_or(false)
}

pub fn handle_chunk_upload(
    meta: &ChunkUploadMeta,
    chunk_bytes: &[u8],
    download_dir: &Path,
) -> AppResult<ChunkUploadResponse> {
    handle_chunk_upload_in(
        meta,
        chunk_bytes,
        download_dir,
        &upload_staging_dir(),
        Utc::now().timestamp(),
    )
}

fn staging_create_lock() -> &'static Mutex<()> {
    static CREATE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    CREATE_LOCK.get_or_init(|| Mutex::new(()))
}

/// 严格校验 total_chunks、total_size 与当前 chunk_index/字节长度三者的数学一致性，
/// 防止声明超大 total_chunks 配小 total_size 制造垃圾 staging 文件。
pub fn validate_chunk_geometry(
    chunk_index: u32,
    total_chunks: u32,
    total_size: u64,
    chunk_len: usize,
) -> AppResult<()> {
    if total_chunks == 0 || total_chunks > MAX_TOTAL_CHUNKS {
        return Err(AppError::Transfer(format!(
            "total_chunks 必须在 1..={MAX_TOTAL_CHUNKS} 范围内（收到 {total_chunks}）"
        )));
    }
    if chunk_index >= total_chunks {
        return Err(AppError::Transfer(format!(
            "chunk_index ({chunk_index}) 超出 total_chunks ({total_chunks})"
        )));
    }
    if total_size > MAX_FILE_BYTES {
        return Err(AppError::Transfer(format!(
            "文件总大小超出上限 {MAX_FILE_BYTES} 字节"
        )));
    }
    if chunk_len > CHUNK_SIZE_BYTES {
        return Err(AppError::Transfer(format!(
            "单个分片大小超出上限 {CHUNK_SIZE_BYTES} 字节"
        )));
    }

    let expected_chunks = if total_size == 0 {
        1u32
    } else {
        ((total_size + (CHUNK_SIZE_BYTES as u64) - 1) / (CHUNK_SIZE_BYTES as u64)) as u32
    };
    if total_chunks != expected_chunks {
        return Err(AppError::Transfer(format!(
            "total_chunks ({total_chunks}) 与 total_size ({total_size}) 不匹配，期望 {expected_chunks}"
        )));
    }

    let is_last = chunk_index + 1 == total_chunks;
    if total_size == 0 {
        if chunk_len != 0 {
            return Err(AppError::Transfer("空文件的唯一分片必须为 0 字节".to_string()));
        }
    } else if !is_last {
        if chunk_len != CHUNK_SIZE_BYTES {
            return Err(AppError::Transfer(format!(
                "非尾分片 {chunk_index} 必须恰好为 {CHUNK_SIZE_BYTES} 字节（实际 {chunk_len}）"
            )));
        }
    } else {
        let offset = (chunk_index as u64) * (CHUNK_SIZE_BYTES as u64);
        let expected_last = (total_size - offset) as usize;
        if chunk_len != expected_last {
            return Err(AppError::Transfer(format!(
                "尾分片大小 ({chunk_len}) 与剩余字节数 ({expected_last}) 不符"
            )));
        }
    }
    Ok(())
}

/// 服务端接收单个分片（带严格几何一致性、全局创建互斥上限、manifest 校验、单 upload_id 锁、强制 SHA-256 与原子落地）
pub fn handle_chunk_upload_in(
    meta: &ChunkUploadMeta,
    chunk_bytes: &[u8],
    download_dir: &Path,
    staging_root: &Path,
    now_ts: i64,
) -> AppResult<ChunkUploadResponse> {
    let safe_id = validate_upload_id(&meta.upload_id)?;
    validate_sha256_hex(&meta.chunk_sha256)?;
    validate_chunk_geometry(
        meta.chunk_index,
        meta.total_chunks,
        meta.total_size,
        chunk_bytes.len(),
    )?;

    // 强制校验分片 SHA-256
    let actual_sha = hex::encode(Sha256::digest(chunk_bytes));
    if !actual_sha.eq_ignore_ascii_case(&meta.chunk_sha256) {
        return Err(AppError::Transfer(format!(
            "分片 {} SHA-256 校验不匹配",
            meta.chunk_index
        )));
    }

    let safe_filename = sanitize_filename(&meta.filename);
    let lock = upload_lock_for(&safe_id);
    let _guard = lock
        .lock()
        .map_err(|_| AppError::Transfer("上传锁异常".to_string()))?;

    let stage_dir = staging_root.join(&safe_id);
    let manifest_path = stage_dir.join("manifest.json");

    let mut manifest = if manifest_path.is_file() {
        let raw = fs::read_to_string(&manifest_path)?;
        let existing: UploadManifest = serde_json::from_str(&raw)
            .map_err(|_| AppError::Transfer("已损坏的上传 manifest".to_string()))?;
        if now_ts - existing.created_at_ts > STAGING_TTL_SECS {
            let _ = fs::remove_dir_all(&stage_dir);
            return Err(AppError::Transfer("上传会话已超时过期（超过 1 小时）".to_string()));
        }
        // 后续分片必须与初始 manifest 完全一致，防止状态混淆或跨客户端劫持
        if existing.filename != safe_filename
            || existing.total_chunks != meta.total_chunks
            || existing.total_size != meta.total_size
            || existing.client_key_id != meta.client_key_id
        {
            return Err(AppError::Transfer(
                "分片元数据与初始 manifest 不一致（文件名/分片总数/文件大小/客户端身份不匹配）"
                    .to_string(),
            ));
        }
        existing
    } else {
        // 全局互斥串行化新 staging 目录创建与活跃数上限检查，杜绝并发首片突破 MAX_ACTIVE_UPLOADS
        let _create_guard = staging_create_lock()
            .lock()
            .map_err(|_| AppError::Transfer("staging 创建锁异常".to_string()))?;
        fs::create_dir_all(staging_root)?;
        cleanup_expired_staging(staging_root, now_ts);
        let active_count = fs::read_dir(staging_root)?
            .flatten()
            .filter(|e| e.path().is_dir())
            .count();
        if active_count >= MAX_ACTIVE_UPLOADS {
            return Err(AppError::Transfer(format!(
                "同时进行的上传任务已达上限 ({MAX_ACTIVE_UPLOADS})，请稍后重试"
            )));
        }

        fs::create_dir_all(&stage_dir)?;
        let fresh = UploadManifest {
            upload_id: safe_id.clone(),
            filename: safe_filename.clone(),
            total_chunks: meta.total_chunks,
            total_size: meta.total_size,
            client_key_id: meta.client_key_id.clone(),
            created_at_ts: now_ts,
            received_chunks: BTreeSet::new(),
        };
        write_manifest_atomic(&manifest_path, &fresh)?;
        fresh
    };

    let part_path = stage_dir.join(format!("chunk_{:06}.part", meta.chunk_index));
    fs::write(&part_path, chunk_bytes)?;
    manifest.received_chunks.insert(meta.chunk_index);
    write_manifest_atomic(&manifest_path, &manifest)?;

    if manifest.received_chunks.len() < manifest.total_chunks as usize {
        return Ok(ChunkUploadResponse {
            upload_id: safe_id,
            received_chunk: meta.chunk_index,
            completed: false,
            saved_path: None,
        });
    }

    // 校验所有分片完整存在，并通过 .partial 临时文件原子写入后在目标锁下无覆盖 rename 落地
    fs::create_dir_all(download_dir)?;
    let partial_path = download_dir.join(format!(".{}.{}.partial", manifest.filename, safe_id));

    let assemble_res = (|| -> AppResult<u64> {
        let mut out = File::create(&partial_path)?;
        let mut written_total: u64 = 0;
        for i in 0..manifest.total_chunks {
            let p = stage_dir.join(format!("chunk_{i:06}.part"));
            let data = fs::read(&p)?;
            written_total = written_total
                .checked_add(data.len() as u64)
                .ok_or_else(|| AppError::Transfer("文件大小溢出".to_string()))?;
            if written_total > manifest.total_size || written_total > MAX_FILE_BYTES {
                return Err(AppError::Transfer("合并后的文件大小超出声明上限".to_string()));
            }
            out.write_all(&data)?;
        }
        if written_total != manifest.total_size {
            return Err(AppError::Transfer(format!(
                "合并后的字节数 ({written_total}) 与声明总大小 ({}) 不符",
                manifest.total_size
            )));
        }
        out.flush()?;
        out.sync_all()?;
        Ok(written_total)
    })();

    if let Err(e) = assemble_res {
        let _ = fs::remove_file(&partial_path);
        return Err(e);
    }

    let final_path = {
        let _commit_guard = dest_commit_lock()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let target = unique_destination(download_dir, &manifest.filename);
        if let Err(e) = fs::rename(&partial_path, &target) {
            let _ = fs::remove_file(&partial_path);
            return Err(AppError::Io(e));
        }
        target
    };

    let _ = fs::remove_dir_all(&stage_dir);

    Ok(ChunkUploadResponse {
        upload_id: safe_id,
        received_chunk: meta.chunk_index,
        completed: true,
        saved_path: Some(final_path.to_string_lossy().to_string()),
    })
}

fn unique_destination(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = Path::new(filename)
        .extension()
        .and_then(|s| s.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    for idx in 1..1000 {
        let next = dir.join(format!("{stem} ({idx}){ext}"));
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{stem}_{}{ext}", uuid::Uuid::new_v4().simple()))
}

/// 校验远程下载请求的路径必须位于白名单目录内：
/// 在触及任何文件系统 API 前先拦截 UNC/SMB 路径、Win32 设备前缀与 `..`（防止 Net-NTLMv2 泄露与目录探测），
/// 并且对所有拒绝场景统一返回泛化错误（消除存在性 Oracle）。
pub fn resolve_safe_download_path(requested: &str, allowed_roots: &[PathBuf]) -> AppResult<PathBuf> {
    let denied = || AppError::Auth("拒绝下载：目标文件不可访问或不在白名单目录内".to_string());

    let trimmed = requested.trim();
    if trimmed.is_empty()
        || trimmed.contains('\0')
        || trimmed.starts_with(r"\\")
        || trimmed.starts_with("//")
        || trimmed.starts_with(r"\??\")
    {
        return Err(denied());
    }

    let req_path = Path::new(trimmed);
    if !req_path.is_absolute()
        || req_path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(denied());
    }

    // 预检必须在至少一个白名单根目录的逻辑前缀下才调用 canonicalize（防向白名单外目录发 I/O）
    let canon_roots: Vec<PathBuf> = allowed_roots
        .iter()
        .filter_map(|r| fs::canonicalize(r).ok())
        .collect();
    if canon_roots.is_empty() {
        return Err(denied());
    }

    let canon = fs::canonicalize(req_path).map_err(|_| denied())?;
    if !canon.is_file() {
        return Err(denied());
    }
    for canon_root in &canon_roots {
        if canon.starts_with(canon_root) {
            return Ok(canon);
        }
    }
    Err(denied())
}

fn read_chunk_exact_or_eof(file: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// 控制端发送文件：优先使用 4MB 分片上传到 Host Agent，失败且启用兜底时自动转 Taildrop
#[allow(clippy::too_many_arguments)]
pub async fn send_file_to_host(
    agent_client: &AgentClient,
    tailscale_exe: Option<&Path>,
    file_path: &Path,
    host_ip: &str,
    host_name: &str,
    agent_port: u16,
    fallback_taildrop: bool,
    app_handle: Option<&AppHandle>,
) -> AppResult<TransferProgress> {
    if !file_path.is_file() {
        return Err(AppError::Transfer(format!(
            "文件不存在: {}",
            file_path.display()
        )));
    }
    let meta = fs::metadata(file_path)?;
    let total_bytes = meta.len();
    if total_bytes > MAX_FILE_BYTES {
        return Err(AppError::Transfer(format!(
            "文件大小超出单文件传输上限 ({} GB)",
            MAX_FILE_BYTES / (1024 * 1024 * 1024)
        )));
    }

    let filename = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file.bin")
        .to_string();
    let transfer_id = uuid::Uuid::new_v4().simple().to_string();

    let emit_progress = |p: &TransferProgress| {
        if let Some(app) = app_handle {
            let _ = app.emit("transfer://progress", p);
        }
    };

    let total_chunks = if total_bytes == 0 {
        1u64
    } else {
        total_bytes.div_ceil(CHUNK_SIZE_BYTES as u64)
    };
    let file = Arc::new(Mutex::new(File::open(file_path)?));
    let mut bytes_sent = 0u64;
    let mut agent_failed_err: Option<AppError> = None;

    for chunk_idx in 0..total_chunks {
        let (slice, sha) = if total_bytes == 0 {
            (Vec::new(), hex::encode(Sha256::digest(&[])))
        } else {
            let f_ref = file.clone();
            tokio::task::spawn_blocking(move || -> AppResult<(Vec<u8>, String)> {
                let mut guard = f_ref.lock().unwrap_or_else(|e| e.into_inner());
                let mut buf = vec![0u8; CHUNK_SIZE_BYTES];
                let read_len = read_chunk_exact_or_eof(&mut guard, &mut buf)?;
                buf.truncate(read_len);
                let sha = hex::encode(Sha256::digest(&buf));
                Ok((buf, sha))
            })
            .await
            .map_err(|e| AppError::Transfer(format!("读取本地文件分片线程异常: {e}")))??
        };
        let read_len = slice.len();

        match agent_client
            .upload_chunk(
                host_ip,
                agent_port,
                &transfer_id,
                &filename,
                chunk_idx as u32,
                total_chunks as u32,
                total_bytes,
                &sha,
                slice,
            )
            .await
        {
            Ok(resp) => {
                bytes_sent += read_len as u64;
                let pct = if total_bytes == 0 {
                    100.0
                } else {
                    (bytes_sent as f32 / total_bytes as f32) * 100.0
                };
                let prog = TransferProgress {
                    transfer_id: transfer_id.clone(),
                    filename: filename.clone(),
                    target_host: host_name.to_string(),
                    method: "agent".to_string(),
                    bytes_sent,
                    total_bytes,
                    percent: pct,
                    status: if resp.completed {
                        "completed".to_string()
                    } else {
                        "running".to_string()
                    },
                    message: resp.saved_path.map(|p| format!("已保存至 {p}")),
                };
                emit_progress(&prog);
                if resp.completed {
                    return Ok(prog);
                }
            }
            Err(e) => {
                agent_failed_err = Some(e);
                break;
            }
        }
    }

    if let Some(err) = agent_failed_err {
        if fallback_taildrop {
            if let Some(ts) = tailscale_exe {
                let running = TransferProgress {
                    transfer_id: transfer_id.clone(),
                    filename: filename.clone(),
                    target_host: host_name.to_string(),
                    method: "taildrop".to_string(),
                    bytes_sent: 0,
                    total_bytes,
                    percent: 15.0,
                    status: "running".to_string(),
                    message: Some("Agent 不可达，切换 Taildrop 兜底传输...".to_string()),
                };
                emit_progress(&running);

                let msg = send_file_via_taildrop(ts, file_path, host_ip).await?;
                let done = TransferProgress {
                    transfer_id,
                    filename,
                    target_host: host_name.to_string(),
                    method: "taildrop".to_string(),
                    bytes_sent: total_bytes,
                    total_bytes,
                    percent: 100.0,
                    status: "completed".to_string(),
                    message: Some(msg),
                };
                emit_progress(&done);
                return Ok(done);
            }
        }
        let failed = TransferProgress {
            transfer_id,
            filename,
            target_host: host_name.to_string(),
            method: "agent".to_string(),
            bytes_sent,
            total_bytes,
            percent: 0.0,
            status: "failed".to_string(),
            message: Some(err.to_string()),
        };
        emit_progress(&failed);
        return Err(err);
    }

    Err(AppError::Transfer("传输未正常完成".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_meta(
        upload_id: &str,
        filename: &str,
        chunk_index: u32,
        total_chunks: u32,
        total_size: u64,
        data: &[u8],
        client: &str,
    ) -> ChunkUploadMeta {
        ChunkUploadMeta {
            upload_id: upload_id.to_string(),
            filename: filename.to_string(),
            chunk_index,
            total_chunks,
            total_size,
            chunk_sha256: hex::encode(Sha256::digest(data)),
            client_key_id: client.to_string(),
        }
    }

    #[test]
    fn chunked_upload_manifest_validation_atomic_commit_and_limits() {
        let base = std::env::temp_dir().join(format!("rl-xfer-{}", uuid::Uuid::new_v4()));
        let dl = base.join("dl");
        let st = base.join("stage");
        let upload_id = format!("up_{}", uuid::Uuid::new_v4().simple());

        // 构造真实两片：第 0 片严格 4 MiB，第 1 片 10 字节
        let part0 = vec![0x41u8; CHUNK_SIZE_BYTES];
        let part1 = b"rhinelink!".to_vec();
        let total = (part0.len() + part1.len()) as u64;

        // 1. total_chunks=4096 配 total_size=0（垃圾 staging 攻击）必须拒绝
        assert!(validate_chunk_geometry(0, MAX_TOTAL_CHUNKS, 0, 0).is_err());
        // 2. 非尾分片不足 4 MiB 必须拒绝
        assert!(validate_chunk_geometry(0, 2, total, 16).is_err());
        // 3. 尾分片字节数与剩余大小不符必须拒绝
        assert!(validate_chunk_geometry(1, 2, total, 5).is_err());

        // 4. 空 SHA-256 必须拒绝
        let mut empty_sha = mk_meta(&upload_id, "demo.txt", 0, 2, total, &part0, "k1");
        empty_sha.chunk_sha256 = String::new();
        assert!(handle_chunk_upload_in(&empty_sha, &part0, &dl, &st, 1000).is_err());

        // 5. 合法首片建立 manifest
        let r0 = handle_chunk_upload_in(
            &mk_meta(&upload_id, "../evil/demo.txt", 0, 2, total, &part0, "k1"),
            &part0,
            &dl,
            &st,
            1000,
        )
        .expect("chunk 0");
        assert!(!r0.completed);

        // 6. 篡改 filename / client_key_id / total_chunks 必须全部拒绝（防状态污染）
        assert!(handle_chunk_upload_in(
            &mk_meta(&upload_id, "other.txt", 1, 2, total, &part1, "k1"),
            &part1,
            &dl,
            &st,
            1001,
        )
        .is_err());
        assert!(handle_chunk_upload_in(
            &mk_meta(&upload_id, "demo.txt", 1, 2, total, &part1, "attacker_k2"),
            &part1,
            &dl,
            &st,
            1001,
        )
        .is_err());

        // 7. 合法尾片触发原子合并与清理 staging
        let r1 = handle_chunk_upload_in(
            &mk_meta(&upload_id, "../evil/demo.txt", 1, 2, total, &part1, "k1"),
            &part1,
            &dl,
            &st,
            1002,
        )
        .expect("chunk 1");
        assert!(r1.completed);
        let saved = PathBuf::from(r1.saved_path.unwrap());
        assert_eq!(saved.file_name().unwrap(), "demo.txt");
        let merged = fs::read(&saved).unwrap();
        assert_eq!(merged.len(), total as usize);
        assert_eq!(&merged[CHUNK_SIZE_BYTES..], b"rhinelink!");
        assert!(!st.join(&upload_id).exists());

        // 8. TTL 过期清理测试
        let stale_id = format!("stale_{}", uuid::Uuid::new_v4().simple());
        handle_chunk_upload_in(
            &mk_meta(&stale_id, "a.bin", 0, 2, total, &part0, "k1"),
            &part0,
            &dl,
            &st,
            1000,
        )
        .unwrap();
        assert_eq!(cleanup_expired_staging(&st, 1000 + STAGING_TTL_SECS + 10), 1);
        assert!(!st.join(&stale_id).exists());

        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn download_path_traversal_is_blocked() {
        let base = std::env::temp_dir().join(format!("rl-dl-{}", uuid::Uuid::new_v4()));
        let allowed = base.join("allowed");
        let secret = base.join("secret.txt");
        fs::create_dir_all(&allowed).unwrap();
        let ok_file = allowed.join("ok.txt");
        fs::write(&ok_file, "ok").unwrap();
        fs::write(&secret, "secret").unwrap();

        assert!(resolve_safe_download_path(ok_file.to_str().unwrap(), &[allowed.clone()]).is_ok());
        assert!(resolve_safe_download_path(secret.to_str().unwrap(), &[allowed.clone()]).is_err());
        // 拦截 UNC / SMB 与 Win32 设备路径（防 Net-NTLMv2 SSRF）
        assert!(resolve_safe_download_path(r"\\192.168.1.99\share\leak.txt", &[allowed.clone()]).is_err());
        assert!(resolve_safe_download_path(r"\\.\pipe\something", &[allowed.clone()]).is_err());
        assert!(resolve_safe_download_path(r"\\?\C:\Windows\win.ini", &[allowed]).is_err());

        // sanitize_filename 防 Windows 保留设备名、尾部点号和控制字符
        assert_eq!(sanitize_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_filename("nul"), "_nul");
        assert_eq!(sanitize_filename("report.pdf...  "), "report.pdf");
        assert_eq!(sanitize_filename("a\r\nb\0.txt"), "ab.txt");

        let _ = fs::remove_dir_all(base);
    }
}
