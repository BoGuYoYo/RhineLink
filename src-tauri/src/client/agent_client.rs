use crate::agent::auth::{compute_trust_code, validate_public_key_and_id, DeviceIdentity};
use crate::display::DisplayInfo;
use crate::error::{AppError, AppResult};
use crate::sunshine::api::SunshineApp;
use crate::tailscale::{is_private_or_mesh_ip, AgentHelloInfo};
use crate::transfer::ChunkUploadResponse;
use futures_util::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

/// 客户端内存下载接口硬上限（64 MiB），防恶意大响应耗尽客户端内存
const MAX_IN_MEMORY_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustInitResponse {
    pub request_id: String,
    pub host_public_key_b64: String,
    pub verification_code: String,
    pub status: String,
}

#[derive(Clone)]
pub struct AgentClient {
    http: Client,
    identity: Arc<DeviceIdentity>,
}

/// 严格校验目标主机地址：必须是合法的私网/虚拟组网 IP（EasyTier/RFC1918、Tailscale CGNAT/ULA 或回环），
/// 防止公网/云元数据 SSRF、URL 权限段注入与 Ed25519 签名泄露，并正确为 IPv6 加方括号。
pub fn validate_agent_host_ip(host_ip: &str) -> AppResult<IpAddr> {
    let trimmed = host_ip.trim();
    let ip: IpAddr = trimmed
        .parse()
        .map_err(|_| AppError::Agent(format!("非法的主机 IP 地址: {trimmed}")))?;
    if !is_private_or_mesh_ip(ip) {
        return Err(AppError::Agent(format!(
            "拒绝连接非私网/虚拟组网地址: {ip}"
        )));
    }
    Ok(ip)
}

impl AgentClient {
    pub fn new(identity: Arc<DeviceIdentity>) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(15))
            // 禁止自动跟随 HTTP 重定向，防止恶意节点通过 307/308 将 X-RL-* 签名头转发给第三方主机
            .redirect(reqwest::redirect::Policy::none())
            // Tailscale 内网直连不应走系统 HTTP_PROXY
            .no_proxy()
            .build()
            .expect("reqwest client");
        Self { http, identity }
    }

    fn base_url(host_ip: &str, port: u16) -> AppResult<String> {
        let ip = validate_agent_host_ip(host_ip)?;
        let addr = SocketAddr::new(ip, port);
        Ok(format!("http://{addr}"))
    }

    fn attach_auth(
        &self,
        req: reqwest::RequestBuilder,
        method: &str,
        path_and_query: &str,
        extra_headers: &BTreeMap<String, String>,
        body: &[u8],
    ) -> reqwest::RequestBuilder {
        let h = self
            .identity
            .sign_request(method, path_and_query, extra_headers, body);
        req.header("X-RL-Key", h.key_id)
            .header("X-RL-Ts", h.ts.to_string())
            .header("X-RL-Nonce", h.nonce)
            .header("X-RL-Sig", h.sig)
    }

    /// 优先通过 Ed25519 签名调用 `/v1/hello-authed` 验证互信并获取主机详情；未互信时回退至公开 `/v1/hello`
    pub async fn hello(&self, host_ip: &str, port: u16) -> AppResult<AgentHelloInfo> {
        let base = Self::base_url(host_ip, port)?;
        let authed_path = "/v1/hello-authed";
        let empty = BTreeMap::new();
        let authed_url = format!("{base}{authed_path}");
        if let Ok(resp) = self
            .attach_auth(self.http.get(authed_url), "GET", authed_path, &empty, &[])
            .send()
            .await
        {
            if resp.status().is_success() {
                return Ok(resp.json().await?);
            }
        }

        let url = format!("{base}/v1/hello");
        let resp = self.http.get(url).send().await?;
        if !resp.status().is_success() {
            return Err(AppError::Agent(format!(
                "Agent hello 返回 HTTP {}",
                resp.status()
            )));
        }
        Ok(resp.json().await?)
    }

    pub async fn request_trust(
        &self,
        host_ip: &str,
        port: u16,
        client_name: &str,
    ) -> AppResult<TrustInitResponse> {
        let base = Self::base_url(host_ip, port)?;
        let url = format!("{base}/v1/trust/request");
        let resp = self
            .http
            .post(url)
            .json(&serde_json::json!({
                "key_id": self.identity.key_id,
                "client_name": client_name,
                "public_key_b64": self.identity.public_key_b64,
            }))
            .send()
            .await?;
        if !resp.status().is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::Auth(format!("发起互信请求失败: {text}")));
        }
        let parsed: TrustInitResponse = resp.json().await?;
        // 客户端本地校验对端公钥格式并独立重算 6 位 SAS 核对码，防恶意主机伪造安全码
        let pub_bytes = base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            parsed.host_public_key_b64.trim(),
        )
        .map_err(|_| AppError::Auth("对端返回的 host_public_key_b64 不是有效 Base64".to_string()))?;
        let pub_arr: [u8; 32] = pub_bytes
            .try_into()
            .map_err(|_| AppError::Auth("对端返回的 Ed25519 公钥长度不是 32 字节".to_string()))?;
        let derived_host_id = crate::agent::auth::derive_key_id(&pub_arr);
        validate_public_key_and_id(&parsed.host_public_key_b64, &derived_host_id)?;

        let expected_sas = compute_trust_code(
            &self.identity.public_key_b64,
            parsed.host_public_key_b64.trim(),
        );
        if parsed.verification_code.trim() != expected_sas {
            return Err(AppError::Auth(
                "对端返回的 6 位安全核对码与本地计算结果不一致，拒绝建立互信".to_string(),
            ));
        }
        Ok(parsed)
    }

    pub async fn check_trust_status(&self, host_ip: &str, port: u16) -> AppResult<bool> {
        let base = Self::base_url(host_ip, port)?;
        let url = format!("{base}/v1/trust/status?key_id={}", self.identity.key_id);
        let resp = self.http.get(url).send().await?;
        let val: serde_json::Value = resp.json().await?;
        Ok(val
            .get("trusted")
            .and_then(|v| v.as_bool())
            .unwrap_or(false))
    }

    pub async fn submit_sunshine_pin(
        &self,
        host_ip: &str,
        port: u16,
        pin: &str,
        client_name: &str,
    ) -> AppResult<()> {
        let base = Self::base_url(host_ip, port)?;
        let path = "/v1/sunshine/pin";
        let body = serde_json::to_vec(&serde_json::json!({
            "pin": pin,
            "name": client_name,
        }))?;
        let url = format!("{base}{path}");
        let empty = BTreeMap::new();
        let resp = self
            .attach_auth(
                self.http
                    .post(url)
                    .header("Content-Type", "application/json")
                    .body(body.clone()),
                "POST",
                path,
                &empty,
                &body,
            )
            .send()
            .await?;

        if !resp.status().is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::Agent(format!("转发配对 PIN 失败: {text}")));
        }
        Ok(())
    }

    pub async fn list_sunshine_apps(
        &self,
        host_ip: &str,
        port: u16,
    ) -> AppResult<Vec<SunshineApp>> {
        let base = Self::base_url(host_ip, port)?;
        let path = "/v1/sunshine/apps";
        let url = format!("{base}{path}");
        let empty = BTreeMap::new();
        let resp = self
            .attach_auth(self.http.get(url), "GET", path, &empty, &[])
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Agent(format!(
                "获取远程应用列表失败: HTTP {}",
                resp.status()
            )));
        }
        let val: serde_json::Value = resp.json().await?;
        let apps = val.get("apps").cloned().unwrap_or(serde_json::json!([]));
        Ok(serde_json::from_value(apps)?)
    }

    pub async fn list_displays(&self, host_ip: &str, port: u16) -> AppResult<Vec<DisplayInfo>> {
        let base = Self::base_url(host_ip, port)?;
        let path = "/v1/displays";
        let url = format!("{base}{path}");
        let empty = BTreeMap::new();
        let resp = self
            .attach_auth(self.http.get(url), "GET", path, &empty, &[])
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Display(format!(
                "获取远程显示器列表失败: HTTP {}",
                resp.status()
            )));
        }
        Ok(resp.json().await?)
    }

    pub async fn select_display(
        &self,
        host_ip: &str,
        port: u16,
        output_name: &str,
    ) -> AppResult<()> {
        let base = Self::base_url(host_ip, port)?;
        let path = "/v1/displays/select";
        let body = serde_json::to_vec(&serde_json::json!({ "output_name": output_name }))?;
        let url = format!("{base}{path}");
        let empty = BTreeMap::new();
        let resp = self
            .attach_auth(
                self.http
                    .post(url)
                    .header("Content-Type", "application/json")
                    .body(body.clone()),
                "POST",
                path,
                &empty,
                &body,
            )
            .send()
            .await?;
        if !resp.status().is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::Display(format!("切换远程显示器失败: {text}")));
        }
        Ok(())
    }

    pub async fn power_action(&self, host_ip: &str, port: u16, action: &str) -> AppResult<()> {
        if !matches!(action, "lock" | "sleep" | "restart" | "shutdown") {
            return Err(AppError::Power(format!("不支持的远程电源操作: {action}")));
        }
        let base = Self::base_url(host_ip, port)?;
        let path = format!("/v1/power/{action}");
        let url = format!("{base}{path}");
        let empty = BTreeMap::new();
        let resp = self
            .attach_auth(self.http.post(url), "POST", &path, &empty, &[])
            .send()
            .await?;
        if !resp.status().is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::Power(format!("远程电源操作失败: {text}")));
        }
        Ok(())
    }

    pub async fn send_wol_via_relay(
        &self,
        relay_ip: &str,
        port: u16,
        mac: &str,
    ) -> AppResult<()> {
        let base = Self::base_url(relay_ip, port)?;
        let path = "/v1/wol";
        let body = serde_json::to_vec(&serde_json::json!({ "mac": mac }))?;
        let url = format!("{base}{path}");
        let empty = BTreeMap::new();
        let resp = self
            .attach_auth(
                self.http
                    .post(url)
                    .header("Content-Type", "application/json")
                    .body(body.clone()),
                "POST",
                path,
                &empty,
                &body,
            )
            .send()
            .await?;
        if !resp.status().is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::Power(format!("WOL 中继发送失败: {text}")));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upload_chunk(
        &self,
        host_ip: &str,
        port: u16,
        upload_id: &str,
        filename: &str,
        chunk_index: u32,
        total_chunks: u32,
        total_size: u64,
        chunk_sha256: &str,
        chunk_bytes: Vec<u8>,
    ) -> AppResult<ChunkUploadResponse> {
        let base = Self::base_url(host_ip, port)?;
        let path = "/v1/files/upload";
        let url = format!("{base}{path}");
        let encoded_name = url_encode_simple(filename);

        let mut signed_headers = BTreeMap::new();
        signed_headers.insert("x-upload-id".to_string(), upload_id.to_string());
        signed_headers.insert("x-upload-filename".to_string(), encoded_name.clone());
        signed_headers.insert("x-chunk-index".to_string(), chunk_index.to_string());
        signed_headers.insert("x-total-chunks".to_string(), total_chunks.to_string());
        signed_headers.insert("x-total-size".to_string(), total_size.to_string());
        signed_headers.insert("x-chunk-sha256".to_string(), chunk_sha256.to_string());

        let req = self
            .http
            .post(url)
            .header("Content-Type", "application/octet-stream")
            .header("X-Upload-Id", upload_id)
            .header("X-Upload-Filename", encoded_name)
            .header("X-Chunk-Index", chunk_index.to_string())
            .header("X-Total-Chunks", total_chunks.to_string())
            .header("X-Total-Size", total_size.to_string())
            .header("X-Chunk-Sha256", chunk_sha256)
            .body(chunk_bytes.clone());

        let resp = self
            .attach_auth(req, "POST", path, &signed_headers, &chunk_bytes)
            .timeout(Duration::from_secs(60))
            .send()
            .await?;
        if !resp.status().is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::Transfer(format!("分片上传失败: {text}")));
        }
        Ok(resp.json().await?)
    }

    pub async fn download_file(
        &self,
        host_ip: &str,
        port: u16,
        remote_path: &str,
    ) -> AppResult<Vec<u8>> {
        let base = Self::base_url(host_ip, port)?;
        let path_and_query = format!("/v1/files/download?path={}", url_encode_simple(remote_path));
        let url = format!("{base}{path_and_query}");
        let empty = BTreeMap::new();
        let resp = self
            .attach_auth(self.http.get(url), "GET", &path_and_query, &empty, &[])
            .timeout(Duration::from_secs(120))
            .send()
            .await?;
        if !resp.status().is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::Transfer(format!("远程下载失败: {text}")));
        }
        if let Some(len) = resp.content_length() {
            if len as usize > MAX_IN_MEMORY_DOWNLOAD_BYTES {
                return Err(AppError::Transfer(format!(
                    "远程文件超过内存下载上限 ({} MiB)",
                    MAX_IN_MEMORY_DOWNLOAD_BYTES / (1024 * 1024)
                )));
            }
        }
        let mut out = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res?;
            if out.len().saturating_add(chunk.len()) > MAX_IN_MEMORY_DOWNLOAD_BYTES {
                return Err(AppError::Transfer("远程文件超过内存下载上限，已中止".to_string()));
            }
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }

    pub async fn get_remote_diagnostics(
        &self,
        host_ip: &str,
        port: u16,
    ) -> AppResult<serde_json::Value> {
        let base = Self::base_url(host_ip, port)?;
        let path = "/v1/diagnostics";
        let url = format!("{base}{path}");
        let empty = BTreeMap::new();
        let resp = self
            .attach_auth(self.http.get(url), "GET", path, &empty, &[])
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Agent(format!(
                "获取远程诊断失败: HTTP {}",
                resp.status()
            )));
        }
        Ok(resp.json().await?)
    }

    pub fn signed_ws_url(&self, host_ip: &str, port: u16) -> AppResult<String> {
        let ip = validate_agent_host_ip(host_ip)?;
        let addr = SocketAddr::new(ip, port);
        let path = "/v1/ws";
        let empty = BTreeMap::new();
        let h = self.identity.sign_request("GET", path, &empty, &[]);
        Ok(format!(
            "ws://{addr}{path}?rl_key={}&rl_ts={}&rl_nonce={}&rl_sig={}",
            url_encode_simple(&h.key_id),
            h.ts,
            url_encode_simple(&h.nonce),
            url_encode_simple(&h.sig)
        ))
    }
}

pub fn url_encode_simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_host_ip_and_blocks_ssrf_and_path_injection() {
        assert!(validate_agent_host_ip("100.99.15.12").is_ok());
        assert!(validate_agent_host_ip("10.126.126.1").is_ok());
        assert!(validate_agent_host_ip("192.168.1.1").is_ok());
        assert!(validate_agent_host_ip("127.0.0.1").is_ok());
        assert!(validate_agent_host_ip("fd7a:115c:a1e0::1").is_ok());
        // 拒绝公网/链路本地元数据 IP 和 URL 注入
        assert!(validate_agent_host_ip("169.254.169.254").is_err());
        assert!(validate_agent_host_ip("8.8.8.8").is_err());
        assert!(validate_agent_host_ip("evil.com/path#").is_err());
        assert!(validate_agent_host_ip("100.64.0.1@evil.com").is_err());
    }
}
