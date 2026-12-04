use crate::client::agent_client::AgentClient;
use crate::error::{AppError, AppResult};
use crate::moonlight::args::{build_pair_args, translate_moonlight_error};
use rand::Rng;
use std::path::Path;
use std::process::Stdio;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

const MAX_CAPTURED_LOG_BYTES: usize = 64 * 1024;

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

/// 全自动免手动输入 PIN 配对流程（Plan §5.4.2）：
/// 1. 生成随机 4 位 PIN 并校验命令行参数；
/// 2. 启动 `Moonlight.exe pair <host_ip> --pin <pin>`（启用 `kill_on_drop(true)` 且并发排空管道防 4KiB 死锁）；
/// 3. 后台通过签名的 Host Agent 转发 PIN 至 Sunshine `/api/pin`；
/// 4. 配对进程成功退出或超时时立即中止后台提交任务并回收进程，避免已配对机器白等 4.5 秒或残留孤儿进程。
pub async fn auto_pair_host(
    moonlight_exe: &Path,
    agent_client: &AgentClient,
    host_ip: &str,
    agent_port: u16,
    local_client_name: &str,
) -> AppResult<()> {
    let pin = format!("{:04}", rand::thread_rng().gen_range(0..10000));
    let args = build_pair_args(host_ip, &pin)?;

    tracing::info!("开始向 {host_ip} 自动配对（免手动输 PIN）");

    let mut cmd = Command::new(moonlight_exe);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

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

    // 后台等待 Moonlight 发出握手后提交 PIN（最多重试 4 次）
    let agent = agent_client.clone();
    let ip = host_ip.to_string();
    let name = local_client_name.to_string();
    let pin_copy = pin.clone();
    let submit_task = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        let mut last_err = None;
        for attempt in 0..4 {
            match agent
                .submit_sunshine_pin(&ip, agent_port, &pin_copy, &name)
                .await
            {
                Ok(()) => return Ok(()),
                Err(e) => {
                    tracing::debug!("第 {} 次转发 PIN 未成功: {e}", attempt + 1);
                    last_err = Some(e);
                    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                }
            }
        }
        Err(last_err.unwrap_or_else(|| AppError::Moonlight("提交配对 PIN 超时".to_string())))
    });

    let status = match tokio::time::timeout(std::time::Duration::from_secs(22), child.wait()).await
    {
        Ok(Ok(st)) => st,
        Ok(Err(e)) => {
            submit_task.abort();
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(AppError::Moonlight(format!(
                "等待 Moonlight pair 进程失败: {e}"
            )));
        }
        Err(_) => {
            submit_task.abort();
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(AppError::Moonlight("Moonlight 自动配对超时（22 秒）".to_string()));
        }
    };

    if status.success() {
        // Moonlight pair 已退出成功（含本机早已完成配对的快速返回场景），立即取消剩余 PIN 重试
        submit_task.abort();
        tracing::info!("与 {host_ip} 自动配对成功");
        return Ok(());
    }

    let stdout_buf = match stdout_task {
        Some(h) => h.await.unwrap_or_default(),
        None => Vec::new(),
    };
    let stderr_buf = match stderr_task {
        Some(h) => h.await.unwrap_or_default(),
        None => Vec::new(),
    };
    let pin_result = match tokio::time::timeout(std::time::Duration::from_secs(2), submit_task).await
    {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => Err(AppError::Moonlight(format!("PIN 提交任务异常: {e}"))),
        Err(_) => Err(AppError::Moonlight("PIN 提交未完成".to_string())),
    };

    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&stdout_buf),
        String::from_utf8_lossy(&stderr_buf)
    );
    if let Err(pin_err) = pin_result {
        return Err(AppError::Moonlight(format!(
            "自动配对失败（{pin_err}）；{}",
            translate_moonlight_error(status.code(), &combined)
        )));
    }
    Err(AppError::Moonlight(translate_moonlight_error(
        status.code(),
        &combined,
    )))
}
