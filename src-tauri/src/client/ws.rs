use crate::agent::ws::{
    validate_ws_message_bounds, WsMessage, WsRateLimiter, MAX_WS_MESSAGE_BYTES,
    WS_MAX_CONSECUTIVE_PARSE_ERRORS, WS_MAX_MSGS_PER_WINDOW, WS_RATE_WINDOW,
};
use crate::client::agent_client::AgentClient;
use crate::clipboard::ClipboardSyncHandle;
use futures_util::{SinkExt, StreamExt};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;
use tokio_tungstenite::connect_async_with_config;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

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
        if let Ok(mut guard) = self.stop_tx.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(());
            }
        }
    }

    /// 连接至 Host Agent `/v1/ws`，强制消息大小上限、速率限制、自动重连并双向同步剪贴板与状态消息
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
        if let Ok(mut guard) = self.stop_tx.lock() {
            *guard = Some(stop_tx);
        }

        tokio::spawn(async move {
            let mut local_clip_rx = clipboard.subscribe_local();
            let mut ws_cfg = WebSocketConfig::default();
            ws_cfg.max_message_size = Some(MAX_WS_MESSAGE_BYTES);
            ws_cfg.max_frame_size = Some(MAX_WS_MESSAGE_BYTES);

            loop {
                let url = agent_client.signed_ws_url(&host_ip, port);
                match connect_async_with_config(&url, Some(ws_cfg), false).await {
                    Ok((ws_stream, _)) => {
                        tracing::info!("已建立到 {host_ip}:{port} 的控制通道 WebSocket");
                        let (mut sink, mut stream) = ws_stream.split();
                        let mut ping_interval =
                            tokio::time::interval(std::time::Duration::from_secs(15));
                        let mut limiter = WsRateLimiter::new(WS_RATE_WINDOW, WS_MAX_MSGS_PER_WINDOW);
                        let mut consecutive_errors: u32 = 0;

                        loop {
                            tokio::select! {
                                _ = &mut stop_rx => {
                                    let _ = sink.close().await;
                                    return;
                                }
                                _ = ping_interval.tick() => {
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
                                        Some(Ok(Message::Text(text))) => {
                                            if text.len() > MAX_WS_MESSAGE_BYTES || !limiter.allow(Instant::now()) {
                                                tracing::warn!("远程 WS 触发大小或速率上限，断开重连");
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
                                                                clipboard.apply_remote_update(&format, &data, &hash, seq);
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
                                        Some(Ok(Message::Close(_))) | None => break,
                                        Some(Err(_)) => break,
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    Err(e) => {
                        tracing::debug!("WS 连接 {host_ip}:{port} 失败，3 秒后重连: {e}");
                    }
                }

                tokio::select! {
                    _ = &mut stop_rx => return,
                    _ = tokio::time::sleep(std::time::Duration::from_secs(3)) => {}
                }
            }
        });
    }
}
