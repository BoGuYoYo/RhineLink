use crate::config::{app_data_dir, TrustedPeer};
use crate::error::{AppError, AppResult};
use crate::secrets::{
    dpapi_protect, dpapi_unprotect, secure_wipe_and_remove, verify_file_acl_restrictive,
    write_restricted_secret_file,
};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chrono::Utc;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::sync::Mutex;

const KEYRING_SERVICE: &str = "RhineLink";
const KEYRING_IDENTITY: &str = "ed25519-identity-seed";
const MAX_SKEW_SECS: i64 = 60;
const NONCE_TTL_SECS: i64 = 300;
const MAX_NONCE_ENTRIES: usize = 20_000;
const MAX_NONCE_PER_KEY: usize = 4_096;

/// 参与 Ed25519 请求签名的关键控制/上传/目标绑定请求头（小写规范化后按字典序拼接）
pub const SIGNED_EXTRA_HEADERS: &[&str] = &[
    "x-chunk-index",
    "x-chunk-sha256",
    "x-rl-target-key",
    "x-total-chunks",
    "x-total-size",
    "x-upload-filename",
    "x-upload-id",
];

#[derive(Clone)]
pub struct DeviceIdentity {
    signing_key: SigningKey,
    pub key_id: String,
    pub public_key_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthHeaders {
    pub key_id: String,
    pub ts: i64,
    pub nonce: String,
    pub sig: String,
}

impl DeviceIdentity {
    pub fn from_seed(seed: [u8; 32]) -> Self {
        let signing_key = SigningKey::from_bytes(&seed);
        let pub_bytes = signing_key.verifying_key().to_bytes();
        let key_id = derive_key_id(&pub_bytes);
        let public_key_b64 = B64.encode(pub_bytes);
        Self {
            signing_key,
            key_id,
            public_key_b64,
        }
    }

    pub fn generate() -> Self {
        let signing_key = SigningKey::generate(&mut OsRng);
        Self::from_seed(signing_key.to_bytes())
    }

    /// 优先从 Windows Credential Manager 读取 Ed25519 私钥种子；
    /// 不可用时使用 DPAPI 加密 + 仅当前用户 ACL 的 `.dpapi` 文件存储（拒绝明文或权限过宽文件）。
    pub fn load_or_create() -> AppResult<Self> {
        if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_IDENTITY) {
            if let Ok(seed_b64) = entry.get_password() {
                if let Ok(bytes) = B64.decode(seed_b64.trim()) {
                    if bytes.len() == 32 {
                        let mut arr = [0u8; 32];
                        arr.copy_from_slice(&bytes);
                        return Ok(Self::from_seed(arr));
                    }
                }
            }
        }

        let dpapi_file = app_data_dir().join("identity.seed.dpapi");
        if dpapi_file.is_file() {
            verify_file_acl_restrictive(&dpapi_file)?;
            let ciphertext = fs::read(&dpapi_file)?;
            let plaintext = dpapi_unprotect(&ciphertext)?;
            if plaintext.len() == 32 {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&plaintext);
                return Ok(Self::from_seed(arr));
            }
            return Err(AppError::Auth("DPAPI 身份密钥文件长度无效".to_string()));
        }

        // 若存在旧版明文 identity.seed，安全迁移为 DPAPI 加密并覆写销毁旧文件
        let legacy_file = app_data_dir().join("identity.seed");
        if legacy_file.is_file() {
            if let Ok(raw) = fs::read_to_string(&legacy_file) {
                if let Ok(bytes) = B64.decode(raw.trim()) {
                    if bytes.len() == 32 {
                        let mut arr = [0u8; 32];
                        arr.copy_from_slice(&bytes);
                        let id = Self::from_seed(arr);
                        Self::persist_seed(&arr, &dpapi_file)?;
                        secure_wipe_and_remove(&legacy_file);
                        return Ok(id);
                    }
                }
            }
            secure_wipe_and_remove(&legacy_file);
        }

        let id = Self::generate();
        Self::persist_seed(&id.signing_key.to_bytes(), &dpapi_file)?;
        Ok(id)
    }

    fn persist_seed(seed: &[u8; 32], dpapi_file: &std::path::Path) -> AppResult<()> {
        let encoded = B64.encode(seed);
        if keyring::Entry::new(KEYRING_SERVICE, KEYRING_IDENTITY)
            .and_then(|e| e.set_password(&encoded))
            .is_ok()
        {
            return Ok(());
        }

        let encrypted = dpapi_protect(seed)?;
        write_restricted_secret_file(dpapi_file, &encrypted)?;
        Ok(())
    }

    /// 对完整请求目标（含 query 参数）、关键控制/上传头与请求体进行 Ed25519 签名。
    /// 注：Ed25519 提供应用层身份认证与请求完整性，传输层加密与机密性由 Tailscale WireGuard 隧道提供。
    pub fn sign_request(
        &self,
        method: &str,
        path_and_query: &str,
        extra_headers: &BTreeMap<String, String>,
        body: &[u8],
    ) -> AuthHeaders {
        let ts = Utc::now().timestamp();
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let payload = canonical_payload(method, path_and_query, ts, &nonce, extra_headers, body);
        let sig = self.signing_key.sign(payload.as_bytes());
        AuthHeaders {
            key_id: self.key_id.clone(),
            ts,
            nonce,
            sig: B64.encode(sig.to_bytes()),
        }
    }
}

pub fn derive_key_id(public_key_bytes: &[u8; 32]) -> String {
    let digest = Sha256::digest(public_key_bytes);
    hex::encode(&digest[..8])
}

/// 校验并解析 Base64 编码的 32 字节 Ed25519 公钥，并返回其派生 key_id
pub fn validate_public_key_and_id(public_key_b64: &str, expected_key_id: &str) -> AppResult<String> {
    let pub_bytes = B64
        .decode(public_key_b64.trim())
        .map_err(|_| AppError::Auth("public_key_b64 不是合法的 Base64".to_string()))?;
    let pub_arr: [u8; 32] = pub_bytes
        .try_into()
        .map_err(|_| AppError::Auth("Ed25519 公钥必须为 32 字节".to_string()))?;
    VerifyingKey::from_bytes(&pub_arr)
        .map_err(|_| AppError::Auth("不是有效的 Ed25519 公钥点".to_string()))?;
    let derived = derive_key_id(&pub_arr);
    if !derived.eq_ignore_ascii_case(expected_key_id.trim()) {
        return Err(AppError::Auth(format!(
            "key_id 与公钥不匹配（期望 {derived}）"
        )));
    }
    Ok(derived)
}

/// 规范化请求目标：保留完整 path 与非鉴权 query 参数（移除仅用于 WS 握手的 rl_key/rl_ts/rl_nonce/rl_sig）
pub fn canonical_request_target(path_and_query: &str) -> String {
    let Some((path, query)) = path_and_query.split_once('?') else {
        return path_and_query.to_string();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let k = pair.split_once('=').map(|(k, _)| k).unwrap_or(pair);
            !matches!(k, "rl_key" | "rl_ts" | "rl_nonce" | "rl_sig") && !pair.is_empty()
        })
        .collect();
    if kept.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{}", kept.join("&"))
    }
}

pub fn canonical_headers_hash(extra_headers: &BTreeMap<String, String>) -> String {
    let mut normalized = BTreeMap::new();
    for (k, v) in extra_headers {
        let lower = k.to_ascii_lowercase();
        if SIGNED_EXTRA_HEADERS.contains(&lower.as_str()) {
            normalized.insert(lower, v.trim().to_string());
        }
    }
    let mut joined = String::new();
    for (k, v) in normalized {
        joined.push_str(&k);
        joined.push(':');
        joined.push_str(&v);
        joined.push('\n');
    }
    hex::encode(Sha256::digest(joined.as_bytes()))
}

pub fn canonical_payload(
    method: &str,
    path_and_query: &str,
    ts: i64,
    nonce: &str,
    extra_headers: &BTreeMap<String, String>,
    body: &[u8],
) -> String {
    let target = canonical_request_target(path_and_query);
    let headers_hash = canonical_headers_hash(extra_headers);
    let body_hash = hex::encode(Sha256::digest(body));
    format!(
        "{}|{}|{}|{}|{}|{}",
        method.to_uppercase(),
        target,
        ts,
        nonce,
        headers_hash,
        body_hash
    )
}

/// 生成双方均可独立计算的 6 位互信核对码（SAS）
pub fn compute_trust_code(client_pub_b64: &str, host_pub_b64: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"RHINELINK-TRUST-V1:");
    hasher.update(client_pub_b64.as_bytes());
    hasher.update(b":");
    hasher.update(host_pub_b64.as_bytes());
    let digest = hasher.finalize();
    let num = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]) % 1_000_000;
    format!("{num:06}")
}

#[derive(Default)]
pub struct NonceReplayGuard {
    seen: Mutex<HashMap<String, i64>>,
}

impl NonceReplayGuard {
    pub fn check_and_record(&self, key_id: &str, nonce: &str, now: i64) -> AppResult<()> {
        let mut map = self
            .seen
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.retain(|_, ts| now.saturating_sub(*ts) <= NONCE_TTL_SECS);
        let composite = format!("{key_id}:{nonce}");
        if map.contains_key(&composite) {
            return Err(AppError::Auth("检测到重放请求 (nonce 重复)".to_string()));
        }
        // Fail-closed 容量保护：绝不淘汰仍在有效重放窗口内的未过期 nonce，并限制单 key 占比防止跨客户端饥饿
        let key_prefix = format!("{key_id}:");
        let per_key_count = map.keys().filter(|k| k.starts_with(&key_prefix)).count();
        if per_key_count >= MAX_NONCE_PER_KEY || map.len() >= MAX_NONCE_ENTRIES {
            return Err(AppError::Auth(
                "防重放缓存已满（存在过多未过期请求），请稍后重试".to_string(),
            ));
        }
        map.insert(composite, now);
        Ok(())
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

/// 在读取请求体之前先做轻量前置校验（时间戳、nonce 长度、受信任客户端查表、目标绑定），防未认证大包内存耗尽
pub fn precheck_auth_headers(
    trusted_clients: &[TrustedPeer],
    headers: &AuthHeaders,
    extra_headers: &BTreeMap<String, String>,
    local_host_key_id: Option<&str>,
    now_ts: i64,
) -> AppResult<TrustedPeer> {
    // 使用无符号 abs_diff 避免 i64::MIN 减法溢出或负绝对值绕过
    if now_ts.abs_diff(headers.ts) > MAX_SKEW_SECS as u64 {
        return Err(AppError::Auth(format!(
            "时间戳超出 ±{MAX_SKEW_SECS}s 窗口"
        )));
    }
    if headers.nonce.len() < 8 || headers.nonce.len() > 128 {
        return Err(AppError::Auth("Nonce 长度不合法".to_string()));
    }
    // 若客户端携带目标主机绑定头 X-RL-Target-Key，必须与本机 key_id 严格一致（防跨主机重放）
    if let (Some(expected_host), Some(target_hdr)) =
        (local_host_key_id, extra_headers.get("x-rl-target-key"))
    {
        if !target_hdr.trim().is_empty() && !target_hdr.trim().eq_ignore_ascii_case(expected_host) {
            return Err(AppError::Auth(
                "请求目标主机绑定 (X-RL-Target-Key) 与本机不匹配，疑似跨主机重放".to_string(),
            ));
        }
    }

    trusted_clients
        .iter()
        .find(|p| p.key_id == headers.key_id)
        .cloned()
        .ok_or_else(|| AppError::Auth(format!("未知或未互信客户端: {}", headers.key_id)))
}

#[allow(clippy::too_many_arguments)]
pub fn verify_signed_request(
    trusted_clients: &[TrustedPeer],
    replay_guard: &NonceReplayGuard,
    method: &str,
    path_and_query: &str,
    extra_headers: &BTreeMap<String, String>,
    body: &[u8],
    headers: &AuthHeaders,
    now_ts: i64,
) -> AppResult<TrustedPeer> {
    verify_signed_request_for_host(
        trusted_clients,
        replay_guard,
        method,
        path_and_query,
        extra_headers,
        body,
        headers,
        None,
        now_ts,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn verify_signed_request_for_host(
    trusted_clients: &[TrustedPeer],
    replay_guard: &NonceReplayGuard,
    method: &str,
    path_and_query: &str,
    extra_headers: &BTreeMap<String, String>,
    body: &[u8],
    headers: &AuthHeaders,
    local_host_key_id: Option<&str>,
    now_ts: i64,
) -> AppResult<TrustedPeer> {
    let peer = precheck_auth_headers(
        trusted_clients,
        headers,
        extra_headers,
        local_host_key_id,
        now_ts,
    )?;

    let pub_bytes = B64
        .decode(&peer.public_key_b64)
        .map_err(|_| AppError::Auth("已存储公钥格式无效".to_string()))?;
    let pub_arr: [u8; 32] = pub_bytes
        .try_into()
        .map_err(|_| AppError::Auth("公钥长度不是 32 字节".to_string()))?;
    let verifying_key = VerifyingKey::from_bytes(&pub_arr)
        .map_err(|_| AppError::Auth("无效的 Ed25519 公钥".to_string()))?;

    let sig_bytes = B64
        .decode(&headers.sig)
        .map_err(|_| AppError::Auth("签名 Base64 格式错误".to_string()))?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| AppError::Auth("签名长度不是 64 字节".to_string()))?;
    let signature = Signature::from_bytes(&sig_arr);

    let payload = canonical_payload(
        method,
        path_and_query,
        headers.ts,
        &headers.nonce,
        extra_headers,
        body,
    );
    verifying_key
        .verify(payload.as_bytes(), &signature)
        .map_err(|_| AppError::Auth("Ed25519 签名验证失败".to_string()))?;

    replay_guard.check_and_record(&headers.key_id, &headers.nonce, now_ts)?;
    Ok(peer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_trusted(id: &DeviceIdentity) -> Vec<TrustedPeer> {
        vec![TrustedPeer {
            key_id: id.key_id.clone(),
            name: "Laptop".to_string(),
            public_key_b64: id.public_key_b64.clone(),
            added_at: Utc::now().to_rfc3339(),
        }]
    }

    #[test]
    fn valid_signature_passes_and_replay_fails() {
        let id = DeviceIdentity::generate();
        let trusted = mk_trusted(&id);
        let guard = NonceReplayGuard::default();
        let body = br#"{"pin":"4821"}"#;
        let extra = BTreeMap::new();
        let headers = id.sign_request("POST", "/v1/sunshine/pin", &extra, body);

        let peer = verify_signed_request(
            &trusted,
            &guard,
            "POST",
            "/v1/sunshine/pin",
            &extra,
            body,
            &headers,
            headers.ts,
        )
        .expect("should verify");
        assert_eq!(peer.name, "Laptop");

        let replay = verify_signed_request(
            &trusted,
            &guard,
            "POST",
            "/v1/sunshine/pin",
            &extra,
            body,
            &headers,
            headers.ts,
        );
        assert!(replay.is_err());
    }

    #[test]
    fn query_and_upload_header_tampering_are_rejected() {
        let id = DeviceIdentity::generate();
        let trusted = mk_trusted(&id);
        let guard = NonceReplayGuard::default();

        // 1. 下载接口 query 被篡改必须失败
        let empty = BTreeMap::new();
        let dl_sig = id.sign_request("GET", "/v1/files/download?path=a.txt", &empty, &[]);
        assert!(verify_signed_request(
            &trusted,
            &guard,
            "GET",
            "/v1/files/download?path=b.txt",
            &empty,
            &[],
            &dl_sig,
            dl_sig.ts,
        )
        .is_err());

        // 2. 上传分片头被篡改必须失败
        let mut up_hdrs = BTreeMap::new();
        up_hdrs.insert("x-upload-id".to_string(), "up-1".to_string());
        up_hdrs.insert("x-upload-filename".to_string(), "report.pdf".to_string());
        up_hdrs.insert("x-chunk-index".to_string(), "0".to_string());
        up_hdrs.insert("x-total-chunks".to_string(), "2".to_string());
        up_hdrs.insert("x-chunk-sha256".to_string(), "abcd".to_string());
        let up_sig = id.sign_request("POST", "/v1/files/upload", &up_hdrs, b"chunk");

        let mut tampered = up_hdrs.clone();
        tampered.insert("x-chunk-index".to_string(), "1".to_string());
        assert!(verify_signed_request(
            &trusted,
            &guard,
            "POST",
            "/v1/files/upload",
            &tampered,
            b"chunk",
            &up_sig,
            up_sig.ts,
        )
        .is_err());

        // 原始头应通过
        assert!(verify_signed_request(
            &trusted,
            &guard,
            "POST",
            "/v1/files/upload",
            &up_hdrs,
            b"chunk",
            &up_sig,
            up_sig.ts,
        )
        .is_ok());
    }

    #[test]
    fn tampered_body_and_expired_timestamp_fail() {
        let id = DeviceIdentity::generate();
        let trusted = mk_trusted(&id);
        let guard = NonceReplayGuard::default();
        let extra = BTreeMap::new();
        let headers = id.sign_request("POST", "/v1/sunshine/pin", &extra, b"original");

        assert!(verify_signed_request(
            &trusted,
            &guard,
            "POST",
            "/v1/sunshine/pin",
            &extra,
            b"tampered",
            &headers,
            headers.ts,
        )
        .is_err());

        assert!(verify_signed_request(
            &trusted,
            &guard,
            "POST",
            "/v1/sunshine/pin",
            &extra,
            b"original",
            &headers,
            headers.ts + 120,
        )
        .is_err());
    }

    #[test]
    fn trust_code_and_key_id_validation() {
        let a = DeviceIdentity::generate();
        let b = DeviceIdentity::generate();
        let c1 = compute_trust_code(&a.public_key_b64, &b.public_key_b64);
        let c2 = compute_trust_code(&a.public_key_b64, &b.public_key_b64);
        assert_eq!(c1, c2);
        assert_eq!(c1.len(), 6);

        assert!(validate_public_key_and_id(&a.public_key_b64, &a.key_id).is_ok());
        assert!(validate_public_key_and_id(&a.public_key_b64, "deadbeef00000000").is_err());
        assert!(validate_public_key_and_id("not-base64!!!", &a.key_id).is_err());
    }

    #[test]
    fn nonce_guard_fails_closed_without_evicting_unexpired_and_blocks_i64_min_ts() {
        let guard = NonceReplayGuard::default();
        let now = 1_700_000_000i64;
        for i in 0..MAX_NONCE_PER_KEY {
            guard
                .check_and_record("k1", &format!("nonce-{i:08}"), now)
                .unwrap();
        }
        // 单 key 达到配额后 fail closed，绝不淘汰未过期 nonce（防重放绕过）
        assert!(guard.check_and_record("k1", "nonce-overflow", now).is_err());
        // 原有未过期 nonce 仍然存在并拒绝重放
        assert!(guard.check_and_record("k1", "nonce-00000000", now).is_err());
        // 其他受信任客户端不受 k1 刷量影响
        assert!(guard.check_and_record("k2", "nonce-other", now).is_ok());

        // 过期后可正常清理并接纳新请求
        assert!(guard
            .check_and_record("k1", "nonce-after-ttl", now + NONCE_TTL_SECS + 1)
            .is_ok());

        // i64::MIN 减法溢出攻击必须被 abs_diff 拒绝（不可 panic 不可绕过）
        let id = DeviceIdentity::generate();
        let trusted = mk_trusted(&id);
        let bad_ts = now.wrapping_sub(i64::MIN);
        let bad_headers = AuthHeaders {
            key_id: id.key_id.clone(),
            ts: bad_ts,
            nonce: "12345678".to_string(),
            sig: B64.encode([0u8; 64]),
        };
        assert!(verify_signed_request(
            &trusted,
            &guard,
            "GET",
            "/v1/metrics",
            &BTreeMap::new(),
            &[],
            &bad_headers,
            now,
        )
        .is_err());

        // X-RL-Target-Key 跨主机绑定不匹配必须拒绝
        let mut target_hdr = BTreeMap::new();
        target_hdr.insert("x-rl-target-key".to_string(), "host-A".to_string());
        let signed = id.sign_request("GET", "/v1/metrics", &target_hdr, &[]);
        assert!(verify_signed_request_for_host(
            &trusted,
            &guard,
            "GET",
            "/v1/metrics",
            &target_hdr,
            &[],
            &signed,
            Some("host-B"),
            signed.ts,
        )
        .is_err());
    }
}
