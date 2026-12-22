#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::{path::PathBuf, sync::Arc};

use gpui::QuitMode;
use lcu::discover::{DirSource, ProcessSource};

fn main() {
    let mut args = std::env::args().skip(1);
    let mut mock: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            app::watchdog::FLAG => return app::watchdog::run(),
            "--mock" => mock = Some(args.next().map_or("mock-run".into(), PathBuf::from)),
            _ => {
                println!("用法：RustLeague [--mock <模拟后台的目录>]");
                return;
            }
        }
    }
    let source = source(mock);
    gpui_platform::application().with_quit_mode(QuitMode::Explicit).run(move |cx| app::shell::launch(source, cx));
}

#[cfg(windows)]
fn source(mock: Option<PathBuf>) -> Arc<dyn ProcessSource> {
    match mock {
        Some(dir) => Arc::new(DirSource(dir)),
        None => Arc::new(lcu::discover::SystemSource),
    }
}

/// 国服客户端只有 Windows 版，其他系统上只能连模拟后台。
#[cfg(not(windows))]
fn source(mock: Option<PathBuf>) -> Arc<dyn ProcessSource> {
    Arc::new(DirSource(mock.unwrap_or("mock-run".into())))
}
