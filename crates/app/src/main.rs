#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::{path::PathBuf, sync::Arc};

use gpui::QuitMode;
use lcu::discover::{DirSource, ProcessSource};

fn main() {
    let mut args = std::env::args().skip(1);
    let mut mock: Option<PathBuf> = None;
    let mut relaunch: Option<u32> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            app::watchdog::FLAG => return app::watchdog::run(),
            "--mock" => mock = Some(args.next().map_or("mock-run".into(), PathBuf::from)),
            app::update::RELAUNCH_FLAG => {
                // 自动更新后由旧进程拉起：先等旧进程退出并清理备份
                relaunch = args.next().and_then(|s| s.parse().ok());
            }
            _ => {
                println!("用法：RustLeague [--mock <模拟后台的目录>]");
                return;
            }
        }
    }
    if let Some(pid) = relaunch {
        app::update::wait_and_cleanup(pid);
    }
    // 国服客户端只有 Windows 版，其他系统上只能连模拟后台
    let mock = mock.or((!cfg!(windows)).then(|| "mock-run".into()));
    // 真机模式下保证单实例：重复打开时直接唤醒已有窗口并退出，防止任务栏出现多个图标
    let instance = if mock.is_none() {
        match app::instance::SingleInstance::acquire() {
            Some(guard) => Some(guard),
            None => return,
        }
    } else {
        None
    };
    let source = source(mock.clone());
    gpui_platform::application().with_quit_mode(QuitMode::Explicit).run(move |cx| app::shell::launch(source, mock, instance, cx));
}

#[cfg(windows)]
fn source(mock: Option<PathBuf>) -> Arc<dyn ProcessSource> {
    match mock {
        Some(dir) => Arc::new(DirSource(dir)),
        None => Arc::new(lcu::discover::SystemSource),
    }
}

#[cfg(not(windows))]
fn source(mock: Option<PathBuf>) -> Arc<dyn ProcessSource> {
    Arc::new(DirSource(mock.unwrap_or("mock-run".into())))
}
