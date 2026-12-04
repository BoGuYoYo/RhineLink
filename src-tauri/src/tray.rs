use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Runtime};

pub fn setup_tray<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let show_item = MenuItem::with_id(app, "show", "打开 RhineLink 主界面", true, None::<&str>)?;
    let quick_office = MenuItem::with_id(app, "quick_office", "快速办公连接（最近主机）", true, None::<&str>)?;
    let quick_game = MenuItem::with_id(app, "quick_game", "快速游戏连接（最近主机）", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let toggle_host = MenuItem::with_id(app, "toggle_host", "切换 Host 被控模式", true, None::<&str>)?;
    let diag_item = MenuItem::with_id(app, "diagnostics", "一键链路诊断", true, None::<&str>)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "退出 RhineLink", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[
            &show_item,
            &quick_office,
            &quick_game,
            &sep1,
            &toggle_host,
            &diag_item,
            &sep2,
            &quit_item,
        ],
    )?;

    let mut builder = TrayIconBuilder::with_id("rhinelink-tray")
        .menu(&menu)
        .tooltip("RhineLink · 办公与游戏远程编排")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "quick_office" => {
                show_main_window(app);
                let _ = app.emit("tray://quick-connect", "office");
            }
            "quick_game" => {
                show_main_window(app);
                let _ = app.emit("tray://quick-connect", "game");
            }
            "toggle_host" => {
                let _ = app.emit("tray://toggle-host", ());
            }
            "diagnostics" => {
                show_main_window(app);
                let _ = app.emit("tray://navigate", "/diagnostics");
            }
            "quit" => {
                if let Some(rt) = app.try_state::<crate::commands::AppRuntimeState>() {
                    rt.clipboard.shutdown();
                    rt.managed_sunshine.stop();
                    let _ = crate::power::set_keep_awake(false);
                    let sess = rt.session.clone();
                    let srv = rt.agent_server.clone();
                    let cb = rt.clipboard.clone();
                    let app_clone = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = sess.stop_session(None, false, Some(&cb), None).await;
                        srv.stop().await;
                        app_clone.exit(0);
                    });
                    return;
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;
    Ok(())
}

pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
