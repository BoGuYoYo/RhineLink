// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // 提权子任务入口：rhinelink.exe --elevated-task-pipe \\.\pipe\rhinelink-elev-... <token>
    if args.len() >= 4 && args[1] == "--elevated-task-pipe" {
        let _guard = rhinelink_lib::logging::init_logging("info");
        if let Err(e) = rhinelink_lib::elevate::run_elevated_task_pipe(&args[2], &args[3]) {
            tracing::error!("Elevated task failed: {e}");
            eprintln!("Elevated task failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    // EasyTier 虚拟网卡提权托管入口：rhinelink.exe --elevated-easytier-pipe \\.\pipe\rhinelink-et-... <token>
    if args.len() >= 4 && args[1] == "--elevated-easytier-pipe" {
        let _guard = rhinelink_lib::logging::init_logging("info");
        if let Err(e) = rhinelink_lib::easytier::runner::run_elevated_easytier_supervisor(&args[2], &args[3]) {
            tracing::error!("Elevated EasyTier supervisor failed: {e}");
            eprintln!("Elevated EasyTier supervisor failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    // Sunshine prep-cmd hook 入口：rhinelink.exe hook enter <office|game|headless> | hook leave
    if args.len() >= 3 && args[1] == "hook" {
        let _guard = rhinelink_lib::logging::init_logging("info");
        let action = args[2].as_str();
        let mode = args.get(3).map(|s| s.as_str());
        if let Err(e) = rhinelink_lib::display::run_hook_cli(action, mode) {
            tracing::error!("Hook ({action}) failed: {e}");
            eprintln!("Hook failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    rhinelink_lib::run();
}
