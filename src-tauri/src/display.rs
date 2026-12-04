use crate::config::display_backup_path;
use crate::error::{AppError, AppResult};
use crate::power::{get_active_power_scheme, restore_power_scheme, set_high_perf_power_scheme, set_keep_awake};
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayModeSpec {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub device_name: String,
    pub adapter_name: String,
    pub is_primary: bool,
    pub is_virtual: bool,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub max_refresh_hz: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuAdapterInfo {
    pub name: String,
    pub dedicated_vram_mb: u64,
    pub is_virtual: bool,
    pub supports_nvenc: bool,
    pub supports_av1_encode: bool,
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DisplayBackup {
    device_name: String,
    width: u32,
    height: u32,
    refresh_hz: u32,
    previous_power_scheme: Option<String>,
}

pub fn is_virtual_adapter_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("parsec")
        || lower.contains("mumu")
        || lower.contains("gameviewer")
        || lower.contains("virtual")
        || lower.contains("idd")
        || lower.contains("microsoft basic")
        || lower.contains("spacedesk")
}

#[cfg(windows)]
pub fn detect_gpus() -> Vec<GpuAdapterInfo> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};

    let mut result = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return result;
        };
        let mut idx = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(idx) {
            idx += 1;
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            let len = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len]).trim().to_string();
            let is_sw = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
            let is_virtual = is_sw || is_virtual_adapter_name(&name);
            let lower = name.to_lowercase();
            let supports_nvenc = lower.contains("nvidia") || lower.contains("geforce") || lower.contains("rtx");
            // RTX 40/50 系支持 AV1 硬件编码，30 系及更早仅支持 AV1 解码
            let supports_av1_encode = lower.contains("rtx 40")
                || lower.contains("rtx 50")
                || lower.contains("rx 7")
                || lower.contains("rx 9")
                || lower.contains("arc ");

            result.push(GpuAdapterInfo {
                name,
                dedicated_vram_mb: (desc.DedicatedVideoMemory as u64) / (1024 * 1024),
                is_virtual,
                supports_nvenc,
                supports_av1_encode,
                recommended: false,
            });
        }
    }

    // DXGI 在存在虚拟显示器（如 Parsec/MuMu/GameViewer）时会重复列出同一张物理 GPU，按名称去重并保留最大显存项
    let mut deduped: Vec<GpuAdapterInfo> = Vec::new();
    for gpu in result {
        if let Some(existing) = deduped.iter_mut().find(|g| g.name == gpu.name) {
            if gpu.dedicated_vram_mb > existing.dedicated_vram_mb {
                *existing = gpu;
            }
        } else {
            deduped.push(gpu);
        }
    }
    let mut result = deduped;

    // 标记显存最大的物理独立显卡为推荐编码适配器
    if let Some((best_idx, _)) = result
        .iter()
        .enumerate()
        .filter(|(_, g)| !g.is_virtual)
        .max_by_key(|(_, g)| g.dedicated_vram_mb)
    {
        result[best_idx].recommended = true;
    }

    result
}

#[cfg(not(windows))]
pub fn detect_gpus() -> Vec<GpuAdapterInfo> {
    vec![]
}

pub fn detect_primary_gpu() -> Option<String> {
    let gpus = detect_gpus();
    gpus.iter()
        .find(|g| g.recommended)
        .or_else(|| gpus.iter().find(|g| !g.is_virtual))
        .map(|g| g.name.clone())
}

#[cfg(windows)]
pub fn enumerate_displays() -> Vec<DisplayInfo> {
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayDevicesW, EnumDisplaySettingsW, DEVMODEW, DISPLAY_DEVICEW,
        DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICE_PRIMARY_DEVICE, ENUM_CURRENT_SETTINGS,
    };

    let mut displays = Vec::new();
    unsafe {
        let mut dev_idx = 0u32;
        loop {
            let mut dd: DISPLAY_DEVICEW = std::mem::zeroed();
            dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            if !EnumDisplayDevicesW(PCWSTR::null(), dev_idx, &mut dd, 0).as_bool() {
                break;
            }
            dev_idx += 1;

            if (dd.StateFlags & DISPLAY_DEVICE_ACTIVE) == 0 {
                continue;
            }

            let device_name = utf16_slice_to_string(&dd.DeviceName);
            let adapter_name = utf16_slice_to_string(&dd.DeviceString);
            let is_primary = (dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE) != 0;
            let is_virtual = is_virtual_adapter_name(&adapter_name);

            let mut dm: DEVMODEW = std::mem::zeroed();
            dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            let dev_w: Vec<u16> = device_name.encode_utf16().chain(std::iter::once(0)).collect();
            if !EnumDisplaySettingsW(PCWSTR(dev_w.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
                continue;
            }

            // 查找该分辨率下支持的最高刷新率
            let mut max_hz = dm.dmDisplayFrequency;
            let mut mode_idx = 0u32;
            loop {
                let mut m: DEVMODEW = std::mem::zeroed();
                m.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
                if !EnumDisplaySettingsW(PCWSTR(dev_w.as_ptr()), windows::Win32::Graphics::Gdi::ENUM_DISPLAY_SETTINGS_MODE(mode_idx), &mut m).as_bool() {
                    break;
                }
                mode_idx += 1;
                if m.dmPelsWidth == dm.dmPelsWidth && m.dmPelsHeight == dm.dmPelsHeight {
                    if m.dmDisplayFrequency > max_hz {
                        max_hz = m.dmDisplayFrequency;
                    }
                }
            }

            displays.push(DisplayInfo {
                device_name,
                adapter_name,
                is_primary,
                is_virtual,
                width: dm.dmPelsWidth,
                height: dm.dmPelsHeight,
                refresh_hz: dm.dmDisplayFrequency,
                max_refresh_hz: max_hz,
            });
        }
    }
    displays
}

#[cfg(not(windows))]
pub fn enumerate_displays() -> Vec<DisplayInfo> {
    vec![]
}

#[cfg(windows)]
fn utf16_slice_to_string(slice: &[u16]) -> String {
    let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..len])
}

pub fn primary_display_resolution() -> Option<(u32, u32)> {
    let displays = enumerate_displays();
    displays
        .iter()
        .find(|d| d.is_primary)
        .or_else(|| displays.first())
        .map(|d| (d.width, d.height))
}

#[cfg(windows)]
pub fn apply_display_mode(
    device_name: &str,
    width: u32,
    height: u32,
    refresh_hz: u32,
) -> AppResult<()> {
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        ChangeDisplaySettingsExW, EnumDisplaySettingsW, CDS_UPDATEREGISTRY, DEVMODEW,
        DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY, DM_PELSWIDTH, DM_PELSHEIGHT,
        ENUM_CURRENT_SETTINGS,
    };

    let dev_w: Vec<u16> = device_name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut current: DEVMODEW = std::mem::zeroed();
        current.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if !EnumDisplaySettingsW(PCWSTR(dev_w.as_ptr()), ENUM_CURRENT_SETTINGS, &mut current).as_bool() {
            return Err(AppError::Display(format!("无法读取显示器 {device_name} 当前模式")));
        }

        // 若尚未备份，先保存原显示设置以便退出或崩溃后恢复
        let backup_path = display_backup_path();
        if !backup_path.exists() {
            let backup = DisplayBackup {
                device_name: device_name.to_string(),
                width: current.dmPelsWidth,
                height: current.dmPelsHeight,
                refresh_hz: current.dmDisplayFrequency,
                previous_power_scheme: get_active_power_scheme(),
            };
            if let Some(p) = backup_path.parent() {
                let _ = fs::create_dir_all(p);
            }
            let _ = fs::write(&backup_path, serde_json::to_string_pretty(&backup)?);
        }

        let mut target = current;
        target.dmPelsWidth = width;
        target.dmPelsHeight = height;
        target.dmDisplayFrequency = refresh_hz;
        target.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;

        let ret = ChangeDisplaySettingsExW(
            PCWSTR(dev_w.as_ptr()),
            Some(&target),
            None,
            CDS_UPDATEREGISTRY,
            None,
        );
        if ret != DISP_CHANGE_SUCCESSFUL {
            return Err(AppError::Display(format!(
                "切换显示模式 {width}x{height}@{refresh_hz}Hz 失败（Win32 代码 {}）",
                ret.0
            )));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn apply_display_mode(
    _device_name: &str,
    _width: u32,
    _height: u32,
    _refresh_hz: u32,
) -> AppResult<()> {
    Ok(())
}

/// 恢复备份的显示模式与电源计划（退出串流或异常崩溃重启后自动调用）
pub fn restore_display_backup() -> AppResult<bool> {
    let path = display_backup_path();
    if !path.is_file() {
        return Ok(false);
    }
    let raw = fs::read_to_string(&path)?;
    let backup: DisplayBackup = serde_json::from_str(&raw)?;
    let _ = fs::remove_file(&path);

    let _ = apply_display_mode_raw(
        &backup.device_name,
        backup.width,
        backup.height,
        backup.refresh_hz,
    );
    if let Some(guid) = backup.previous_power_scheme {
        let _ = restore_power_scheme(&guid);
    }
    let _ = set_keep_awake(false);
    Ok(true)
}

#[cfg(windows)]
fn apply_display_mode_raw(
    device_name: &str,
    width: u32,
    height: u32,
    refresh_hz: u32,
) -> AppResult<()> {
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        ChangeDisplaySettingsExW, EnumDisplaySettingsW, CDS_UPDATEREGISTRY, DEVMODEW,
        DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH,
        ENUM_CURRENT_SETTINGS,
    };
    let dev_w: Vec<u16> = device_name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut dm: DEVMODEW = std::mem::zeroed();
        dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if !EnumDisplaySettingsW(PCWSTR(dev_w.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
            return Ok(());
        }
        dm.dmPelsWidth = width;
        dm.dmPelsHeight = height;
        dm.dmDisplayFrequency = refresh_hz;
        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
        let ret = ChangeDisplaySettingsExW(
            PCWSTR(dev_w.as_ptr()),
            Some(&dm),
            None,
            CDS_UPDATEREGISTRY,
            None,
        );
        if ret != DISP_CHANGE_SUCCESSFUL {
            return Err(AppError::Display(format!("恢复显示模式失败: {}", ret.0)));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn apply_display_mode_raw(_: &str, _: u32, _: u32, _: u32) -> AppResult<()> {
    Ok(())
}

/// Sunshine prep-cmd 调用入口：`rhinelink.exe hook enter <office|game|headless>` / `hook leave`
pub fn run_hook_cli(action: &str, mode: Option<&str>) -> AppResult<()> {
    match action {
        "enter" => {
            let mode = mode.unwrap_or("office");
            let client_w: Option<u32> = std::env::var("SUNSHINE_CLIENT_WIDTH")
                .ok()
                .and_then(|s| s.parse().ok());
            let client_h: Option<u32> = std::env::var("SUNSHINE_CLIENT_HEIGHT")
                .ok()
                .and_then(|s| s.parse().ok());
            let client_fps: Option<u32> = std::env::var("SUNSHINE_CLIENT_FPS")
                .ok()
                .and_then(|s| s.parse().ok());

            let displays = enumerate_displays();
            let target_display = if mode == "headless" {
                displays
                    .iter()
                    .find(|d| d.is_virtual)
                    .or_else(|| displays.iter().find(|d| d.is_primary))
            } else {
                displays.iter().find(|d| d.is_primary).or_else(|| displays.first())
            };

            let _ = set_keep_awake(true);

            if mode == "game" {
                let _ = set_high_perf_power_scheme();
            }

            if let Some(disp) = target_display {
                let w = client_w.unwrap_or(disp.width);
                let h = client_h.unwrap_or(disp.height);
                let fps = client_fps
                    .unwrap_or(if mode == "game" { 120 } else { 60 })
                    .min(disp.max_refresh_hz.max(60));
                if w != disp.width || h != disp.height || fps != disp.refresh_hz {
                    if let Err(e) = apply_display_mode(&disp.device_name, w, h, fps) {
                        tracing::warn!("hook enter 调整显示模式失败（保持当前模式继续）: {e}");
                    }
                }
            }
            Ok(())
        }
        "leave" => {
            let _ = restore_display_backup()?;
            Ok(())
        }
        other => Err(AppError::InvalidInput(format!("未知 hook 动作: {other}"))),
    }
}
