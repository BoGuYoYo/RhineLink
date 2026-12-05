use crate::error::{AppError, AppResult};
use crate::paths::sunshine_config_dir;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use reqwest::Client;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error as TlsError, SignatureScheme};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const SUNSHINE_LOOPBACK_URL: &str = "https://127.0.0.1:47990";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrepCmd {
    #[serde(rename = "do")]
    pub do_cmd: String,
    #[serde(rename = "undo")]
    pub undo_cmd: String,
    #[serde(default)]
    pub elevated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SunshineApp {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cmd: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub detached: Vec<String>,
    #[serde(rename = "prep-cmd", default, skip_serializing_if = "Vec::is_empty")]
    pub prep_cmd: Vec<PrepCmd>,
    #[serde(rename = "auto-detach", default = "default_true")]
    pub auto_detach: bool,
    #[serde(rename = "wait-all", default = "default_true")]
    pub wait_all: bool,
    #[serde(default)]
    pub index: i32,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SunshinePairedClient {
    pub uuid: String,
    #[serde(default)]
    pub name: String,
}

/// 真正的 TLS 证书 SHA-256 指纹固定校验器：
/// 在握手阶段比对服务器叶子证书 DER 的 SHA-256 指纹，并校验 TLS 握手签名（证明对端持有私钥）。
#[derive(Debug)]
pub struct PinnedLocalCertVerifier {
    expected_sha256: [u8; 32],
    supported: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl PinnedLocalCertVerifier {
    #[allow(deprecated)]
    pub fn new(expected_sha256: [u8; 32]) -> Self {
        let supported = rustls::crypto::ring::default_provider().signature_verification_algorithms;
        Self {
            expected_sha256,
            supported,
        }
    }
}

impl ServerCertVerifier for PinnedLocalCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        // 强制约束仅允许连接本机回环地址，杜绝扩展到非回环目标
        let is_loopback = match server_name {
            ServerName::IpAddress(ip) => std::net::IpAddr::from(*ip).is_loopback(),
            ServerName::DnsName(dns) => dns.as_ref().eq_ignore_ascii_case("localhost"),
            _ => false,
        };
        if !is_loopback {
            return Err(TlsError::InvalidCertificate(
                rustls::CertificateError::NotValidForName,
            ));
        }

        let actual: [u8; 32] = Sha256::digest(end_entity.as_ref()).into();
        // 常量时间比对 SHA-256 指纹
        let mut diff = 0u8;
        for (a, b) in actual.iter().zip(self.expected_sha256.iter()) {
            diff |= a ^ b;
        }
        if diff != 0 {
            return Err(TlsError::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.supported)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.supported)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.supported.supported_schemes()
    }
}

/// 从 PEM 证书文件中提取首个 CERTIFICATE 块的 DER 字节
pub fn extract_first_pem_cert_der(pem_text: &str) -> AppResult<Vec<u8>> {
    let mut in_block = false;
    let mut b64 = String::new();
    for line in pem_text.lines() {
        let trimmed = line.trim();
        if trimmed == "-----BEGIN CERTIFICATE-----" {
            in_block = true;
            continue;
        }
        if trimmed == "-----END CERTIFICATE-----" && in_block {
            break;
        }
        if in_block {
            b64.push_str(trimmed);
        }
    }
    if b64.is_empty() {
        return Err(AppError::Sunshine("PEM 文件中未包含 CERTIFICATE 块".to_string()));
    }
    B64.decode(&b64)
        .map_err(|e| AppError::Sunshine(format!("解码 Sunshine 证书 PEM 失败: {e}")))
}

#[derive(Clone)]
pub struct SunshineClient {
    base_url: String,
    username: String,
    password: String,
    client: Client,
    pub cert_fingerprint: String,
}

impl std::fmt::Debug for SunshineClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SunshineClient")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .field("password", &"<REDACTED>")
            .field("cert_fingerprint", &self.cert_fingerprint)
            .finish()
    }
}

impl SunshineClient {
    /// 构造本地 Sunshine API 客户端（固定仅连接 https://127.0.0.1:47990），
    /// 并使用 Sunshine 本地 `cert.pem` / `cacert.pem` 执行严格的 SHA-256 TLS 证书指纹固定校验。
    #[allow(deprecated)]
    pub fn new(sunshine_exe: &Path, username: String, password: String) -> AppResult<Self> {
        let cfg_dir = sunshine_config_dir(sunshine_exe);
        let cert_candidates = [
            cfg_dir.join("credentials").join("cert.pem"),
            cfg_dir.join("credentials").join("cacert.pem"),
        ];

        let mut cert_der: Option<Vec<u8>> = None;
        for path in cert_candidates {
            if path.is_file() {
                if let Ok(pem_text) = std::fs::read_to_string(&path) {
                    if let Ok(der) = extract_first_pem_cert_der(&pem_text) {
                        cert_der = Some(der);
                        break;
                    }
                }
            }
        }

        let der = cert_der.ok_or_else(|| {
            AppError::Sunshine(format!(
                "未找到 Sunshine 本地证书 ({}/credentials/cert.pem)，请先启动一次 Sunshine 以生成证书",
                cfg_dir.display()
            ))
        })?;

        let expected_sha256: [u8; 32] = Sha256::digest(&der).into();
        let cert_fingerprint = hex::encode(expected_sha256);

        let tls_cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|e| AppError::Sunshine(format!("构建 TLS 协议版本失败: {e}")))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedLocalCertVerifier::new(expected_sha256)))
        .with_no_client_auth();

        let client = Client::builder()
            .timeout(Duration::from_secs(6))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .use_preconfigured_tls(tls_cfg)
            .build()
            .map_err(|e| AppError::Sunshine(format!("初始化证书固定 HTTP 客户端失败: {e}")))?;

        Ok(Self {
            base_url: SUNSHINE_LOOPBACK_URL.to_string(),
            username,
            password,
            client,
            cert_fingerprint,
        })
    }

    pub async fn is_reachable(&self) -> bool {
        self.client
            .get(format!("{}/api/config", self.base_url))
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await
            .map(|r| r.status().is_success() || r.status().as_u16() == 401)
            .unwrap_or(false)
    }

    /// 严格校验提供的 Sunshine 网页后台账号与密码是否正确（必须返回 2xx，401 视为密码错误）
    pub async fn verify_credentials(&self) -> AppResult<()> {
        let resp = self
            .client
            .get(format!("{}/api/config", self.base_url))
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await
            .map_err(|e| {
                AppError::Sunshine(format!(
                    "无法连接本机 Sunshine 网页服务 (https://127.0.0.1:47990)，请确认 Sunshine 正在运行: {e}"
                ))
            })?;
        if resp.status().as_u16() == 401 || resp.status().as_u16() == 403 {
            return Err(AppError::Auth(
                "Sunshine 用户名或密码不正确，请核对后重试".to_string(),
            ));
        }
        if !resp.status().is_success() {
            return Err(AppError::Sunshine(format!(
                "验证 Sunshine 凭据失败: HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    pub async fn get_config(&self) -> AppResult<HashMap<String, serde_json::Value>> {
        let resp = self
            .client
            .get(format!("{}/api/config", self.base_url))
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Sunshine(format!(
                "GET /api/config 失败: HTTP {}",
                resp.status()
            )));
        }
        Ok(resp.json().await?)
    }

    pub async fn set_config(&self, updates: &HashMap<String, serde_json::Value>) -> AppResult<()> {
        let resp = self
            .client
            .post(format!("{}/api/config", self.base_url))
            .basic_auth(&self.username, Some(&self.password))
            .json(updates)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Sunshine(format!(
                "POST /api/config 失败: HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    pub async fn get_apps(&self) -> AppResult<Vec<SunshineApp>> {
        let resp = self
            .client
            .get(format!("{}/api/apps", self.base_url))
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Sunshine(format!(
                "GET /api/apps 失败: HTTP {}",
                resp.status()
            )));
        }
        let body: serde_json::Value = resp.json().await?;
        let apps_val = body.get("apps").cloned().unwrap_or(serde_json::json!([]));
        let mut apps: Vec<SunshineApp> = serde_json::from_value(apps_val)?;
        for (idx, app) in apps.iter_mut().enumerate() {
            app.index = idx as i32;
        }
        Ok(apps)
    }

    pub async fn save_app(&self, app: &SunshineApp) -> AppResult<()> {
        let resp = self
            .client
            .post(format!("{}/api/apps", self.base_url))
            .basic_auth(&self.username, Some(&self.password))
            .json(app)
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Sunshine(format!(
                "POST /api/apps ({}) 失败: HTTP {}",
                app.name,
                resp.status()
            )));
        }
        Ok(())
    }

    pub async fn delete_app(&self, index: i32) -> AppResult<()> {
        let resp = self
            .client
            .delete(format!("{}/api/apps/{index}", self.base_url))
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Sunshine(format!(
                "DELETE /api/apps/{index} 失败: HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    /// 向本地 Sunshine 提交配对 PIN：
    /// 兼容 Sunshine 2026+ 的 `GET /api/pin` -> `pairing_id` 协议，并在旧版 Sunshine 返回 404/405 时自动降级至传统 `{pin, name}` 负载。
    pub async fn submit_pin(
        &self,
        pin: &str,
        client_name: &str,
        client_ip: Option<std::net::IpAddr>,
    ) -> AppResult<()> {
        let mut pairing_id: Option<String> = None;

        if let Ok(get_resp) = self
            .client
            .get(format!("{}/api/pin", self.base_url))
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await
        {
            if get_resp.status().is_success() {
                if let Ok(val) = get_resp.json::<serde_json::Value>().await {
                    if let Some(list) = val.get("pairings").and_then(|v| v.as_array()) {
                        let matched = client_ip.and_then(|ip| {
                            let ip_str = ip.to_string();
                            list.iter().find(|entry| {
                                entry
                                    .get("address")
                                    .and_then(|a| a.as_str())
                                    .map(|a| a == ip_str || a.ends_with(&ip_str))
                                    .unwrap_or(false)
                            })
                        });
                        let chosen = matched.or_else(|| {
                            if list.len() == 1 {
                                list.first()
                            } else {
                                None
                            }
                        });
                        if let Some(id) = chosen
                            .and_then(|e| e.get("id"))
                            .and_then(|v| v.as_str())
                            .filter(|s| s.len() == 32 && s.chars().all(|c| c.is_ascii_hexdigit()))
                        {
                            pairing_id = Some(id.to_string());
                        }
                    }
                }
            }
        }

        let payload = if let Some(pid) = pairing_id {
            serde_json::json!({
                "pairing_id": pid,
                "pin": pin,
                "name": client_name,
            })
        } else {
            serde_json::json!({
                "pin": pin,
                "name": client_name,
            })
        };

        let resp = self
            .client
            .post(format!("{}/api/pin", self.base_url))
            .basic_auth(&self.username, Some(&self.password))
            .json(&payload)
            .send()
            .await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::Sunshine(format!(
                "POST /api/pin 失败: HTTP {status} {text}"
            )));
        }
        let val: serde_json::Value = resp.json().await.unwrap_or_default();
        if val.get("status").and_then(|s| s.as_bool()) == Some(false) {
            return Err(AppError::Sunshine(
                "Sunshine 拒绝了配对 PIN，请确认 Moonlight 配对进程已启动".to_string(),
            ));
        }
        Ok(())
    }

    pub async fn list_clients(&self) -> AppResult<Vec<SunshinePairedClient>> {
        let resp = self
            .client
            .get(format!("{}/api/clients/list", self.base_url))
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Sunshine(format!(
                "GET /api/clients/list 失败: HTTP {}",
                resp.status()
            )));
        }
        let val: serde_json::Value = resp.json().await?;
        let named = val
            .get("named_certs")
            .cloned()
            .unwrap_or(serde_json::json!([]));
        let clients: Vec<SunshinePairedClient> = serde_json::from_value(named)?;
        Ok(clients)
    }

    pub async fn unpair_client(&self, uuid: &str) -> AppResult<()> {
        let resp = self
            .client
            .post(format!("{}/api/clients/unpair", self.base_url))
            .basic_auth(&self.username, Some(&self.password))
            .json(&serde_json::json!({ "uuid": uuid }))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Sunshine(format!(
                "解除配对失败: HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    pub async fn restart(&self) -> AppResult<()> {
        let resp = self
            .client
            .post(format!("{}/api/restart", self.base_url))
            .basic_auth(&self.username, Some(&self.password))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(AppError::Sunshine(format!(
                "重启 Sunshine 失败: HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::IpAddr;

    #[test]
    fn pinned_cert_verifier_enforces_fingerprint_and_loopback() {
        let cert_a = CertificateDer::from(vec![0x30, 0x82, 0x01, 0x0a, 0x11, 0x22]);
        let cert_b = CertificateDer::from(vec![0x30, 0x82, 0x01, 0x0a, 0x99, 0x88]);
        let fp_a: [u8; 32] = Sha256::digest(cert_a.as_ref()).into();

        let verifier = PinnedLocalCertVerifier::new(fp_a);
        let loopback = ServerName::IpAddress(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST).into());
        let remote = ServerName::IpAddress(IpAddr::V4(std::net::Ipv4Addr::new(100, 64, 0, 10)).into());
        let now = UnixTime::now();

        // 匹配指纹 + 本机回环 => 通过
        assert!(verifier
            .verify_server_cert(&cert_a, &[], &loopback, &[], now)
            .is_ok());

        // 不匹配指纹 => 拒绝
        assert!(verifier
            .verify_server_cert(&cert_b, &[], &loopback, &[], now)
            .is_err());

        // 非回环目标即便指纹匹配也拒绝
        assert!(verifier
            .verify_server_cert(&cert_a, &[], &remote, &[], now)
            .is_err());
    }

    #[test]
    fn sunshine_client_debug_redacts_password() {
        let client = SunshineClient {
            base_url: SUNSHINE_LOOPBACK_URL.to_string(),
            username: "rhinelink".to_string(),
            password: "TopSecretSunshinePassword99!".to_string(),
            client: Client::new(),
            cert_fingerprint: "abcd".to_string(),
        };
        let dbg = format!("{client:?}");
        assert!(!dbg.contains("TopSecretSunshinePassword99!"));
        assert!(dbg.contains("<REDACTED>"));
    }
}
