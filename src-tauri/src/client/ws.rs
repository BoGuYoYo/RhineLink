use crate::agent::ws::{
    validate_ws_message_bounds, WsMessage, WsRateLimiter, MAX_WS_MESSAGE_BYTES,
    WS_MAX_CONSECUTIVE_PARSE_ERRORS, WS_MAX_MSGS_PER_WINDOW, WS_RATE_WINDOW,
};
use crate::client::agent_client::AgentClient;
use crate::clipboard::ClipboardSyncHandle;
use futures_util::{SinkExt, StreamExt};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;
use tokio_tungstenite::connect_async_with_config;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

const WS_CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const WS_PONG_TIMEOUT: Duration = Duration::from_secs(45);

pub struct ClientWsController {
    stop_tx: Mutex<Option<oneshot::Sender<()>>>,
}

impl Default for ClientWsController {
    fn default() -> Self {
        Self {
            stop_tx: Mutex::new(None),
        }
    }
}

impl ClientWsController {
    pub fn disconnect(&self) {
        let mut guard = self.stop_tx.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = guard.take() {
            let _ = tx.send(());
        }
    }

    /// 连接至 Host Agent `/v1/ws`，强制消息大小上限、全帧速率限制、Pong 活性检测、退避重连与可立即取消的建连
    pub fn connect(
        &self,
        agent_client: AgentClient,
        host_ip: String,
        port: u16,
        clipboard: Arc<ClipboardSyncHandle>,
        clipboard_mode: String,
        app_handle: Option<AppHandle>,
    ) {
        self.disconnect();
        let (stop_tx, mut stop_rx) = oneshot::channel::<()>();
        {
            let mut guard = self.stop_tx.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some(stop_tx);
        }

        tokio::spawn(async move {
            let mut local_clip_rx = clipboard.subscribe_local();
            let mut ws_cfg = WebSocketConfig::default();
            ws_cfg.max_message_size = Some(MAX_WS_MESSAGE_BYTES);
            ws_cfg.max_frame_size = Some(MAX_WS_MESSAGE_BYTES);

            let mut backoff_secs: u64 = 2;

            loop {
                let url = match agent_client.signed_ws_url(&host_ip, port) {
                    Ok(u) => u,
                    Err(e) => {
                        tracing::warn!("拒绝建立到非法地址 {host_ip}:{port} 的 WS 连接: {e}");
                        return;
                    }
                };

                let connect_res = tokio::select! {
                    _ = &mut stop_rx => return,
                    res = tokio::time::timeout(
                        WS_CONNECT_TIMEOUT,
                        connect_async_with_config(&url, Some(ws_cfg), false),
                    ) => res,
                };

                match connect_res {
                    Ok(Ok((ws_stream, _))) => {
                        backoff_secs = 2;
                        tracing::info!("已建立到 {host_ip}:{port} 的控制通道 WebSocket");
                        let (mut sink, mut stream) = ws_stream.split();
                        let mut ping_interval = tokio::time::interval(Duration::from_secs(15));
                        let mut limiter =
                            WsRateLimiter::new(WS_RATE_WINDOW, WS_MAX_MSGS_PER_WINDOW);
                        let mut consecutive_errors: u32 = 0;
                        let mut last_activity = Instant::now();

                        loop {
                            tokio::select! {
                                _ = &mut stop_rx => {
                                    let _ = sink.close().await;
                                    return;
                                }
                                _ = ping_interval.tick() => {
                                    if last_activity.elapsed() > WS_PONG_TIMEOUT {
                                        tracing::warn!("控制通道 WS 心跳超时（>{}s 无响应），触发重连", WS_PONG_TIMEOUT.as_secs());
                                        let _ = sink.close().await;
                                        break;
                                    }
                                    let ping = WsMessage::Ping { t: chrono::Utc::now().timestamp_millis() };
                                    if let Ok(txt) = serde_json::to_string(&ping) {
                                        if sink.send(Message::Text(txt.into())).await.is_err() {
                                            break;
                                        }
                                    }
                                }
                                clip_res = local_clip_rx.recv() => {
                                    match clip_res {
                                        Ok(msg) => {
                                            if clipboard_mode == "both" || clipboard_mode == "to_host" {
                                                if let Ok(txt) = serde_json::to_string(&msg) {
                                                    if txt.len() <= MAX_WS_MESSAGE_BYTES
                                                        && sink.send(Message::Text(txt.into())).await.is_err()
                                                    {
                                                        break;
                                                    }
                                                }
                                            }
                                        }
                                        Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                                            tracing::warn!("本地剪贴板广播队列滞后丢弃 {n} 条");
                                        }
                                        Err(_) => break,
                                    }
                                }
                                frame = stream.next() => {
                                    match frame {
                                        Some(Ok(msg)) => {
                                            // 对所有帧类型（含 Binary/Ping/Pong）统一限速，防非文本帧洪泛
                                            if !limiter.allow(Instant::now()) {
                                                tracing::warn!("远程 WS 触发速率上限，断开重连");
                                                let _ = sink.close().await;
                                                break;
                                            }
                                            last_activity = Instant::now();

                                            match msg {
                                                Message::Text(text) => {
                                                    if text.len() > MAX_WS_MESSAGE_BYTES {
                                                        tracing::warn!("远程 WS 收到超长文本帧，断开重连");
                                                        let _ = sink.close().await;
                                                        break;
                                                    }
                                                    match serde_json::from_str::<WsMessage>(&text) {
                                                        Ok(parsed) => {
                                                            if validate_ws_message_bounds(&parsed).is_err() {
                                                                consecutive_errors += 1;
                                                                if consecutive_errors >= WS_MAX_CONSECUTIVE_PARSE_ERRORS {
                                                                    let _ = sink.close().await;
                                                                    break;
                                                                }
                                                                continue;
                                                            }
                                                            consecutive_errors = 0;
                                                            match parsed {
                                                                WsMessage::Clipboard { seq, format, data, hash } => {
                                                                    if clipboard_mode == "both" || clipboard_mode == "from_host" {
                                                                        let clip = clipboard.clone();
                                                                        let _ = tokio::task::spawn_blocking(move || {
                                                                            clip.apply_remote_update(&format, &data, &hash, seq);
                                                                        })
                                                                        .await;
                                                                    }
                                                                }
                                                                WsMessage::Status { .. } => {
                                                                    if let Some(app) = &app_handle {
                                                                        let _ = app.emit("session://remote-status", &parsed);
                                                                    }
                                                                }
                                                                WsMessage::Notify { .. } => {
                                                                    if let Some(app) = &app_handle {
                                                                        let _ = app.emit("session://notify", &parsed);
                                                                    }
                                                                }
                                                                WsMessage::Pong { .. } | WsMessage::Ping { .. } => {}
                                                            }
                                                        }
                                                        Err(_) => {
                                                            consecutive_errors += 1;
                                                            if consecutive_errors >= WS_MAX_CONSECUTIVE_PARSE_ERRORS {
                                                                let _ = sink.close().await;
                                                                break;
                                                            }
                                                        }
                                                    }
                                                }
                                                Message::Binary(_) => {
                                                    consecutive_errors += 1;
                                                    if consecutive_errors >= WS_MAX_CONSECUTIVE_PARSE_ERRORS {
                                                        let _ = sink.close().await;
                                                        break;
                                                    }
                                                }
                                                Message::Close(_) => break,
                                                Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
                                            }
                                        }
                                        Some(Err(_)) | None => break,
                                    }
                                }
                            }
                        }
                    }
                    Ok(Err(tokio_tungstenite::tungstenite::Error::Http(resp)))
                        if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 =>
                    {
                        tracing::warn!(
                            "控制通道 WS 鉴权被拒绝 (HTTP {})，停止重连直到重新建立互信",
                            resp.status()
                        );
                        return;
                    }
                    Ok(Err(e)) => {
                        tracing::debug!(
                            "WS 连接 {host_ip}:{port} 失败，{backoff_secs} 秒后重连: {e}"
                        );
                    }
                    Err(_) => {
                        tracing::debug!(
                            "WS 连接 {host_ip}:{port} 超时，{backoff_secs} 秒后重连"
                        );
                    }
                }

                tokio::select! {
                    _ = &mut stop_rx => return,
                    _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                }
                backoff_secs = (backoff_secs * 2).min(15);
            }
        });
    }
}
