//! Windows 事件驱动毫秒级压制原生客户端（`LeagueClientUx.exe`）弹窗与抢焦点。
//!
//! 安全边界（严格遵守，绝不越界）：
//! - 使用 `SetWinEventHook(..., WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)`，**零 DLL 注入**；
//! - 绝不调用 `OpenProcess`，绝不读写任何进程内存，绝不修改客户端文件；
//! - 严格仅按 `LeagueClientUx.exe` PID + 顶层主窗口过滤，**绝不触碰游戏本体 `League of Legends.exe`**；
//! - 压制方式采用 `HWND_NOTOPMOST` + `HWND_BOTTOM` + `SW_HIDE`，不改窗口坐标、尺寸与 `GWL_STYLE/EXSTYLE`；
//! - 100% 可逆：切回官方界面、退出 RustLeague、或崩溃由看门狗恢复时，均将隐藏的官方窗口完整还原。

#[cfg(any(target_os = "windows", test))]
use std::collections::VecDeque;

/// 关闭压制时如何处理此前隐藏的原生客户端窗口。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreMode {
    /// 保持现状不动（例如进入 `GAME_STARTING` / `InGame`，绝不把官方界面拉回前台盖住游戏）
    None,
    /// 完整还原并显示到前台（用户点“切回官方界面”、默认退出恢复、或看门狗崩溃兜底）
    Foreground,
    /// 恢复为最小化留在任务栏（用户选择“仅退出 RustLeague”，既不突然弹脸，又能从任务栏点开）
    Minimized,
}

/// 压制防打架限流器（纯逻辑，全平台可单测）：
/// - 40ms 内的同一窗口连续事件合并为一次（例如 `SHOW` 与 `FOREGROUND` 相隔 1ms 到达）
/// - 2 秒内超过 12 次独立压制则自动冷却 3 秒，防止极端环境下与系统/CEF 死循环抢占
#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Default)]
pub(crate) struct Limiter {
    last_at: Option<u64>,
    recent: VecDeque<u64>,
    cooldown_until: u64,
}

#[cfg(any(target_os = "windows", test))]
impl Limiter {
    const MERGE_MS: u64 = 40;
    const WINDOW_MS: u64 = 2_000;
    const MAX_IN_WINDOW: usize = 12;
    const COOLDOWN_MS: u64 = 3_000;

    pub(crate) fn allow(&mut self, now_ms: u64) -> bool {
        if now_ms < self.cooldown_until {
            return false;
        }
        if self.last_at.is_some_and(|t| now_ms.saturating_sub(t) < Self::MERGE_MS) {
            return false;
        }
        while self.recent.front().is_some_and(|&t| now_ms.saturating_sub(t) >= Self::WINDOW_MS) {
            self.recent.pop_front();
        }
        if self.recent.len() >= Self::MAX_IN_WINDOW {
            self.cooldown_until = now_ms + Self::COOLDOWN_MS;
            self.recent.clear();
            return false;
        }
        self.last_at = Some(now_ms);
        self.recent.push_back(now_ms);
        true
    }

    pub(crate) fn reset(&mut self) {
        self.last_at = None;
        self.recent.clear();
        self.cooldown_until = 0;
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::{
        sync::{
            Mutex, OnceLock,
            atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering},
        },
        time::Instant,
    };

    use windows::{
        Win32::{
            Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM},
            System::{
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
                },
                Threading::GetCurrentThreadId,
            },
            UI::{
                Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
                WindowsAndMessaging::{
                    CHILDID_SELF, DispatchMessageW, EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
                    EnumWindows, GA_ROOT, GW_OWNER, GetAncestor, GetClassNameW, GetForegroundWindow, GetMessageW, GetWindow,
                    GetWindowRect, GetWindowThreadProcessId, HWND_BOTTOM, HWND_NOTOPMOST, IsWindow, IsWindowVisible, MSG,
                    OBJID_WINDOW, PostThreadMessageW, SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWMINNOACTIVE, SWP_ASYNCWINDOWPOS,
                    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetWindowPos, ShowWindowAsync, TranslateMessage,
                    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_USER,
                },
            },
        },
        core::BOOL,
    };

    use super::{Limiter, RestoreMode};

    const WM_SYNC: u32 = WM_USER + 1;
    const PID_REFRESH_MIN_MS: u64 = 150;
    const REFOCUS_COOLDOWN_MS: u64 = 300;

    static START: OnceLock<Instant> = OnceLock::new();
    static ACTIVE: AtomicBool = AtomicBool::new(false);
    static LAST_NON_UX_FG: AtomicIsize = AtomicIsize::new(0);
    static LAST_PID_REFRESH: AtomicU64 = AtomicU64::new(0);
    static LAST_REFOCUS: AtomicU64 = AtomicU64::new(0);
    static HOOK_TID: AtomicU32 = AtomicU32::new(0);
    static STATE: OnceLock<Mutex<Inner>> = OnceLock::new();

    #[derive(Default)]
    struct Inner {
        ux_pids: Vec<u32>,
        hidden_hwnds: Vec<isize>,
        limiter: Limiter,
    }

    fn state() -> &'static Mutex<Inner> {
        STATE.get_or_init(|| Mutex::new(Inner::default()))
    }

    fn now_ms() -> u64 {
        START.get_or_init(Instant::now).elapsed().as_millis() as u64
    }

    fn snapshot_ux_pids() -> Vec<u32> {
        let mut found = Vec::new();
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case("LeagueClientUx.exe") {
                    found.push(entry.th32ProcessID);
                }
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        found
    }

    fn refresh_ux_pids(force: bool) {
        let now = now_ms();
        let prev = LAST_PID_REFRESH.load(Ordering::Relaxed);
        if !force && now.saturating_sub(prev) < PID_REFRESH_MIN_MS {
            return;
        }
        LAST_PID_REFRESH.store(now, Ordering::Relaxed);
        let pids = snapshot_ux_pids();
        if let Ok(mut guard) = state().lock() {
            guard.ux_pids = pids;
        }
    }

    fn is_rclient_class(hwnd: HWND) -> bool {
        let mut buf = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, &mut buf) };
        len > 0 && String::from_utf16_lossy(&buf[..len as usize]).eq_ignore_ascii_case("RCLIENT")
    }

    fn is_ux_main_window(hwnd: HWND, pid: u32, include_hidden: bool) -> bool {
        if hwnd.0.is_null() || pid == 0 || pid == std::process::id() {
            return false;
        }
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() {
                return false;
            }
            if !include_hidden && !IsWindowVisible(hwnd).as_bool() {
                return false;
            }
            if GetAncestor(hwnd, GA_ROOT) != hwnd {
                return false;
            }
            if GetWindow(hwnd, GW_OWNER).ok().is_some_and(|owner| !owner.0.is_null()) {
                return false;
            }
        }
        if is_rclient_class(hwnd) {
            return true;
        }
        let mut rect = RECT::default();
        let ok = unsafe { GetWindowRect(hwnd, &mut rect).is_ok() };
        ok && rect.right - rect.left >= 400 && rect.bottom - rect.top >= 300
    }

    fn is_known_ux_pid(pid: u32, hwnd: HWND) -> bool {
        if pid == 0 || pid == std::process::id() {
            return false;
        }
        let known = state().lock().is_ok_and(|g| g.ux_pids.contains(&pid));
        if known {
            return true;
        }
        // 冷重启的 LeagueClientUx.exe 首次 SHOW 可能早于 300ms 轮询：看到 RCLIENT 类名立刻校验进程名
        if is_rclient_class(hwnd) {
            refresh_ux_pids(false);
            return state().lock().is_ok_and(|g| g.ux_pids.contains(&pid));
        }
        false
    }

    fn suppress_hwnd(hwnd: HWND, restore_rustleague_fg: bool) {
        let now = now_ms();
        let allowed = state().lock().is_ok_and(|mut g| {
            if !g.limiter.allow(now) {
                return false;
            }
            let raw = hwnd.0 as isize;
            if !g.hidden_hwnds.contains(&raw) {
                g.hidden_hwnds.push(raw);
            }
            true
        });
        if !allowed {
            return;
        }
        unsafe {
            // 先剥离置顶并压到最底层，再直接隐藏（不改坐标/尺寸/窗口样式，无最小化动画闪烁）
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            );
            let _ =
                SetWindowPos(hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
            let _ = ShowWindowAsync(hwnd, SW_HIDE);

            // 仅当原生客户端刚从 RustLeague 手里抢走焦点时温和还回；用户在看浏览器等其他软件时不打扰
            if restore_rustleague_fg {
                let prev = HWND(LAST_NON_UX_FG.load(Ordering::Acquire) as *mut _);
                if !prev.0.is_null() && IsWindow(Some(prev)).as_bool() && IsWindowVisible(prev).as_bool() {
                    let mut prev_pid = 0u32;
                    GetWindowThreadProcessId(prev, Some(&mut prev_pid));
                    if prev_pid == std::process::id() {
                        let last = LAST_REFOCUS.load(Ordering::Relaxed);
                        if now.saturating_sub(last) >= REFOCUS_COOLDOWN_MS && GetForegroundWindow() != prev {
                            LAST_REFOCUS.store(now, Ordering::Relaxed);
                            let _ = SetForegroundWindow(prev);
                        }
                    }
                }
            }
        }
    }

    fn suppress_visible_now() {
        if !ACTIVE.load(Ordering::Acquire) {
            return;
        }
        refresh_ux_pids(true);
        let pids = state().lock().map(|g| g.ux_pids.clone()).unwrap_or_default();
        if pids.is_empty() {
            return;
        }
        struct Sweep {
            pids: Vec<u32>,
            found: Vec<HWND>,
        }
        unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
            unsafe {
                let sweep = &mut *(lparam.0 as *mut Sweep);
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if sweep.pids.contains(&pid) && is_ux_main_window(hwnd, pid, false) {
                    sweep.found.push(hwnd);
                }
                true.into()
            }
        }
        let mut sweep = Sweep { pids, found: Vec::new() };
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut sweep as isize)) };
        for hwnd in sweep.found {
            suppress_hwnd(hwnd, false);
        }
    }

    pub fn restore_ux_windows(mode: RestoreMode) {
        if mode == RestoreMode::None {
            return;
        }
        let mut targets: Vec<HWND> = state()
            .lock()
            .map(|mut g| std::mem::take(&mut g.hidden_hwnds).into_iter().map(|raw| HWND(raw as *mut _)).collect())
            .unwrap_or_default();

        // 兜底枚举当前所有 LeagueClientUx.exe 顶层窗口（含隐藏窗口），保证崩溃重启后看门狗也能 100% 找回
        let pids = snapshot_ux_pids();
        if !pids.is_empty() {
            struct Find {
                pids: Vec<u32>,
                found: Vec<HWND>,
            }
            unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
                unsafe {
                    let find = &mut *(lparam.0 as *mut Find);
                    let mut pid = 0u32;
                    GetWindowThreadProcessId(hwnd, Some(&mut pid));
                    if find.pids.contains(&pid) && is_ux_main_window(hwnd, pid, true) {
                        find.found.push(hwnd);
                    }
                    true.into()
                }
            }
            let mut find = Find { pids, found: Vec::new() };
            let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut find as isize)) };
            for hwnd in find.found {
                if !targets.contains(&hwnd) {
                    targets.push(hwnd);
                }
            }
        }

        for hwnd in targets {
            unsafe {
                if !IsWindow(Some(hwnd)).as_bool() {
                    continue;
                }
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_NOTOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                );
                match mode {
                    RestoreMode::Foreground => {
                        let _ = ShowWindowAsync(hwnd, SW_SHOW);
                        let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                        let _ = SetForegroundWindow(hwnd);
                    }
                    RestoreMode::Minimized => {
                        if !IsWindowVisible(hwnd).as_bool() {
                            let _ = ShowWindowAsync(hwnd, SW_SHOWMINNOACTIVE);
                        }
                    }
                    RestoreMode::None => {}
                }
            }
        }
    }

    unsafe extern "system" fn on_win_event(
        _hook: HWINEVENTHOOK,
        event: u32,
        hwnd: HWND,
        id_object: i32,
        id_child: i32,
        _event_thread: u32,
        _event_time: u32,
    ) {
        if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 || hwnd.0.is_null() {
            return;
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if event == EVENT_SYSTEM_FOREGROUND && !is_known_ux_pid(pid, hwnd) {
            LAST_NON_UX_FG.store(hwnd.0 as isize, Ordering::Release);
            return;
        }
        if !ACTIVE.load(Ordering::Acquire) {
            return;
        }
        if is_known_ux_pid(pid, hwnd) && is_ux_main_window(hwnd, pid, false) {
            suppress_hwnd(hwnd, event == EVENT_SYSTEM_FOREGROUND);
        }
    }

    pub struct UxSuppressor {
        enabled: bool,
        last_ux_running: bool,
        running: bool,
    }

    impl UxSuppressor {
        pub fn spawn() -> Self {
            let _ = std::thread::Builder::new().name("ux-suppress".into()).spawn(|| unsafe {
                let tid = GetCurrentThreadId();
                HOOK_TID.store(tid, Ordering::Release);
                let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
                let hooks = [
                    SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(on_win_event), 0, 0, flags),
                    SetWinEventHook(EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZEEND, None, Some(on_win_event), 0, 0, flags),
                    SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_win_event), 0, 0, flags),
                ];
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if msg.message == WM_SYNC {
                        suppress_visible_now();
                    } else {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                for hook in hooks {
                    if !hook.is_invalid() {
                        let _ = UnhookWinEvent(hook);
                    }
                }
                HOOK_TID.store(0, Ordering::Release);
            });
            Self { enabled: false, last_ux_running: false, running: true }
        }

        #[cfg(test)]
        pub fn noop() -> Self {
            Self { enabled: false, last_ux_running: false, running: false }
        }

        pub fn sync(&mut self, want_suppress: bool, ux_running: bool, restore_on_disable: RestoreMode) {
            if !self.running {
                return;
            }
            let was = self.enabled;
            let ux_just_appeared = ux_running && !self.last_ux_running;
            self.enabled = want_suppress;
            self.last_ux_running = ux_running;

            if want_suppress {
                if !was {
                    if let Ok(mut g) = state().lock() {
                        g.limiter.reset();
                    }
                    ACTIVE.store(true, Ordering::Release);
                }
                if !was || ux_just_appeared {
                    let tid = HOOK_TID.load(Ordering::Acquire);
                    if tid != 0 {
                        unsafe {
                            let _ = PostThreadMessageW(tid, WM_SYNC, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            } else if was {
                ACTIVE.store(false, Ordering::Release);
                restore_ux_windows(restore_on_disable);
            }
        }

        pub fn shutdown(&mut self, restore: RestoreMode) {
            if !self.running {
                return;
            }
            self.running = false;
            self.enabled = false;
            ACTIVE.store(false, Ordering::Release);
            restore_ux_windows(restore);
            let tid = HOOK_TID.load(Ordering::Acquire);
            if tid != 0 {
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
                }
            }
        }
    }

    pub fn restore_all_ux_windows() {
        restore_ux_windows(RestoreMode::Foreground);
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::RestoreMode;

    pub struct UxSuppressor;

    impl UxSuppressor {
        pub fn spawn() -> Self {
            Self
        }

        #[cfg(test)]
        pub fn noop() -> Self {
            Self
        }

        pub fn sync(&mut self, _want_suppress: bool, _ux_running: bool, _restore_on_disable: RestoreMode) {}

        pub fn shutdown(&mut self, _restore: RestoreMode) {}
    }

    pub fn restore_all_ux_windows() {}
}

pub use imp::{UxSuppressor, restore_all_ux_windows};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter_merges_burst_events_and_circuit_breaks_runaway_loops() {
        let mut lim = Limiter::default();
        assert!(lim.allow(100));
        // 40ms 内的 SHOW + FOREGROUND 同源事件合并为一次
        assert!(!lim.allow(105));
        assert!(!lim.allow(139));
        assert!(lim.allow(140));

        // 连续 12 次高频事件（每 100ms 一次）后触发 3 秒防打架熔断
        let mut lim = Limiter::default();
        for i in 0..12 {
            assert!(lim.allow(1_000 + i * 100), "第 {i} 次应允许");
        }
        assert!(!lim.allow(2_200), "第 13 次应熔断防止死循环");
        assert!(!lim.allow(5_199), "冷却期内仍拒绝");
        assert!(lim.allow(5_200), "3 秒冷却结束后恢复");
        lim.reset();
        assert!(lim.allow(0), "reset 后应立即恢复允许");
    }

    #[test]
    fn limiter_allows_normal_bp_cadence_indefinitely() {
        let mut lim = Limiter::default();
        // BP 期间每 2 秒弹一次，持续 40 次绝不误触发熔断
        for i in 0..40 {
            assert!(lim.allow(1_000 + i * 2_000), "正常 BP 节奏第 {i} 次不应熔断");
        }
    }
}
