//! 找到正在运行的客户端并取得凭证。
//!
//! 优先读 LeagueClientUx.exe 的命令行；读不到（界面已被关掉或权限不足）时再看 LeagueClient.exe
//! 目录下的 lockfile。全程只读，不改客户端文件，不打开游戏进程。

use std::path::PathBuf;

use crate::creds::{Credentials, parse_command_line, parse_lockfile, parse_platform};

/// 一次探测的结果。不含端口和密码以外的敏感信息，凭证本身不进入 `Debug`。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub client_pid: Option<u32>,
    pub ux_running: bool,
    /// 官方界面在运行，但读不到它的命令行：多半是对方以管理员身份运行。
    pub ux_unreadable: bool,
    /// 官方界面的窗口是否显示在桌面上（没有最小化）；看不出来时为 `None`
    pub ux_visible: Option<bool>,
    pub creds: Option<Credentials>,
}

/// 原始进程信息的来源。Windows 读真实进程，模拟环境读一个目录。
pub trait ProcessSource: Send + Sync + 'static {
    fn client_pid(&self) -> Option<u32>;
    /// 每个官方界面进程一项；读不到命令行的给 `None`。
    fn ux_command_lines(&self) -> Vec<Option<String>>;
    /// 官方界面窗口是否正显示着。只查窗口状态，不碰窗口内容。
    fn ux_visible(&self) -> Option<bool> {
        None
    }
    /// 直接请求窗口管理器把官方界面窗口最小化（不打开进程、不碰内存）。
    /// 外服和匹配确认时后台的 `ux-minimize` 有时不生效，由这一步兜底。
    fn minimize_ux(&self) {}
    /// 正在运行的 `LeagueClient.exe` 所在目录，用于记住客户端安装位置。
    fn client_dir(&self) -> Option<PathBuf> {
        None
    }
    fn lockfile(&self) -> Option<String>;
}

pub fn probe(source: &dyn ProcessSource) -> Probe {
    let lines = source.ux_command_lines();
    let client_pid = source.client_pid();
    let from_line = lines.iter().flatten().find_map(|l| parse_command_line(l));
    let ux_unreadable = !lines.is_empty() && from_line.is_none();
    let creds = from_line.or_else(|| {
        // lockfile 可能是上次异常退出留下的，进程号对得上才可信。
        source.lockfile().and_then(|t| parse_lockfile(&t)).filter(|c| Some(c.pid) == client_pid)
    });
    let ux_visible = if lines.is_empty() { Some(false) } else { source.ux_visible() };
    Probe { client_pid, ux_running: !lines.is_empty(), ux_unreadable, ux_visible, creds }
}

/// 所在大区编号，只在官方界面的命令行里有。要读进程，别在界面线程调用。
pub fn platform(source: &dyn ProcessSource) -> Option<String> {
    source.ux_command_lines().iter().flatten().find_map(|l| parse_platform(l))
}

/// 模拟环境：mock-lcu 把“进程状态”写成一个目录里的几个文件。
pub struct DirSource(pub PathBuf);

impl DirSource {
    fn read(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.0.join(name)).ok()
    }
}

impl ProcessSource for DirSource {
    fn client_pid(&self) -> Option<u32> {
        self.read("client.pid")?.trim().parse().ok()
    }

    fn ux_command_lines(&self) -> Vec<Option<String>> {
        // 空文件表示“进程在，但命令行读不到”。
        self.read("ux.cmdline").map(|s| (!s.is_empty()).then_some(s)).into_iter().collect()
    }

    fn ux_visible(&self) -> Option<bool> {
        Some(self.read("ux.visible").is_some())
    }

    fn lockfile(&self) -> Option<String> {
        self.read("lockfile")
    }
}

#[cfg(windows)]
pub use win::SystemSource;

#[cfg(windows)]
mod win {
    use std::{ffi::c_void, path::PathBuf};

    use windows::{
        Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS},
        Win32::{
            Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT, UNICODE_STRING},
            System::{
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
                },
                Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
            },
            UI::WindowsAndMessaging::{
                EnumWindows, GetWindowRect, GetWindowThreadProcessId, HWND_NOTOPMOST, IsIconic, IsWindowVisible,
                SW_SHOWMINNOACTIVE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindowAsync,
            },
        },
        core::{BOOL, PWSTR},
    };

    use super::ProcessSource;

    /// 只申请 `PROCESS_QUERY_LIMITED_INFORMATION`：足够读命令行和路径，读不了内存。
    pub struct SystemSource;

    struct Handle(HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    fn pids(name: &str) -> Vec<u32> {
        let mut found = Vec::new();
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
            let snapshot = Handle(snapshot);
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snapshot.0, &mut entry).is_ok();
            while more {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(name) {
                    found.push(entry.th32ProcessID);
                }
                more = Process32NextW(snapshot.0, &mut entry).is_ok();
            }
        }
        found
    }

    fn open(pid: u32) -> Option<Handle> {
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().map(Handle) }
    }

    fn command_line(pid: u32) -> Option<String> {
        const PROCESS_COMMAND_LINE_INFORMATION: PROCESSINFOCLASS = PROCESSINFOCLASS(60);
        let process = open(pid)?;
        unsafe {
            let mut len = 0u32;
            // 第一次调用只为取得所需长度，必然返回错误码。
            let _ = NtQueryInformationProcess(process.0, PROCESS_COMMAND_LINE_INFORMATION, std::ptr::null_mut(), 0, &mut len);
            if len == 0 || len > 1 << 20 {
                return None;
            }
            // 用 u64 保证 UNICODE_STRING 的对齐。
            let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
            NtQueryInformationProcess(
                process.0,
                PROCESS_COMMAND_LINE_INFORMATION,
                buffer.as_mut_ptr().cast::<c_void>(),
                len,
                &mut len,
            )
            .ok()
            .ok()?;
            let text = &*buffer.as_ptr().cast::<UNICODE_STRING>();
            if text.Buffer.is_null() {
                return None;
            }
            let units = std::slice::from_raw_parts(text.Buffer.0, text.Length as usize / 2);
            Some(String::from_utf16_lossy(units))
        }
    }

    fn image_path(pid: u32) -> Option<PathBuf> {
        let process = open(pid)?;
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len).ok()?;
        }
        Some(PathBuf::from(String::from_utf16_lossy(&buffer[..len as usize])))
    }

    struct Search {
        pids: Vec<u32>,
        windows: Vec<HWND>,
    }

    /// 只看窗口属于谁、是否可见、是否最小化和大小；太小的是它的辅助窗口，不算。
    unsafe extern "system" fn look(window: HWND, state: LPARAM) -> BOOL {
        unsafe {
            let search = &mut *(state.0 as *mut Search);
            let (mut pid, mut area) = (0u32, RECT::default());
            GetWindowThreadProcessId(window, Some(&mut pid));
            if search.pids.contains(&pid)
                && IsWindowVisible(window).as_bool()
                && !IsIconic(window).as_bool()
                && GetWindowRect(window, &mut area).is_ok()
                && area.right - area.left >= 400
                && area.bottom - area.top >= 300
            {
                search.windows.push(window);
            }
            true.into()
        }
    }

    fn visible_ux_windows() -> Vec<HWND> {
        let mut search = Search { pids: pids("LeagueClientUx.exe"), windows: Vec::new() };
        if search.pids.is_empty() {
            return Vec::new();
        }
        let _ = unsafe { EnumWindows(Some(look), LPARAM(&raw mut search as isize)) };
        search.windows
    }

    impl ProcessSource for SystemSource {
        fn ux_visible(&self) -> Option<bool> {
            Some(!visible_ux_windows().is_empty())
        }

        fn minimize_ux(&self) {
            for window in visible_ux_windows() {
                unsafe {
                    // 先解除原生客户端在就位确认/选人末期可能挂上的置顶标记，避免固定在屏幕上盖住其他窗口
                    let _ = SetWindowPos(
                        window,
                        Some(HWND_NOTOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                    );
                    let _ = ShowWindowAsync(window, SW_SHOWMINNOACTIVE);
                }
            }
        }

        fn client_dir(&self) -> Option<PathBuf> {
            image_path(self.client_pid()?)?.parent().map(PathBuf::from)
        }

        fn client_pid(&self) -> Option<u32> {
            pids("LeagueClient.exe").first().copied()
        }

        fn ux_command_lines(&self) -> Vec<Option<String>> {
            pids("LeagueClientUx.exe").into_iter().map(command_line).collect()
        }

        fn lockfile(&self) -> Option<String> {
            let dir = self.client_dir()?;
            std::fs::read_to_string(dir.join("lockfile")).ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        pid: Option<u32>,
        ux: Vec<Option<String>>,
        lock: Option<&'static str>,
    }
    impl ProcessSource for Fake {
        fn client_pid(&self) -> Option<u32> {
            self.pid
        }
        fn ux_command_lines(&self) -> Vec<Option<String>> {
            self.ux.clone()
        }
        fn lockfile(&self) -> Option<String> {
            self.lock.map(Into::into)
        }
    }

    const LINE: &str = r#""x" "--remoting-auth-token=tok" "--app-port=10" "--app-pid=7""#;

    #[test]
    fn command_line_wins_over_lockfile() {
        let p = probe(&Fake { pid: Some(7), ux: vec![Some(LINE.into())], lock: Some("LeagueClient:7:11:other:https") });
        assert_eq!(p.creds.unwrap().port, 10);
        assert!(p.ux_running && !p.ux_unreadable);
    }

    #[test]
    fn falls_back_to_lockfile_when_unreadable() {
        let p = probe(&Fake { pid: Some(7), ux: vec![None], lock: Some("LeagueClient:7:11:other:https") });
        assert_eq!(p.creds.unwrap().port, 11);
        assert!(p.ux_unreadable);
    }

    #[test]
    fn stale_lockfile_is_ignored() {
        let p = probe(&Fake { pid: Some(8), ux: vec![], lock: Some("LeagueClient:7:11:other:https") });
        assert!(p.creds.is_none());
        let p = probe(&Fake { pid: None, ux: vec![], lock: Some("LeagueClient:7:11:other:https") });
        assert!(p.creds.is_none());
    }
}
