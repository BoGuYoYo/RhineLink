use crate::error::{AppError, AppResult};
use crate::secrets::system32_exe;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Lock,
    Sleep,
    Restart,
    Shutdown,
}

/// 串流期间阻止系统休眠与关闭显示器：
/// Win32 `SetThreadExecutionState` 绑定在调用线程上，在 Tokio 多线程池中直接调用会导致永不清除泄漏。
/// 因此统一派发到专职单例 OS 线程执行，确保开启与关闭始终作用在同一个线程上。
#[cfg(windows)]
pub fn set_keep_awake(enable: bool) -> AppResult<()> {
    use std::sync::{mpsc, OnceLock};
    use windows::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
        EXECUTION_STATE,
    };

    static KEEP_AWAKE_TX: OnceLock<mpsc::Sender<(bool, mpsc::SyncSender<Result<(), String>>)>> =
        OnceLock::new();

    let tx = KEEP_AWAKE_TX.get_or_init(|| {
        let (sender, receiver) =
            mpsc::channel::<(bool, mpsc::SyncSender<Result<(), String>>)>();
        let _ = std::thread::Builder::new()
            .name("rhinelink-keep-awake".to_string())
            .spawn(move || {
                while let Ok((want, reply)) = receiver.recv() {
                    let flags = if want {
                        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
                    } else {
                        ES_CONTINUOUS
                    };
                    let prev = unsafe { SetThreadExecutionState(flags) };
                    if prev == EXECUTION_STATE(0) {
                        let _ = reply.send(Err("SetThreadExecutionState 返回 0".to_string()));
                    } else {
                        let _ = reply.send(Ok(()));
                    }
                }
            });
        sender
    });

    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    tx.send((enable, reply_tx))
        .map_err(|_| AppError::Power("防休眠后台线程不可用".to_string()))?;
    reply_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .map_err(|_| AppError::Power("等待防休眠状态切换超时".to_string()))?
        .map_err(AppError::Power)
}

#[cfg(not(windows))]
pub fn set_keep_awake(_enable: bool) -> AppResult<()> {
    Ok(())
}

pub fn execute_power_action(action: PowerAction) -> AppResult<()> {
    match action {
        PowerAction::Lock => {
            #[cfg(windows)]
            unsafe {
                windows::Win32::System::Shutdown::LockWorkStation()
                    .map_err(|e| AppError::Power(format!("锁屏失败: {e}")))?;
            }
            Ok(())
        }
        PowerAction::Sleep => {
            // 直接调用 Win32 SetSuspendState(bHibernate=false, bForce=false, bWakeupEventsDisabled=false)，
            // 彻底避免 `rundll32 powrprof.dll,SetSuspendState` 因错误传递 HWND 导致系统误入休眠的经典 bug。
            #[cfg(windows)]
            {
                let ok = unsafe {
                    windows::Win32::System::Power::SetSuspendState(false, false, false)
                };
                if !ok.as_bool() {
                    return Err(AppError::Power("调用 SetSuspendState 进入睡眠失败".to_string()));
                }
            }
            Ok(())
        }
        PowerAction::Restart => {
            let mut cmd = Command::new(system32_exe("shutdown.exe"));
            cmd.args(["/r", "/t", "3", "/c", "RhineLink 远程重启"]);
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);
            let status = cmd.status()?;
            if !status.success() {
                return Err(AppError::Power("远程重启命令失败".to_string()));
            }
            Ok(())
        }
        PowerAction::Shutdown => {
            let mut cmd = Command::new(system32_exe("shutdown.exe"));
            cmd.args(["/s", "/t", "3", "/c", "RhineLink 远程关机"]);
            #[cfg(windows)]
            cmd.creation_flags(CREATE_NO_WINDOW);
            let status = cmd.status()?;
            if !status.success() {
                return Err(AppError::Power("远程关机命令失败".to_string()));
            }
            Ok(())
        }
    }
}

pub fn is_valid_power_guid(guid: &str) -> bool {
    let bytes = guid.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (i, &b) in bytes.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

pub fn get_active_power_scheme() -> Option<String> {
    let mut cmd = Command::new(system32_exe("powercfg.exe"));
    cmd.arg("/getactivescheme");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let re = regex::Regex::new(
        r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}",
    )
    .ok()?;
    re.find(&text).map(|m| m.as_str().to_string())
}

pub fn set_high_perf_power_scheme() -> AppResult<()> {
    // Windows 内置高性能计划 GUID
    restore_power_scheme("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c")
}

pub fn restore_power_scheme(guid: &str) -> AppResult<()> {
    let trimmed = guid.trim();
    if !is_valid_power_guid(trimmed) {
        return Err(AppError::Power(format!("非法的电源计划 GUID: {trimmed}")));
    }
    let mut cmd = Command::new(system32_exe("powercfg.exe"));
    cmd.args(["/setactive", trimmed]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let out = cmd.output()?;
    if !out.status.success() {
        return Err(AppError::Power(format!(
            "切换电源计划 {trimmed} 失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_power_scheme_guids() {
        assert!(is_valid_power_guid("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"));
        assert!(is_valid_power_guid("381B4222-F694-41F0-9685-FF5BB260DF2E"));
        assert!(!is_valid_power_guid("--help"));
        assert!(!is_valid_power_guid("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c & calc"));
        assert!(restore_power_scheme("bad-guid").is_err());
    }
}
