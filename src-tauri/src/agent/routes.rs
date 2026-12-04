use crate::agent::auth::{
    compute_trust_code, validate_public_key_and_id, verify_signed_request, AuthHeaders,
    DeviceIdentity, NonceReplayGuard, SIGNED_EXTRA_HEADERS,
};
use crate::agent::ws::{handle_agent_ws, WsMessage, MAX_WS_MESSAGE_BYTES};
use crate::clipboard::ClipboardSyncHandle;
use crate::config::{expand_env_path, save_config, AppConfig, TrustedPeer};
use crate::display::{enumerate_displays, DisplayInfo};
use crate::elevate::{run_or_elevate, ElevatedTask};
use crate::paths::{detect_all_tools, sunshine_config_dir};
use crate::power::{execute_power_action, PowerAction};
use crate::sunshine::api::SunshineClient;
use crate::sunshine::installer::query_sunshine_service;
use crate::sunshine::load_sunshine_password;
use crate::tailscale::{is_tailscale_ip, AgentHelloInfo};
use crate::transfer::{
    handle_chunk_upload, resolve_safe_download_path, ChunkUploadMeta, CHUNK_SIZE_BYTES,
};
use crate::wol::{get_primary_mac_address, send_wol_packet};
use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, Extension, Path as AxumPath, Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use tauri::{AppHandle, Emitter};
use tokio::sync::broadcast;

pub const TRUST_REQUEST_TTL_SECS: i64 = 300; // 5 分钟过期
pub const MAX_PENDING_TRUSTS: usize = 16;
pub const TRUST_RATE_WINDOW_SECS: i64 = 300;
pub const TRUST_RATE_MAX_PER_IP: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingTrustRequest {
    pub request_id: String,
    pub key_id: String,
    pub client_name: String,
    pub public_key_b64: String,
    pub verification_code: String,
    pub requested_at: String,
    pub requested_at_ts: i64,
    pub expires_at_ts: i64,
    pub remote_ip: String,
}

#[derive(Clone)]
pub struct AgentState {
    pub config: Arc<RwLock<AppConfig>>,
    pub identity: Arc<DeviceIdentity>,
    pub replay_guard: Arc<NonceReplayGuard>,
    /// 以 request_id 为主键，避免同一 key_id 的新请求覆盖旧请求
    pub pending_trusts: Arc<RwLock<HashMap<String, PendingTrustRequest>>>,
    /// 按远程 IP 记录最近互信请求时间戳，防止公开接口被刷爆弹窗
    pub trust_rate_limit: Arc<RwLock<HashMap<IpAddr, VecDeque<i64>>>>,
    pub ws_tx: broadcast::Sender<WsMessage>,
    pub clipboard: Arc<ClipboardSyncHandle>,
    pub app_handle: Option<AppHandle>,
}

pub fn prune_expired_trusts(map: &mut HashMap<String, PendingTrustRequest>, now_ts: i64) {
    map.retain(|_, req| now_ts <= req.expires_at_ts);
}

pub fn build_router(state: AgentState) -> Router {
    let public = Router::new()
        .route("/v1/hello", get(hello_handler))
        .route("/v1/trust/request", post(trust_request_handler))
        .route("/v1/trust/status", get(trust_status_handler));

    let authed = Router::new()
        .route("/v1/sunshine/pin", post(sunshine_pin_handler))
        .route("/v1/sunshine/apps", get(sunshine_apps_handler))
        .route("/v1/displays", get(displays_handler))
        .route("/v1/displays/select", post(select_display_handler))
        .route("/v1/power/{action}", post(power_handler))
        .route("/v1/files/upload", post(file_upload_handler))
        .route("/v1/files/download", get(file_download_handler))
        .route("/v1/wol", post(wol_handler))
        .route("/v1/diagnostics", get(host_diagnostics_handler))
        .route("/v1/ws", get(ws_handler))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            ed25519_auth_middleware,
        ));

    Router::new()
        .merge(public)
        .merge(authed)
        .layer(middleware::from_fn(tailscale_ip_guard))
        .with_state(state)
}

/// 网络层安全守卫：拒绝非 Tailscale 100.64.0.0/10（及本机回环调试）来源
async fn tailscale_ip_guard(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let ip = addr.ip();
    if !is_tailscale_ip(ip) && !ip.is_loopback() {
        tracing::warn!("拒绝非 Tailscale 网段访问 Agent: {ip}");
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "仅允许 Tailscale 内网设备访问" })),
        )
            .into_response();
    }
    next.run(req).await
}

/// Ed25519 请求签名验证中间件：
/// 覆盖完整 URI（path + query）、规范化上传/控制头（X-Upload-*/X-Chunk-*/X-Total-*）与 Body。
async fn ed25519_auth_middleware(
    State(state): State<AgentState>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let method = req.method().as_str().to_string();
    let path_and_query = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str().to_string())
        .unwrap_or_else(|| req.uri().path().to_string());
    let query = req.uri().query().unwrap_or("").to_string();
    let headers = req.headers().clone();

    let (mut parts, body) = req.into_parts();
    // 严格限制单个请求体不大于分片上限（4MB + 少量开销）
    let body_bytes = match to_bytes(body, CHUNK_SIZE_BYTES + 64 * 1024).await {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(serde_json::json!({ "error": format!("请求体过大: {e}") })),
            )
                .into_response();
        }
    };

    let auth_headers = match extract_auth_headers(&headers, &query) {
        Some(h) => h,
        None => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "缺少 X-RL-* 鉴权签名头" })),
            )
                .into_response();
        }
    };

    let extra_signed_headers = extract_signed_extra_headers(&headers);
    let trusted = state
        .config
        .read()
        .map(|c| c.trusted_clients.clone())
        .unwrap_or_default();
    let now = Utc::now().timestamp();

    let verified_peer = match verify_signed_request(
        &trusted,
        &state.replay_guard,
        &method,
        &path_and_query,
        &extra_signed_headers,
        &body_bytes,
        &auth_headers,
        now,
    ) {
        Ok(peer) => peer,
        Err(e) => {
            tracing::warn!("Agent 鉴权拒绝 ({method} {path_and_query}): {e}");
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };

    parts.extensions.insert(verified_peer);
    let rebuilt = Request::from_parts(parts, Body::from(body_bytes));
    next.run(rebuilt).await
}

fn extract_signed_extra_headers(headers: &HeaderMap) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for &name in SIGNED_EXTRA_HEADERS {
        if let Some(val) = headers.get(name).and_then(|v| v.to_str().ok()) {
            map.insert(name.to_string(), val.to_string());
        }
    }
    map
}

fn extract_auth_headers(headers: &HeaderMap, query: &str) -> Option<AuthHeaders> {
    let from_header = || -> Option<AuthHeaders> {
        let key_id = headers.get("X-RL-Key")?.to_str().ok()?.to_string();
        let ts: i64 = headers.get("X-RL-Ts")?.to_str().ok()?.parse().ok()?;
        let nonce = headers.get("X-RL-Nonce")?.to_str().ok()?.to_string();
        let sig = headers.get("X-RL-Sig")?.to_str().ok()?.to_string();
        Some(AuthHeaders {
            key_id,
            ts,
            nonce,
            sig,
        })
    };

    if let Some(h) = from_header() {
        return Some(h);
    }

    // WebSocket 握手支持 query 参数签名
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(k, url_decode_simple(v));
        }
    }
    let key_id = map.get("rl_key")?.clone();
    let ts: i64 = map.get("rl_ts")?.parse().ok()?;
    let nonce = map.get("rl_nonce")?.clone();
    let sig = map.get("rl_sig")?.clone();
    Some(AuthHeaders {
        key_id,
        ts,
        nonce,
        sig,
    })
}

fn url_decode_simple(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

#[derive(Deserialize)]
struct HelloQuery {
    key_id: Option<String>,
}

/// 最小化信息暴露：未互信客户端仅返回基础识别信息，MAC/GPU/Sunshine 详情仅对已互信设备或显式配置开启者可见
async fn hello_handler(
    State(state): State<AgentState>,
    Query(q): Query<HelloQuery>,
) -> Json<AgentHelloInfo> {
    let cfg = state.config.read().unwrap().clone();
    let trusted = q
        .key_id
        .as_deref()
        .map(|kid| cfg.trusted_clients.iter().any(|c| c.key_id == kid))
        .unwrap_or(false);

    let hostname = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "RhineLink-Host".to_string());

    let reveal_details = trusted || cfg.host.expose_device_fingerprint;

    let sunshine_ready = if reveal_details {
        query_sunshine_service().running
    } else {
        false
    };
    let mac_address = if reveal_details {
        get_primary_mac_address()
    } else {
        None
    };
    let gpu_name = if reveal_details {
        if !cfg.host.adapter_name.is_empty() {
            Some(cfg.host.adapter_name.clone())
        } else {
            crate::display::detect_primary_gpu()
        }
    } else {
        None
    };

    Json(AgentHelloInfo {
        hostname,
        version: env!("CARGO_PKG_VERSION").to_string(),
        sunshine_ready,
        paired_with_client: trusted,
        trusted,
        capabilities: if reveal_details {
            vec![
                "sunshine-pin".to_string(),
                "displays".to_string(),
                "clipboard".to_string(),
                "files".to_string(),
                "power".to_string(),
                "wol-relay".to_string(),
            ]
        } else {
            vec!["trust".to_string()]
        },
        mac_address,
        gpu_name,
    })
}

#[derive(Deserialize)]
struct TrustRequestBody {
    key_id: String,
    client_name: String,
    public_key_b64: String,
}

async fn trust_request_handler(
    State(state): State<AgentState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(body): Json<TrustRequestBody>,
) -> Response {
    let now = Utc::now().timestamp();

    // 1. 按远程 IP 限流（5 分钟内最多 5 次）
    {
        let mut rl = state.trust_rate_limit.write().unwrap();
        if rl.len() > 256 {
            rl.retain(|_, q| {
                q.back()
                    .map(|&t| now - t <= TRUST_RATE_WINDOW_SECS)
                    .unwrap_or(false)
            });
        }
        let queue = rl.entry(addr.ip()).or_default();
        while let Some(&front) = queue.front() {
            if now - front > TRUST_RATE_WINDOW_SECS {
                queue.pop_front();
            } else {
                break;
            }
        }
        if queue.len() >= TRUST_RATE_MAX_PER_IP {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({ "error": "互信请求过于频繁，请 5 分钟后再试" })),
            )
                .into_response();
        }
        queue.push_back(now);
    }

    // 2. 严格校验 Ed25519 公钥合法性、key_id 派生一致性与客户端名称长度
    let derived_key_id = match validate_public_key_and_id(&body.public_key_b64, &body.key_id) {
        Ok(id) => id,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };

    let clean_name = body.client_name.trim();
    if clean_name.is_empty()
        || clean_name.chars().count() > 64
        || clean_name.chars().any(|c| c.is_control())
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "client_name 必须为 1-64 个可打印字符" })),
        )
            .into_response();
    }

    // 3. 清理过期请求并限制待审批队列上限（以 request_id 为主键，禁止覆盖旧请求）
    let req_id = uuid::Uuid::new_v4().to_string();
    let code = compute_trust_code(body.public_key_b64.trim(), &state.identity.public_key_b64);
    let pending = PendingTrustRequest {
        request_id: req_id.clone(),
        key_id: derived_key_id,
        client_name: clean_name.to_string(),
        public_key_b64: body.public_key_b64.trim().to_string(),
        verification_code: code.clone(),
        requested_at: Utc::now().to_rfc3339(),
        requested_at_ts: now,
        expires_at_ts: now + TRUST_REQUEST_TTL_SECS,
        remote_ip: addr.ip().to_string(),
    };

    {
        let mut map = state.pending_trusts.write().unwrap();
        prune_expired_trusts(&mut map, now);
        if map.len() >= MAX_PENDING_TRUSTS {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({ "error": "被控端待处理的互信请求已满，请稍后再试" })),
            )
                .into_response();
        }
        map.insert(req_id.clone(), pending.clone());
    }

    if let Some(app) = &state.app_handle {
        let _ = app.emit("agent://trust-request", &pending);
    }

    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({
            "request_id": req_id,
            "host_public_key_b64": state.identity.public_key_b64,
            "verification_code": code,
            "expires_in_secs": TRUST_REQUEST_TTL_SECS,
            "status": "pending_host_confirmation"
        })),
    )
        .into_response()
}

#[derive(Deserialize)]
struct TrustStatusQuery {
    key_id: String,
}

async fn trust_status_handler(
    State(state): State<AgentState>,
    Query(q): Query<TrustStatusQuery>,
) -> Json<serde_json::Value> {
    let now = Utc::now().timestamp();
    let trusted = state
        .config
        .read()
        .map(|c| c.trusted_clients.iter().any(|p| p.key_id == q.key_id))
        .unwrap_or(false);
    let pending = {
        let mut map = state.pending_trusts.write().unwrap();
        prune_expired_trusts(&mut map, now);
        map.values().any(|r| r.key_id == q.key_id)
    };
    let status = if trusted {
        "trusted"
    } else if pending {
        "pending"
    } else {
        "unknown"
    };
    Json(serde_json::json!({ "status": status, "trusted": trusted }))
}

/// Host 本地 UI 调用此函数，通过唯一 request_id 批准或拒绝未过期的互信请求
pub fn resolve_trust_request(
    state: &AgentState,
    request_id: &str,
    approve: bool,
) -> Result<(), String> {
    let now = Utc::now().timestamp();
    let pending = {
        let mut map = state.pending_trusts.write().map_err(|_| "锁异常".to_string())?;
        prune_expired_trusts(&mut map, now);
        map.remove(request_id)
    };

    if !approve {
        return Ok(());
    }

    let req = pending.ok_or_else(|| "互信请求不存在或已超过 5 分钟有效期".to_string())?;
    let mut cfg = state.config.write().map_err(|_| "配置锁异常".to_string())?;
    cfg.trusted_clients.retain(|c| c.key_id != req.key_id);
    cfg.trusted_clients.push(TrustedPeer {
        key_id: req.key_id,
        name: req.client_name,
        public_key_b64: req.public_key_b64,
        added_at: Utc::now().to_rfc3339(),
    });
    save_config(&cfg).map_err(|e| e.to_string())?;
    Ok(())
}

fn get_sunshine_client(state: &AgentState) -> Result<SunshineClient, (StatusCode, String)> {
    let cfg = state.config.read().unwrap().clone();
    let tools = detect_all_tools(&cfg.paths);
    let exe = tools
        .sunshine
        .path
        .ok_or((StatusCode::SERVICE_UNAVAILABLE, "被控端未安装 Sunshine".to_string()))?;
    let password = load_sunshine_password()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or((
            StatusCode::PRECONDITION_FAILED,
            "被控端尚未初始化 Sunshine 凭据，请在被控端设置页完成初始化".to_string(),
        ))?;
    SunshineClient::new(PathBuf::from(exe).as_path(), cfg.host.sunshine_user, password)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

#[derive(Deserialize)]
struct PinPayload {
    pin: String,
    name: String,
}

async fn sunshine_pin_handler(
    State(state): State<AgentState>,
    Json(body): Json<PinPayload>,
) -> Response {
    let client = match get_sunshine_client(&state) {
        Ok(c) => c,
        Err((code, msg)) => return (code, Json(serde_json::json!({ "error": msg }))).into_response(),
    };
    match client.submit_pin(&body.pin, &body.name).await {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn sunshine_apps_handler(State(state): State<AgentState>) -> Response {
    let client = match get_sunshine_client(&state) {
        Ok(c) => c,
        Err((code, msg)) => return (code, Json(serde_json::json!({ "error": msg }))).into_response(),
    };
    match client.get_apps().await {
        Ok(apps) => Json(serde_json::json!({ "apps": apps })).into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn displays_handler() -> Json<Vec<DisplayInfo>> {
    Json(enumerate_displays())
}

#[derive(Deserialize)]
struct SelectDisplayBody {
    output_name: String,
}

async fn select_display_handler(
    State(state): State<AgentState>,
    Json(body): Json<SelectDisplayBody>,
) -> Response {
    let cfg = state.config.read().unwrap().clone();
    let tools = detect_all_tools(&cfg.paths);
    let Some(exe) = tools.sunshine.path else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": "未安装 Sunshine" })),
        )
            .into_response();
    };
    let conf_path = sunshine_config_dir(PathBuf::from(&exe).as_path()).join("sunshine.conf");
    let mut updates = BTreeMap::new();
    updates.insert("output_name".to_string(), body.output_name.clone());

    match run_or_elevate(&ElevatedTask::WriteSunshineConf {
        conf_path: conf_path.to_string_lossy().to_string(),
        updates,
        restart_service: true,
    }) {
        Ok(()) => {
            if let Ok(mut w) = state.config.write() {
                w.host.output_name = body.output_name;
                if let Err(e) = save_config(&w) {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(serde_json::json!({ "error": format!("保存本地配置失败: {e}") })),
                    )
                        .into_response();
                }
            }
            Json(serde_json::json!({ "ok": true })).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn power_handler(AxumPath(action): AxumPath<String>) -> Response {
    let parsed = match action.as_str() {
        "lock" => PowerAction::Lock,
        "sleep" => PowerAction::Sleep,
        "restart" => PowerAction::Restart,
        "shutdown" => PowerAction::Shutdown,
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("不支持的电源操作: {action}") })),
            )
                .into_response();
        }
    };
    match execute_power_action(parsed) {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

/// 严格校验所有必填上传头（拒绝缺失与静默默认值），并绑定经 Ed25519 验证的 client_key_id
async fn file_upload_handler(
    State(state): State<AgentState>,
    Extension(peer): Extension<TrustedPeer>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let require_hdr = |name: &str| -> Result<String, Response> {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": format!("缺少必填请求头: {name}") })),
                )
                    .into_response()
            })
    };

    let upload_id = match require_hdr("X-Upload-Id") {
        Ok(v) => v,
        Err(r) => return r,
    };
    let filename = match require_hdr("X-Upload-Filename") {
        Ok(v) => url_decode_simple(&v),
        Err(r) => return r,
    };
    let chunk_index: u32 = match require_hdr("X-Chunk-Index").and_then(|v| {
        v.parse::<u32>().map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "X-Chunk-Index 必须为非负整数" })),
            )
                .into_response()
        })
    }) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let total_chunks: u32 = match require_hdr("X-Total-Chunks").and_then(|v| {
        v.parse::<u32>().map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "X-Total-Chunks 必须为正整数" })),
            )
                .into_response()
        })
    }) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let total_size: u64 = match require_hdr("X-Total-Size").and_then(|v| {
        v.parse::<u64>().map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "X-Total-Size 必须为非负整数" })),
            )
                .into_response()
        })
    }) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let chunk_sha256 = match require_hdr("X-Chunk-Sha256") {
        Ok(v) => v,
        Err(r) => return r,
    };

    let meta = ChunkUploadMeta {
        upload_id,
        filename,
        chunk_index,
        total_chunks,
        total_size,
        chunk_sha256,
        client_key_id: peer.key_id,
    };

    let download_dir = {
        let cfg = state.config.read().unwrap();
        expand_env_path(&cfg.host.download_dir)
    };

    match handle_chunk_upload(&meta, &body, &download_dir) {
        Ok(res) => Json(res).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct DownloadQuery {
    path: String,
}

async fn file_download_handler(
    State(state): State<AgentState>,
    Query(q): Query<DownloadQuery>,
) -> Response {
    let roots: Vec<PathBuf> = {
        let cfg = state.config.read().unwrap();
        let mut r: Vec<PathBuf> = cfg
            .host
            .allowed_download_roots
            .iter()
            .map(|p| expand_env_path(p))
            .collect();
        r.push(expand_env_path(&cfg.host.download_dir));
        r
    };

    let safe_path = match resolve_safe_download_path(&q.path, &roots) {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };

    match tokio::fs::read(&safe_path).await {
        Ok(bytes) => {
            let filename = safe_path
                .file_name()
                .and_then(|f| f.to_str())
                .unwrap_or("file.bin");
            (
                StatusCode::OK,
                [(
                    axum::http::header::CONTENT_DISPOSITION,
                    format!("attachment; filename=\"{filename}\""),
                )],
                bytes,
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": format!("读取文件失败: {e}") })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct WolPayload {
    mac: String,
    broadcast: Option<String>,
}

async fn wol_handler(Json(body): Json<WolPayload>) -> Response {
    match send_wol_packet(&body.mac, body.broadcast.as_deref()) {
        Ok(()) => Json(serde_json::json!({ "ok": true, "mac": body.mac })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn host_diagnostics_handler(State(state): State<AgentState>) -> Json<serde_json::Value> {
    let svc = query_sunshine_service();
    let displays = enumerate_displays();
    let cfg = state.config.read().unwrap().clone();
    let mut sys = sysinfo::System::new();
    sys.refresh_cpu_usage();
    sys.refresh_memory();

    Json(serde_json::json!({
        "sunshine_service": svc,
        "adapter_name": cfg.host.adapter_name,
        "output_name": cfg.host.output_name,
        "displays": displays,
        "cpu_usage_pct": sys.global_cpu_usage(),
        "memory_used_mb": sys.used_memory() / (1024 * 1024),
        "memory_total_mb": sys.total_memory() / (1024 * 1024),
    }))
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AgentState>) -> Response {
    let tx = state.ws_tx.clone();
    let clipboard = state.clipboard.clone();
    ws.max_message_size(MAX_WS_MESSAGE_BYTES)
        .max_frame_size(MAX_WS_MESSAGE_BYTES)
        .on_upgrade(move |socket| async move {
            handle_agent_ws(socket, tx, move |format, data, hash, seq| {
                clipboard.apply_remote_update(&format, &data, &hash, seq);
            })
            .await;
        })
}
