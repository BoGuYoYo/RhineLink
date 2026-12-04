use crate::error::{AppError, AppResult};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Lock,
    Sleep,
    Restart,
    Shutdown,
}

/// 串流期间阻止系统休眠与关闭显示器
#[cfg(windows)]
pub fn set_keep_awake(enable: bool) -> AppResult<()> {
    use windows::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    };
    unsafe {
        let flags = if enable {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        SetThreadExecutionState(flags);
    }
    Ok(())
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
            #[cfg(windows)]
            {
                let status = Command::new("rundll32.exe")
                    .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                    .status()?;
                if !status.success() {
                    return Err(AppError::Power("进入睡眠状态失败".to_string()));
                }
            }
            Ok(())
        }
        PowerAction::Restart => {
            let status = Command::new("shutdown")
                .args(["/r", "/t", "3", "/c", "RhineLink 远程重启"])
                .status()?;
            if !status.success() {
                return Err(AppError::Power("远程重启命令失败".to_string()));
            }
            Ok(())
        }
        PowerAction::Shutdown => {
            let status = Command::new("shutdown")
                .args(["/s", "/t", "3", "/c", "RhineLink 远程关机"])
                .status()?;
            if !status.success() {
                return Err(AppError::Power("远程关机命令失败".to_string()));
            }
            Ok(())
        }
    }
}

pub fn get_active_power_scheme() -> Option<String> {
    let out = Command::new("powercfg")
        .arg("/getactivescheme")
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let re = regex::Regex::new(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}").ok()?;
    re.find(&text).map(|m| m.as_str().to_string())
}

pub fn set_high_perf_power_scheme() -> AppResult<()> {
    // Windows 内置高性能计划 GUID
    let _ = Command::new("powercfg")
        .args(["/setactive", "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"])
        .output();
    Ok(())
}

pub fn restore_power_scheme(guid: &str) -> AppResult<()> {
    let _ = Command::new("powercfg").args(["/setactive", guid]).output();
    Ok(())
}
