use crate::agent::ws::WsMessage;
use arboard::{Clipboard, ImageData};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use image::{ImageFormat, RgbaImage};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

pub const MAX_TEXT_BYTES: usize = 1024 * 1024; // 1MB
pub const MAX_IMAGE_PNG_BYTES: usize = 10 * 1024 * 1024; // 10MB 压缩后
pub const MAX_IMAGE_WIDTH: u32 = 8192;
pub const MAX_IMAGE_HEIGHT: u32 = 8192;
pub const MAX_IMAGE_PIXELS: u64 = 16_777_216; // 16MP (解压后 RGBA 上限 64MB)

/// 在真正解码像素缓冲区前，零分配校验 PNG 签名与 IHDR 宽高及总像素数，防止解压炸弹（PNG bomb）
pub fn validate_png_header(png_bytes: &[u8]) -> Result<(u32, u32), String> {
    if png_bytes.len() > MAX_IMAGE_PNG_BYTES {
        return Err(format!("PNG 大小超出上限 ({MAX_IMAGE_PNG_BYTES} 字节)"));
    }
    if png_bytes.len() < 24 {
        return Err("PNG 数据过短，无法解析 IHDR".to_string());
    }
    const PNG_SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if png_bytes[0..8] != PNG_SIG {
        return Err("无效的 PNG 文件头签名".to_string());
    }
    if &png_bytes[12..16] != b"IHDR" {
        return Err("PNG 首个数据块不是 IHDR".to_string());
    }
    let width = u32::from_be_bytes([png_bytes[16], png_bytes[17], png_bytes[18], png_bytes[19]]);
    let height = u32::from_be_bytes([png_bytes[20], png_bytes[21], png_bytes[22], png_bytes[23]]);
    if width == 0 || height == 0 {
        return Err("PNG 尺寸不能为 0".to_string());
    }
    if width > MAX_IMAGE_WIDTH || height > MAX_IMAGE_HEIGHT {
        return Err(format!(
            "PNG 尺寸 {width}x{height} 超出最大限制 ({MAX_IMAGE_WIDTH}x{MAX_IMAGE_HEIGHT})"
        ));
    }
    let pixels = (width as u64).saturating_mul(height as u64);
    if pixels > MAX_IMAGE_PIXELS {
        return Err(format!(
            "PNG 总像素数 {pixels} 超出防解压炸弹上限 ({MAX_IMAGE_PIXELS})"
        ));
    }
    Ok((width, height))
}

pub struct ClipboardSyncHandle {
    active: AtomicBool,
    seq: AtomicU64,
    last_hash: Mutex<String>,
    tx: broadcast::Sender<WsMessage>,
}

impl ClipboardSyncHandle {
    pub fn new(shared_tx: Option<broadcast::Sender<WsMessage>>) -> Arc<Self> {
        let tx = shared_tx.unwrap_or_else(|| broadcast::channel(32).0);
        let handle = Arc::new(Self {
            active: AtomicBool::new(false),
            seq: AtomicU64::new(1),
            last_hash: Mutex::new(String::new()),
            tx,
        });
        Self::spawn_watcher(handle.clone());
        handle
    }

    pub fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::Relaxed);
    }

    pub fn subscribe_local(&self) -> broadcast::Receiver<WsMessage> {
        self.tx.subscribe()
    }

    /// 收到对端发来的剪贴板内容时写入本地，并记录 hash 防止触发回环广播
    pub fn apply_remote_update(&self, format: &str, data: &str, hash: &str, _seq: u64) {
        let effective_hash = if hash.is_empty() {
            hex::encode(Sha256::digest(data.as_bytes()))
        } else {
            hash.to_string()
        };

        {
            let mut last = self.last_hash.lock().unwrap();
            if *last == effective_hash {
                return;
            }
            *last = effective_hash;
        }

        let Ok(mut cb) = Clipboard::new() else {
            return;
        };

        match format {
            "text" => {
                if data.len() <= MAX_TEXT_BYTES {
                    let _ = cb.set_text(data.to_string());
                } else {
                    tracing::warn!("忽略超长远程剪贴板文本 ({} bytes)", data.len());
                }
            }
            "image/png" => {
                // 先按 Base64 长度快速拒绝超大图片，再校验 PNG IHDR 宽高像素，最后才解码像素
                let max_b64_len = (MAX_IMAGE_PNG_BYTES / 3 + 2) * 4;
                if data.len() > max_b64_len {
                    tracing::warn!("忽略超大远程剪贴板 PNG Base64 ({} bytes)", data.len());
                    return;
                }
                let Ok(png_bytes) = B64.decode(data) else {
                    return;
                };
                if let Err(reason) = validate_png_header(&png_bytes) {
                    tracing::warn!("拦截异常远程剪贴板 PNG: {reason}");
                    return;
                }
                if let Ok(img) = image::load_from_memory_with_format(&png_bytes, ImageFormat::Png) {
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    if w <= MAX_IMAGE_WIDTH
                        && h <= MAX_IMAGE_HEIGHT
                        && (w as u64) * (h as u64) <= MAX_IMAGE_PIXELS
                    {
                        let _ = cb.set_image(ImageData {
                            width: w as usize,
                            height: h as usize,
                            bytes: Cow::Owned(rgba.into_raw()),
                        });
                    }
                }
            }
            _ => {}
        }
    }

    fn spawn_watcher(handle: Arc<Self>) {
        std::thread::spawn(move || {
            let mut last_seq_num: u32 = current_clipboard_seq_num();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(350));
                if !handle.active.load(Ordering::Relaxed) {
                    last_seq_num = current_clipboard_seq_num();
                    continue;
                }

                let seq_num = current_clipboard_seq_num();
                if seq_num != 0 && seq_num == last_seq_num {
                    continue;
                }
                last_seq_num = seq_num;

                let Ok(mut cb) = Clipboard::new() else {
                    continue;
                };

                if let Ok(text) = cb.get_text() {
                    if !text.is_empty() && text.len() <= MAX_TEXT_BYTES {
                        let hash = hex::encode(Sha256::digest(text.as_bytes()));
                        let changed = {
                            let mut last = handle.last_hash.lock().unwrap();
                            if *last != hash {
                                *last = hash.clone();
                                true
                            } else {
                                false
                            }
                        };
                        if changed {
                            let seq = handle.seq.fetch_add(1, Ordering::Relaxed);
                            let _ = handle.tx.send(WsMessage::Clipboard {
                                seq,
                                format: "text".to_string(),
                                data: text,
                                hash,
                            });
                        }
                        continue;
                    }
                }

                if let Ok(img) = cb.get_image() {
                    let w = img.width as u32;
                    let h = img.height as u32;
                    if w > MAX_IMAGE_WIDTH
                        || h > MAX_IMAGE_HEIGHT
                        || (w as u64).saturating_mul(h as u64) > MAX_IMAGE_PIXELS
                    {
                        continue;
                    }
                    if let Some(rgba) = RgbaImage::from_raw(w, h, img.bytes.into_owned()) {
                        let mut png_buf = Cursor::new(Vec::new());
                        if rgba.write_to(&mut png_buf, ImageFormat::Png).is_ok() {
                            let bytes = png_buf.into_inner();
                            if bytes.len() <= MAX_IMAGE_PNG_BYTES {
                                let hash = hex::encode(Sha256::digest(&bytes));
                                let changed = {
                                    let mut last = handle.last_hash.lock().unwrap();
                                    if *last != hash {
                                        *last = hash.clone();
                                        true
                                    } else {
                                        false
                                    }
                                };
                                if changed {
                                    let seq = handle.seq.fetch_add(1, Ordering::Relaxed);
                                    let _ = handle.tx.send(WsMessage::Clipboard {
                                        seq,
                                        format: "image/png".to_string(),
                                        data: B64.encode(bytes),
                                        hash,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        });
    }
}

#[cfg(windows)]
fn current_clipboard_seq_num() -> u32 {
    unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

#[cfg(not(windows))]
fn current_clipboard_seq_num() -> u32 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_png_ihdr(w: u32, h: u32) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]); // PNG sig
        buf.extend_from_slice(&13u32.to_be_bytes()); // IHDR len
        buf.extend_from_slice(b"IHDR");
        buf.extend_from_slice(&w.to_be_bytes());
        buf.extend_from_slice(&h.to_be_bytes());
        buf.extend_from_slice(&[8, 6, 0, 0, 0]);
        buf
    }

    #[test]
    fn png_header_blocks_decompression_bombs() {
        assert_eq!(validate_png_header(&fake_png_ihdr(1920, 1080)).unwrap(), (1920, 1080));
        // 超过单边 8192 上限
        assert!(validate_png_header(&fake_png_ihdr(16384, 100)).is_err());
        // 合法单边但总像素 8000x8000 = 64MP > 16MP 上限（解压炸弹）
        assert!(validate_png_header(&fake_png_ihdr(8000, 8000)).is_err());
        // 0 尺寸或非法签名
        assert!(validate_png_header(&fake_png_ihdr(0, 100)).is_err());
        assert!(validate_png_header(b"not a png at all 1234567890").is_err());
    }
}
