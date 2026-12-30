//! 看门狗：本程序不管怎么结束，官方界面都要能回来。
//!
//! 主程序启动时带起一个同名子进程，凭证只经匿名管道传给它，不进命令行、不落盘。
//! 管道断开就说明主程序没了（正常退出、崩溃、被结束进程都一样），子进程随即请求后台打开官方界面。

use std::{
    io::{BufRead, Write},
    process::{ChildStdin, Command, Stdio},
    sync::{Arc, Mutex},
};

use lcu::Credentials;

pub const FLAG: &str = "--watchdog";

#[derive(Default)]
struct State {
    pipe: Option<ChildStdin>,
    creds: Option<Credentials>,
    /// 官方界面是不是由本程序关着；用户已切回官方界面时不需要恢复
    ours: bool,
}

#[derive(Clone, Default)]
pub struct Watchdog(Arc<Mutex<State>>);

impl Watchdog {
    pub fn spawn() -> Self {
        let dog = Self::default();
        let Ok(exe) = std::env::current_exe() else { return dog };
        let mut command = Command::new(exe);
        command.arg(FLAG).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        match command.spawn() {
            Ok(child) => dog.0.lock().unwrap().pipe = child.stdin,
            Err(e) => eprintln!("看门狗没有启动成功，异常退出时需要手动打开官方界面：{e}"),
        }
        dog
    }

    pub fn credentials(&self, creds: Option<&Credentials>) {
        let mut state = self.0.lock().unwrap();
        state.creds = creds.cloned();
        state.tell();
    }

    pub fn set_ours(&self, ours: bool) {
        let mut state = self.0.lock().unwrap();
        if state.ours != ours {
            state.ours = ours;
            state.tell();
        }
    }

    /// 明确撤防：用户选择“仅退出 RustLeague”或“退出全部”时，退出后不要再把官方界面拉回来。
    pub fn disarm(&self) {
        let mut state = self.0.lock().unwrap();
        state.ours = false;
        state.creds = None;
        state.tell();
    }
}

impl State {
    fn tell(&mut self) {
        let line = match &self.creds {
            Some(c) if self.ours => format!("{} {} {}\n", c.pid, c.port, c.token),
            _ => "-\n".into(),
        };
        if let Some(pipe) = &mut self.pipe {
            let _ = pipe.write_all(line.as_bytes()).and_then(|()| pipe.flush());
        }
    }
}

fn parse(line: &str) -> Option<Credentials> {
    let mut parts = line.split_whitespace();
    let (pid, port, token) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.to_string());
    Some(Credentials { pid, port, token })
}

/// 子进程入口：读到管道断开为止。
pub fn run() {
    let mut last = None;
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        last = parse(&line);
    }
    if let Some(creds) = last {
        // 无论主程序正常退出还是崩溃，先恢复原生音频、唤回官方界面并确保隐藏窗口 100% 还原可见
        crate::ux_audio::set_ux_muted(false);
        let _ = lcu::engine::restore_official_ux(&creds);
        crate::ux_suppress::restore_all_ux_windows();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dash_means_nothing_to_restore() {
        assert!(parse("-").is_none());
        let c = parse("12 3456 tok-en_").unwrap();
        assert_eq!((c.pid, c.port, c.token.as_str()), (12, 3456, "tok-en_"));
    }
}
