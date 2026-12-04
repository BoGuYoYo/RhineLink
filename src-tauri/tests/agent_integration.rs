use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use rhinelink_lib::agent::auth::{DeviceIdentity, NonceReplayGuard};
use rhinelink_lib::agent::routes::{
    build_router, resolve_trust_request, AgentState, MAX_CONCURRENT_DOWNLOADS,
    MAX_CONCURRENT_UPLOADS, MAX_CONCURRENT_WS,
};
use rhinelink_lib::agent::server::AgentServerController;
use rhinelink_lib::agent::ws::WsMessage;
use rhinelink_lib::client::agent_client::AgentClient;
use rhinelink_lib::clipboard::ClipboardSyncHandle;
use rhinelink_lib::config::{AppConfig, TrustedPeer};
use rhinelink_lib::display::{detect_gpus, enumerate_displays};
use rhinelink_lib::paths::detect_all_tools;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, RwLock};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, Semaphore};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

fn make_state(cfg: AppConfig, host_id: Arc<DeviceIdentity>) -> AgentState {
    let (ws_tx, _) = broadcast::channel::<WsMessage>(16);
    AgentState {
        config: Arc::new(RwLock::new(cfg)),
        identity: host_id,
        replay_guard: Arc::new(NonceReplayGuard::default()),
        pending_trusts: Arc::new(RwLock::new(HashMap::new())),
        trust_rate_limit: Arc::new(RwLock::new(HashMap::new())),
        download_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS)),
        upload_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_UPLOADS)),
        ws_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_WS)),
        ws_tx,
        clipboard: ClipboardSyncHandle::new(None),
        managed_sunshine: Arc::new(rhinelink_lib::runtime::ManagedSunshineRunner::default()),
        app_handle: None,
    }
}

#[tokio::test]
async fn agent_security_boundaries_end_to_end() {
    let tmp_dl = std::env::temp_dir().join(format!("rl-int-dl-{}", uuid::Uuid::new_v4()));
    let host_id = Arc::new(DeviceIdentity::generate());
    let client_id = Arc::new(DeviceIdentity::generate());

    let mut cfg = AppConfig::default();
    cfg.host.download_dir = tmp_dl.to_string_lossy().to_string();
    cfg.trusted_clients.push(TrustedPeer {
        key_id: client_id.key_id.clone(),
        name: "Test-Client".to_string(),
        public_key_b64: client_id.public_key_b64.clone(),
        added_at: Utc::now().to_rfc3339(),
    });

    let state = make_state(cfg, host_id);
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().unwrap();
    let app = build_router(state.clone());

    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });

    let http = reqwest::Client::new();
    let empty = BTreeMap::new();
    let agent_client = AgentClient::new(client_id.clone());

    // 1. 即便公开 /v1/hello 伪造传入已互信的 key_id，未签名也绝不返回设备指纹或 trusted=true
    let spoofed_hello: serde_json::Value = http
        .get(format!("http://{addr}/v1/hello?key_id={}", client_id.key_id))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(spoofed_hello["trusted"], false);
    assert!(spoofed_hello["mac_address"].is_null());
    assert!(spoofed_hello["gpu_name"].is_null());
    assert_eq!(spoofed_hello["sunshine_ready"], false);

    // 2. /v1/hello-authed 未签名必须返回 401；通过真 Ed25519 签名返回 trusted=true
    let unauthed_hello = http
        .get(format!("http://{addr}/v1/hello-authed"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauthed_hello.status().as_u16(), 401);

    let verified_hello = agent_client.hello("127.0.0.1", addr.port()).await.unwrap();
    assert!(verified_hello.trusted);

    // 3. 未签名请求受保护接口返回 401
    let unauthed = http
        .get(format!("http://{addr}/v1/displays"))
        .send()
        .await
        .unwrap();
    assert_eq!(unauthed.status().as_u16(), 401);

    // 4. 恶意 output_name 换行注入与未知显示器名必须返回 400
    assert!(agent_client
        .select_display("127.0.0.1", addr.port(), "\\\\.\\DISPLAY1\nupnp = enabled")
        .await
        .is_err());
    assert!(agent_client
        .select_display("127.0.0.1", addr.port(), "\\\\.\\FAKE_DISPLAY_99")
        .await
        .is_err());

    // 5. 下载 query 篡改必须返回 401
    let dl_sig = client_id.sign_request("GET", "/v1/files/download?path=a.txt", &empty, &[]);
    let tampered_dl = http
        .get(format!("http://{addr}/v1/files/download?path=b.txt"))
        .header("X-RL-Key", &dl_sig.key_id)
        .header("X-RL-Ts", dl_sig.ts.to_string())
        .header("X-RL-Nonce", &dl_sig.nonce)
        .header("X-RL-Sig", &dl_sig.sig)
        .send()
        .await
        .unwrap();
    assert_eq!(tampered_dl.status().as_u16(), 401);

    // 6. 缺少必填上传头（拒绝静默默认值）返回 400
    let missing_hdr_sig = client_id.sign_request("POST", "/v1/files/upload", &empty, b"abc");
    let bad_upload = http
        .post(format!("http://{addr}/v1/files/upload"))
        .header("X-RL-Key", &missing_hdr_sig.key_id)
        .header("X-RL-Ts", missing_hdr_sig.ts.to_string())
        .header("X-RL-Nonce", &missing_hdr_sig.nonce)
        .header("X-RL-Sig", &missing_hdr_sig.sig)
        .body("abc")
        .send()
        .await
        .unwrap();
    assert_eq!(bad_upload.status().as_u16(), 400);

    // 7. 合法分片上传通过 AgentClient 完整签名并落地
    let payload = b"hello-secure-upload".to_vec();
    let sha = hex::encode(Sha256::digest(&payload));
    let up_res = agent_client
        .upload_chunk(
            "127.0.0.1",
            addr.port(),
            "upload_int_001",
            "hello.txt",
            0,
            1,
            payload.len() as u64,
            &sha,
            payload.clone(),
        )
        .await
        .expect("signed chunk upload");
    assert!(up_res.completed);
    let saved_path = up_res.saved_path.unwrap();
    assert_eq!(std::fs::read(&saved_path).unwrap(), payload);

    // 8. 流式完整下载与 HTTP Range 分段下载 (206 / 416)
    let downloaded = agent_client
        .download_file("127.0.0.1", addr.port(), &saved_path)
        .await
        .expect("signed streaming download");
    assert_eq!(downloaded, payload);

    let dl_path_q = format!(
        "/v1/files/download?path={}",
        rhinelink_lib::client::agent_client::url_encode_simple(&saved_path)
    );
    let range_sig = client_id.sign_request("GET", &dl_path_q, &empty, &[]);
    let range_resp = http
        .get(format!("http://{addr}{dl_path_q}"))
        .header("Range", "bytes=0-4")
        .header("X-RL-Key", &range_sig.key_id)
        .header("X-RL-Ts", range_sig.ts.to_string())
        .header("X-RL-Nonce", &range_sig.nonce)
        .header("X-RL-Sig", &range_sig.sig)
        .send()
        .await
        .unwrap();
    assert_eq!(range_resp.status().as_u16(), 206);
    assert_eq!(
        range_resp
            .headers()
            .get("content-range")
            .unwrap()
            .to_str()
            .unwrap(),
        "bytes 0-4/19"
    );
    assert_eq!(range_resp.bytes().await.unwrap().as_ref(), b"hello");

    let bad_range_sig = client_id.sign_request("GET", &dl_path_q, &empty, &[]);
    let bad_range_resp = http
        .get(format!("http://{addr}{dl_path_q}"))
        .header("Range", "bytes=999-1000")
        .header("X-RL-Key", &bad_range_sig.key_id)
        .header("X-RL-Ts", bad_range_sig.ts.to_string())
        .header("X-RL-Nonce", &bad_range_sig.nonce)
        .header("X-RL-Sig", &bad_range_sig.sig)
        .send()
        .await
        .unwrap();
    assert_eq!(bad_range_resp.status().as_u16(), 416);

    // 9. 恶意 WebSocket 连续发 5 条非法 JSON 后，服务端主动断开连接
    let ws_url = agent_client.signed_ws_url("127.0.0.1", addr.port()).unwrap();
    let (mut ws, _) = connect_async(&ws_url).await.expect("ws connect");
    for _ in 0..6 {
        let _ = ws.send(Message::Text("not-valid-json{{{".into())).await;
    }
    let mut closed = false;
    while let Ok(Some(frame)) =
        tokio::time::timeout(std::time::Duration::from_secs(2), ws.next()).await
    {
        if matches!(frame, Ok(Message::Close(_)) | Err(_)) {
            closed = true;
            break;
        }
    }
    assert!(closed, "WS server must disconnect after repeated malformed frames");

    let _ = std::fs::remove_dir_all(tmp_dl);
}

#[tokio::test]
async fn trust_request_validation_request_id_and_rate_limit() {
    let host_id = Arc::new(DeviceIdentity::generate());
    let cfg = AppConfig::default();
    let state = make_state(cfg, host_id);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = build_router(state.clone());
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });

    let http = reqwest::Client::new();
    let new_client = DeviceIdentity::generate();

    let bad = http
        .post(format!("http://{addr}/v1/trust/request"))
        .json(&serde_json::json!({
            "key_id": "0000000000000000",
            "client_name": "Evil",
            "public_key_b64": new_client.public_key_b64,
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status().as_u16(), 400);

    let ok = http
        .post(format!("http://{addr}/v1/trust/request"))
        .json(&serde_json::json!({
            "key_id": new_client.key_id,
            "client_name": "Laptop-X",
            "public_key_b64": new_client.public_key_b64,
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status().as_u16(), 202);
    let body: serde_json::Value = ok.json().await.unwrap();
    let req_id = body["request_id"].as_str().unwrap();

    assert!(resolve_trust_request(&state, &new_client.key_id, true).is_err());
    assert!(state.pending_trusts.read().unwrap().contains_key(req_id));

    for _ in 0..3 {
        let _ = http
            .post(format!("http://{addr}/v1/trust/request"))
            .json(&serde_json::json!({
                "key_id": new_client.key_id,
                "client_name": "Laptop-X",
                "public_key_b64": new_client.public_key_b64,
            }))
            .send()
            .await
            .unwrap();
    }
    let limited = http
        .post(format!("http://{addr}/v1/trust/request"))
        .json(&serde_json::json!({
            "key_id": new_client.key_id,
            "client_name": "Laptop-X",
            "public_key_b64": new_client.public_key_b64,
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(limited.status().as_u16(), 429);
}

#[tokio::test]
async fn agent_server_stop_releases_port_before_restart() {
    let host_id = Arc::new(DeviceIdentity::generate());
    let state = make_state(AppConfig::default(), host_id);
    let ctrl = AgentServerController::default();

    let first_addr = ctrl
        .start_on_addr(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0), state.clone())
        .await
        .expect("first start");
    assert!(ctrl.is_running());

    for _ in 0..3 {
        let rebound = ctrl
            .start_on_addr(first_addr, state.clone())
            .await
            .expect("rebind same port cleanly");
        assert_eq!(rebound, first_addr);
        assert!(ctrl.is_running());
    }

    ctrl.stop().await;
    assert!(!ctrl.is_running());
    assert!(ctrl.bound_address().is_none());
}

#[test]
fn local_hardware_and_paths_smoke() {
    let cfg = AppConfig::default();
    let tools = detect_all_tools(&cfg.paths);
    println!(
        "Detected -> Tailscale: {:?}, Sunshine: {:?}, Moonlight: {:?}",
        tools.tailscale.path, tools.sunshine.path, tools.moonlight.path
    );
    let gpus = detect_gpus();
    println!(
        "Detected GPUs: {:?}",
        gpus.iter()
            .map(|g| (&g.name, g.is_virtual, g.recommended))
            .collect::<Vec<_>>()
    );
    let displays = enumerate_displays();
    println!("Detected Displays: {:?}", displays);
    assert!(!gpus.is_empty());
    assert!(!displays.is_empty());
}
