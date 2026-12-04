use crate::client::agent_client::AgentClient;
use crate::error::{AppError, AppResult};
use crate::moonlight::args::{build_pair_args, translate_moonlight_error};
use rand::Rng;
use std::path::Path;
use std::process::Stdio;
use tokio::process::Command;

/// 全自动免手动输入 PIN 配对流程（Plan §5.4.2）：
/// 1. 生成随机 4 位 PIN
/// 2. 启动 `Moonlight.exe pair <host_ip> --pin <pin>`
/// 3. 等待 Moonlight 发起配对握手，通过签名的 Host Agent 转发 PIN 至 Sunshine `/api/pin`
/// 4. 等待 Moonlight 配对进程退出码为 0
pub async fn auto_pair_host(
    moonlight_exe: &Path,
    agent_client: &AgentClient,
    host_ip: &str,
    agent_port: u16,
    local_client_name: &str,
) -> AppResult<()> {
    let pin = format!("{:04}", rand::thread_rng().gen_range(0..10000));
    let args = build_pair_args(host_ip, &pin);

    tracing::info!("开始向 {host_ip} 自动配对（免手动输 PIN）");

    let mut cmd = Command::new(moonlight_exe);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let child = cmd
        .spawn()
        .map_err(|e| AppError::Moonlight(format!("启动 Moonlight pair 失败: {e}")))?;

    // 后台等待 Moonlight 发出握手后提交 PIN（最多重试 4 次）
    let agent = agent_client.clone();
    let ip = host_ip.to_string();
    let name = local_client_name.to_string();
    let pin_copy = pin.clone();
    let submit_task = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        let mut last_err = None;
        for attempt in 0..4 {
            match agent.submit_sunshine_pin(&ip, agent_port, &pin_copy, &name).await {
                Ok(()) => return Ok(()),
                Err(e) => {
                    tracing::debug!("第 {} 次转发 PIN 未成功: {e}", attempt + 1);
                    last_err = Some(e);
                    tokio::time::sleep(std::time::Duration::from_millis(900)).await;
                }
            }
        }
        Err(last_err.unwrap_or_else(|| AppError::Moonlight("提交配对 PIN 超时".to_string())))
    });

    let output = tokio::time::timeout(
        std::time::Duration::from_secs(22),
        child.wait_with_output(),
    )
    .await
    .map_err(|_| AppError::Moonlight("Moonlight 自动配对超时（22 秒）".to_string()))?
    .map_err(|e| AppError::Moonlight(format!("等待 Moonlight pair 进程失败: {e}")))?;

    let pin_result = submit_task.await.unwrap_or_else(|e| {
        Err(AppError::Moonlight(format!("PIN 提交任务异常: {e}")))
    });

    if output.status.success() {
        tracing::info!("与 {host_ip} 自动配对成功");
        return Ok(());
    }

    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if let Err(pin_err) = pin_result {
        return Err(AppError::Moonlight(format!(
            "自动配对失败（{pin_err}）；{}",
            translate_moonlight_error(output.status.code(), &combined)
        )));
    }
    Err(AppError::Moonlight(translate_moonlight_error(
        output.status.code(),
        &combined,
    )))
}
