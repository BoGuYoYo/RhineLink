use axum::extract::ws::{CloseFrame, Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

/// WebSocket 单条消息硬上限：14 MiB（足以容纳 10MB PNG 的 Base64 + JSON 封装）
pub const MAX_WS_MESSAGE_BYTES: usize = 14 * 1024 * 1024;
pub const WS_RATE_WINDOW: Duration = Duration::from_secs(10);
pub const WS_MAX_MSGS_PER_WINDOW: usize = 60;
pub const WS_MAX_CONSECUTIVE_PARSE_ERRORS: u32 = 5;

static BROADCAST_LAGGED_TOTAL: AtomicU64 = AtomicU64::new(0);

pub fn broadcast_lagged_count() -> u64 {
    BROADCAST_LAGGED_TOTAL.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsMessage {
    Clipboard {
        seq: u64,
        /// "text" | "image/png"
        format: String,
        data: String,
        #[serde(default)]
        hash: String,
    },
    Status {
        streaming: bool,
        #[serde(default)]
        app: Option<String>,
        #[serde(default)]
        gpu: Option<f32>,
        #[serde(default)]
        encoder_ms: Option<f32>,
    },
    Notify {
        /// "info" | "warn" | "error"
        level: String,
        text: String,
    },
    Ping {
        t: i64,
    },
    Pong {
        t: i64,
    },
}

pub struct WsRateLimiter {
    timestamps: VecDeque<Instant>,
    window: Duration,
    max_events: usize,
}

impl WsRateLimiter {
    pub fn new(window: Duration, max_events: usize) -> Self {
        Self {
            timestamps: VecDeque::with_capacity(max_events + 1),
            window,
            max_events,
        }
    }

    pub fn allow(&mut self, now: Instant) -> bool {
        while let Some(&front) = self.timestamps.front() {
            if now.duration_since(front) >= self.window {
                self.timestamps.pop_front();
            } else {
                break;
            }
        }
        if self.timestamps.len() >= self.max_events {
            return false;
        }
        self.timestamps.push_back(now);
        true
    }
}

pub fn validate_ws_message_bounds(msg: &WsMessage) -> Result<(), &'static str> {
    match msg {
        WsMessage::Clipboard { format, data, .. } => match format.as_str() {
            "text" if data.len() > 1024 * 1024 => Err("剪贴板文本超过 1MB 上限"),
            "image/png" if data.len() > MAX_WS_MESSAGE_BYTES => Err("剪贴板图片消息超过大小上限"),
            "text" | "image/png" => Ok(()),
            _ => Err("不支持的剪贴板格式"),
        },
        WsMessage::Notify { text, .. } if text.len() > 4096 => Err("通知文本过长"),
        _ => Ok(()),
    }
}

pub async fn handle_agent_ws(
    socket: WebSocket,
    tx: broadcast::Sender<WsMessage>,
    on_remote_clipboard: impl Fn(String, String, String, u64) + Send + Sync + 'static,
) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = tx.subscribe();

    let (close_tx, mut close_rx) = tokio::sync::oneshot::channel::<CloseFrame>();

    let send_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                frame = &mut close_rx => {
                    if let Ok(cf) = frame {
                        let _ = sender.send(Message::Close(Some(cf))).await;
                    }
                    break;
                }
                recv = rx.recv() => {
                    match recv {
                        Ok(msg) => {
                            if let Ok(json) = serde_json::to_string(&msg) {
                                if json.len() <= MAX_WS_MESSAGE_BYTES
                                    && sender.send(Message::Text(json.into())).await.is_err()
                                {
                                    break;
                                }
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(skipped)) => {
                            let total = BROADCAST_LAGGED_TOTAL.fetch_add(skipped, Ordering::Relaxed) + skipped;
                            tracing::warn!("WS 广播出现背压丢弃 {skipped} 条消息（累计 {total}）");
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    });

    let tx_reply = tx.clone();
    let recv_task = tokio::spawn(async move {
        let mut limiter = WsRateLimiter::new(WS_RATE_WINDOW, WS_MAX_MSGS_PER_WINDOW);
        let mut consecutive_errors: u32 = 0;

        while let Some(frame_res) = receiver.next().await {
            let Ok(frame) = frame_res else {
                break;
            };

            if !limiter.allow(Instant::now()) {
                tracing::warn!("WS 连接触发消息速率限制，主动断开");
                let _ = close_tx.send(CloseFrame {
                    code: 1008,
                    reason: "rate limit exceeded".into(),
                });
                break;
            }

            match frame {
                Message::Text(text) => {
                    if text.len() > MAX_WS_MESSAGE_BYTES {
                        tracing::warn!("WS 收到超长文本帧（{} bytes），主动断开", text.len());
                        let _ = close_tx.send(CloseFrame {
                            code: 1009,
                            reason: "message too big".into(),
                        });
                        break;
                    }
                    match serde_json::from_str::<WsMessage>(&text) {
                        Ok(parsed) => {
                            if let Err(reason) = validate_ws_message_bounds(&parsed) {
                                consecutive_errors += 1;
                                tracing::warn!("WS 消息超界被丢弃: {reason}");
                                if consecutive_errors >= WS_MAX_CONSECUTIVE_PARSE_ERRORS {
                                    let _ = close_tx.send(CloseFrame {
                                        code: 1008,
                                        reason: "repeated invalid messages".into(),
                                    });
                                    break;
                                }
                                continue;
                            }
                            consecutive_errors = 0;
                            match parsed {
                                WsMessage::Ping { t } => {
                                    let _ = tx_reply.send(WsMessage::Pong { t });
                                }
                                WsMessage::Clipboard {
                                    seq,
                                    format,
                                    data,
                                    hash,
                                } => {
                                    on_remote_clipboard(format, data, hash, seq);
                                }
                                other => {
                                    let _ = tx_reply.send(other);
                                }
                            }
                        }
                        Err(e) => {
                            consecutive_errors += 1;
                            tracing::warn!(
                                "WS JSON 解析失败（连续第 {consecutive_errors} 次）: {e}"
                            );
                            if consecutive_errors >= WS_MAX_CONSECUTIVE_PARSE_ERRORS {
                                tracing::warn!("WS 连续解析失败达到阈值，主动断开连接");
                                let _ = close_tx.send(CloseFrame {
                                    code: 1008,
                                    reason: "too many malformed messages".into(),
                                });
                                break;
                            }
                        }
                    }
                }
                Message::Binary(b) => {
                    tracing::warn!("WS 不接受非 JSON 二进制帧（{} bytes）", b.len());
                    consecutive_errors += 1;
                    if consecutive_errors >= WS_MAX_CONSECUTIVE_PARSE_ERRORS {
                        let _ = close_tx.send(CloseFrame {
                            code: 1003,
                            reason: "binary frames not supported".into(),
                        });
                        break;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
    });

    tokio::select! {
        _ = send_task => {},
        _ = recv_task => {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ws_rate_limiter_enforces_window() {
        let mut rl = WsRateLimiter::new(Duration::from_secs(10), 3);
        let t0 = Instant::now();
        assert!(rl.allow(t0));
        assert!(rl.allow(t0 + Duration::from_secs(1)));
        assert!(rl.allow(t0 + Duration::from_secs(2)));
        assert!(!rl.allow(t0 + Duration::from_secs(3)));
        assert!(rl.allow(t0 + Duration::from_secs(11)));
    }

    #[test]
    fn ws_bounds_rejects_oversized_clipboard_text() {
        let huge = WsMessage::Clipboard {
            seq: 1,
            format: "text".to_string(),
            data: "a".repeat(1024 * 1024 + 10),
            hash: String::new(),
        };
        assert!(validate_ws_message_bounds(&huge).is_err());
    }
}
