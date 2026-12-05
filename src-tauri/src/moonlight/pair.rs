use crate::client::agent_client::AgentClient;
use crate::error::{AppError, AppResult};
use crate::moonlight::args::{
    build_list_args, build_pair_args, decode_console_output, translate_moonlight_error,
};
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::oneshot;

const MAX_CAPTURED_LOG_BYTES: usize = 64 * 1024;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoonlightPairCheck {
    /// 已完成 Moonlight 配对，并返回 Sunshine 当前可用的应用名列表
    Paired(Vec<String>),
    /// 主机 Sunshine 可达，但本机 Moonlight 尚未与之配对
    NotPaired,
    /// 无法连接被控端 Sunshine（47989/47984 不可达或超时）
    Unreachable(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManualPairStartInfo {
    pub host_ip: String,
    pub pin: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManualPairStatusEvent {
    /// "waiting" | "paired" | "failed" | "cancelled"
    pub state: String,
    pub host_ip: String,
    pub pin: String,
    pub apps: Vec<String>,
    pub message: String,
}

async fn drain_capped<R: tokio::io::AsyncRead + Unpin>(mut reader: R) -> Vec<u8> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 4096];
    while let Ok(n) = reader.read(&mut chunk).await {
        if n == 0 {
            break;
        }
        if out.len() < MAX_CAPTURED_LOG_BYTES {
            let room = MAX_CAPTURED_LOG_BYTES - out.len();
            out.extend_from_slice(&chunk[..n.min(room)]);
        }
    }
    out
}

/// 纯无头查询（`Moonlight.exe list <host_ip>`）：
/// 不弹窗、通常 300ms 内返回，可准确判断本机 Moonlight 与目标主机是否已完成配对并拿到真实应用列表。
pub async fn query_moonlight_pair_state(
    moonlight_exe: &Path,
    host_ip: &str,
) -> MoonlightPairCheck {
    let args = match build_list_args(host_ip) {
        Ok(a) => a,
        Err(e) => return MoonlightPairCheck::Unreachable(e.to_string()),
    };

    let mut cmd = Command::new(moonlight_exe);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = match tokio::time::timeout(Duration::from_secs(7), cmd.output()).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => {
            return MoonlightPairCheck::Unreachable(format!("启动 Moonlight list 失败: {e}"));
        }
        Err(_) => {
            return MoonlightPairCheck::Unreachable(
                "连接被控端 Sunshine（47989）超时，请检查 Sunshine 是否已运行以及防火墙放行规则"
                    .to_string(),
            );
        }
    };

    let stdout_str = decode_console_output(&output.stdout);
    let stderr_str = decode_console_output(&output.stderr);

    if output.status.success() {
        let apps: Vec<String> = stdout_str
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .collect();
        return MoonlightPairCheck::Paired(apps);
    }

    let combined = format!("{stdout_str}\n{stderr_str}");
    let lower = combined.to_ascii_lowercase();
    if lower.contains("not paired")
        || combined.contains("未配对")
        || combined.contains("尚未配对")
    {
        return MoonlightPairCheck::NotPaired;
    }

    MoonlightPairCheck::Unreachable(translate_moonlight_error(output.status.code(), &combined))
}

fn is_non_retryable_pin_error(err: &AppError) -> bool {
    let msg = err.to_string();
    msg.contains("尚未初始化 Sunshine 凭据")
        || msg.contains("未安装 Sunshine")
        || msg.contains("未找到 Sunshine 本地证书")
        || msg.contains("HTTP 401")
        || msg.contains("HTTP 403")
        || msg.contains("未知或未互信客户端")
}

/// 全自动免手动输入 PIN 配对流程：
/// 1. 先用无头 `Moonlight.exe list <host_ip>` 检查，若已配对则直接返回应用列表（~300ms）；
/// 2. 启动 `Moonlight.exe pair <host_ip> --pin <pin>` 发起配对握手；
/// 3. 后台通过 Ed25519 签名的 Host Agent 转发 PIN 至 Sunshine `/api/pin`（遇非瞬态错误如未初始化凭据立即快速失败）；
/// 4. 因为 Moonlight Qt 的 `CliPair.qml` 在配对成功后会弹出“配对成功 [确定]”对话框不会自动退出，
///    所以每秒轮询一次无头 `Moonlight.exe list`，一旦检测到配对成功即立即终止该提示窗口并返回最新应用列表！
pub async fn auto_pair_host(
    moonlight_exe: &Path,
    agent_client: &AgentClient,
    host_ip: &str,
    agent_port: u16,
    local_client_name: &str,
) -> AppResult<Vec<String>> {
    match query_moonlight_pair_state(moonlight_exe, host_ip).await {
        MoonlightPairCheck::Paired(apps) => return Ok(apps),
        MoonlightPairCheck::Unreachable(msg) => return Err(AppError::Moonlight(msg)),
        MoonlightPairCheck::NotPaired => {}
    }

    let pin = format!("{:04}", rand::thread_rng().gen_range(0..10000));
    let args = build_pair_args(host_ip, &pin)?;

    tracing::info!("开始向 {host_ip} 自动配对（免手动输 PIN）");

    let mut cmd = Command::new(moonlight_exe);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::Moonlight(format!("启动 Moonlight pair 失败: {e}")))?;

    let stdout_task = child
        .stdout
        .take()
        .map(|s| tokio::spawn(drain_capped(s)));
    let stderr_task = child
        .stderr
        .take()
        .map(|s| tokio::spawn(drain_capped(s)));

    // 后台等待 Moonlight 发出握手后提交 PIN（最多重试 6 次；遇明确前置错误如未初始化凭据立即中止）
    let agent = agent_client.clone();
    let ip = host_ip.to_string();
    let name = local_client_name.to_string();
    let pin_copy = pin.clone();
    let (pin_err_tx, mut pin_err_rx) = oneshot::channel::<Result<(), AppError>>();
    let submit_task = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(800)).await;
        let mut last_err = None;
        for attempt in 0..6 {
            match agent
                .submit_sunshine_pin(&ip, agent_port, &pin_copy, &name)
                .await
            {
                Ok(()) => {
                    let _ = pin_err_tx.send(Ok(()));
                    return;
                }
                Err(e) => {
                    tracing::debug!("第 {} 次转发 PIN 未成功: {e}", attempt + 1);
                    if is_non_retryable_pin_error(&e) {
                        let _ = pin_err_tx.send(Err(e));
                        return;
                    }
                    last_err = Some(e);
                    tokio::time::sleep(Duration::from_millis(750)).await;
                }
            }
        }
        let _ = pin_err_tx.send(Err(last_err
            .unwrap_or_else(|| AppError::Moonlight("向被控端转发配对 PIN 超时".to_string()))));
    });

    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut poll_tick = tokio::time::interval(Duration::from_millis(900));
    poll_tick.tick().await; // 跳过首个立即触发
    let mut pin_outcome: Option<Result<(), AppError>> = None;

    loop {
        if tokio::time::Instant::now() >= deadline {
            submit_task.abort();
            let _ = child.kill().await;
            let _ = child.wait().await;
            if let Some(Err(pin_err)) = pin_outcome {
                return Err(AppError::Moonlight(format!(
                    "自动配对超时（被控端反馈: {pin_err}）"
                )));
            }
            return Err(AppError::Moonlight(
                "Moonlight 自动配对超时（20 秒），请确认被控端已初始化 Sunshine 或改用手动 PIN 配对"
                    .to_string(),
            ));
        }

        tokio::select! {
            res = &mut pin_err_rx, if pin_outcome.is_none() => {
                if let Ok(outcome) = res {
                    if let Err(ref e) = outcome {
                        if is_non_retryable_pin_error(e) {
                            let _ = child.kill().await;
                            let _ = child.wait().await;
                            return Err(AppError::Moonlight(e.to_string()));
                        }
                    }
                    pin_outcome = Some(outcome);
                }
            }
            _ = poll_tick.tick() => {
                if let MoonlightPairCheck::Paired(apps) =
                    query_moonlight_pair_state(moonlight_exe, host_ip).await
                {
                    submit_task.abort();
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    tracing::info!("与 {host_ip} 自动配对成功（已检测到 {} 个应用）", apps.len());
                    return Ok(apps);
                }
            }
            wait_res = child.wait() => {
                submit_task.abort();
                if let MoonlightPairCheck::Paired(apps) =
                    query_moonlight_pair_state(moonlight_exe, host_ip).await
                {
                    tracing::info!("与 {host_ip} 自动配对成功");
                    return Ok(apps);
                }
                let stdout_buf = match stdout_task {
                    Some(h) => h.await.unwrap_or_default(),
                    None => Vec::new(),
                };
                let stderr_buf = match stderr_task {
                    Some(h) => h.await.unwrap_or_default(),
                    None => Vec::new(),
                };
                let combined = format!(
                    "{}\n{}",
                    decode_console_output(&stdout_buf),
                    decode_console_output(&stderr_buf)
                );
                let exit_code = wait_res.ok().and_then(|s| s.code());
                if let Some(Err(pin_err)) = pin_outcome {
                    return Err(AppError::Moonlight(format!(
                        "自动配对失败（{pin_err}）；{}",
                        translate_moonlight_error(exit_code, &combined)
                    )));
                }
                return Err(AppError::Moonlight(translate_moonlight_error(
                    exit_code,
                    &combined,
                )));
            }
        }
    }
}

/// 托管「手动 4 位 PIN 配对」生命周期：
/// 当被控端尚未初始化 RhineLink Sunshine 凭据、或用户不想重置已有 Sunshine 密码、或连接纯 Sunshine 主机时，
/// 一键启动 `Moonlight.exe pair <ip> --pin <pin>` 并每秒无头轮询配对状态，配对完成瞬间自动关闭 Moonlight 弹窗并通知前端。
#[derive(Default)]
pub struct ManualPairManager {
    cancel_tx: Mutex<Option<oneshot::Sender<()>>>,
}

impl ManualPairManager {
    pub fn cancel(&self) {
        if let Some(tx) = self
            .cancel_tx
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = tx.send(());
        }
    }

    pub async fn start(
        self: &Arc<Self>,
        moonlight_exe: PathBuf,
        host_ip: String,
        app_handle: AppHandle,
    ) -> AppResult<ManualPairStartInfo> {
        self.cancel();

        // 若其实已经配对，直接回报成功，无需再输 PIN
        if let MoonlightPairCheck::Paired(apps) =
            query_moonlight_pair_state(&moonlight_exe, &host_ip).await
        {
            let _ = app_handle.emit(
                "pair://status",
                &ManualPairStatusEvent {
                    state: "paired".to_string(),
                    host_ip: host_ip.clone(),
                    pin: String::new(),
                    apps,
                    message: "本机已与该主机完成 Moonlight 配对".to_string(),
                },
            );
            return Ok(ManualPairStartInfo {
                host_ip,
                pin: String::new(),
            });
        }

        let pin = format!("{:04}", rand::thread_rng().gen_range(0..10000));
        let args = build_pair_args(&host_ip, &pin)?;

        let mut cmd = Command::new(&moonlight_exe);
        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);

        let mut child = cmd
            .spawn()
            .map_err(|e| AppError::Moonlight(format!("启动 Moonlight 手动配对失败: {e}")))?;

        let (tx, mut rx) = oneshot::channel::<()>();
        {
            let mut guard = self.cancel_tx.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(prev) = guard.replace(tx) {
                let _ = prev.send(());
            }
        }

        let info = ManualPairStartInfo {
            host_ip: host_ip.clone(),
            pin: pin.clone(),
        };

        let _ = app_handle.emit(
            "pair://status",
            &ManualPairStatusEvent {
                state: "waiting".to_string(),
                host_ip: host_ip.clone(),
                pin: pin.clone(),
                apps: Vec::new(),
                message: format!(
                    "请在被控端打开 Sunshine 网页后台（https://localhost:47990/pin）输入 4 位 PIN 码：{pin}"
                ),
            },
        );

        tokio::spawn(async move {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
            let mut poll = tokio::time::interval(Duration::from_millis(1200));
            poll.tick().await;

            loop {
                if tokio::time::Instant::now() >= deadline {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    let _ = app_handle.emit(
                        "pair://status",
                        &ManualPairStatusEvent {
                            state: "failed".to_string(),
                            host_ip,
                            pin,
                            apps: Vec::new(),
                            message: "等待输入 PIN 超时（90 秒），请重新发起配对".to_string(),
                        },
                    );
                    return;
                }

                tokio::select! {
                    _ = &mut rx => {
                        let _ = child.kill().await;
                        let _ = child.wait().await;
                        let _ = app_handle.emit(
                            "pair://status",
                            &ManualPairStatusEvent {
                                state: "cancelled".to_string(),
                                host_ip,
                                pin,
                                apps: Vec::new(),
                                message: "已取消手动配对".to_string(),
                            },
                        );
                        return;
                    }
                    _ = poll.tick() => {
                        if let MoonlightPairCheck::Paired(apps) =
                            query_moonlight_pair_state(&moonlight_exe, &host_ip).await
                        {
                            let _ = child.kill().await;
                            let _ = child.wait().await;
                            let _ = app_handle.emit(
                                "pair://status",
                                &ManualPairStatusEvent {
                                    state: "paired".to_string(),
                                    host_ip,
                                    pin,
                                    apps,
                                    message: "配对成功！即将自动启动串流".to_string(),
                                },
                            );
                            return;
                        }
                    }
                    _ = child.wait() => {
                        if let MoonlightPairCheck::Paired(apps) =
                            query_moonlight_pair_state(&moonlight_exe, &host_ip).await
                        {
                            let _ = app_handle.emit(
                                "pair://status",
                                &ManualPairStatusEvent {
                                    state: "paired".to_string(),
                                    host_ip,
                                    pin,
                                    apps,
                                    message: "配对成功！即将自动启动串流".to_string(),
                                },
                            );
                        } else {
                            let _ = app_handle.emit(
                                "pair://status",
                                &ManualPairStatusEvent {
                                    state: "failed".to_string(),
                                    host_ip,
                                    pin,
                                    apps: Vec::new(),
                                    message: "Moonlight 配对窗口已关闭，但尚未完成配对".to_string(),
                                },
                            );
                        }
                        return;
                    }
                }
            }
        });

        Ok(info)
    }
}
