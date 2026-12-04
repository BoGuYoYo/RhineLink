use crate::error::AppResult;
use crate::sunshine::api::{PrepCmd, SunshineApp, SunshineClient};
use std::path::Path;

pub fn build_rhinelink_apps(rhinelink_exe: &Path) -> Vec<SunshineApp> {
    let exe = format!("\"{}\"", rhinelink_exe.to_string_lossy());
    vec![
        SunshineApp {
            name: "RL·Desktop".to_string(),
            output: None,
            cmd: None,
            detached: vec![],
            prep_cmd: vec![PrepCmd {
                do_cmd: format!("{exe} hook enter office"),
                undo_cmd: format!("{exe} hook leave"),
                elevated: false,
            }],
            auto_detach: true,
            wait_all: true,
            index: -1,
        },
        SunshineApp {
            name: "RL·Game".to_string(),
            output: None,
            cmd: None,
            detached: vec![],
            prep_cmd: vec![PrepCmd {
                do_cmd: format!("{exe} hook enter game"),
                undo_cmd: format!("{exe} hook leave"),
                elevated: false,
            }],
            auto_detach: true,
            wait_all: true,
            index: -1,
        },
        SunshineApp {
            name: "RL·Headless".to_string(),
            output: None,
            cmd: None,
            detached: vec![],
            prep_cmd: vec![PrepCmd {
                do_cmd: format!("{exe} hook enter headless"),
                undo_cmd: format!("{exe} hook leave"),
                elevated: false,
            }],
            auto_detach: true,
            wait_all: true,
            index: -1,
        },
        SunshineApp {
            name: "RL·Steam".to_string(),
            output: None,
            cmd: None,
            detached: vec!["steam://open/bigpicture".to_string()],
            prep_cmd: vec![PrepCmd {
                do_cmd: format!("{exe} hook enter game"),
                undo_cmd: format!("{exe} hook leave"),
                elevated: false,
            }],
            auto_detach: true,
            wait_all: true,
            index: -1,
        },
    ]
}

/// 同步四个 `RL·*` 应用到 Sunshine，保留用户的其他自定义应用。
/// Sunshine 每次 POST /api/apps 后会按字母序重排 apps.json，因此每次写入前必须重新查询最新索引，避免错位覆盖。
pub async fn sync_rhinelink_apps(
    client: &SunshineClient,
    rhinelink_exe: &Path,
) -> AppResult<Vec<String>> {
    let desired = build_rhinelink_apps(rhinelink_exe);
    let mut synced = Vec::new();

    for mut app in desired {
        let existing = client.get_apps().await?;
        if let Some(found) = existing.iter().find(|e| e.name == app.name) {
            app.index = found.index;
        } else {
            app.index = -1;
        }
        client.save_app(&app).await?;
        synced.push(app.name);
    }

    Ok(synced)
}
