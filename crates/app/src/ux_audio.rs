//! 静音原生客户端（`LeagueClient.exe` / `LeagueClientUx.exe` / `LeagueClientUxRender.exe`）的 Windows 音频会话。
//!
//! 仅调用系统标准 Core Audio（WASAPI）音量合成器接口（与系统音量合成器相同），不打开目标进程、
//! 不读写内存、不注入、不修改任何客户端文件，也绝不触碰游戏本体 `League of Legends.exe`。
//! 除遍历静音现有会话外，还通过 `IAudioSessionNotification` 监听新音频会话创建，在原生客户端新开声音的
//! 毫秒级第一时间静音，避免 500ms 轮询空窗漏出第一声提示音。

#[cfg(target_os = "windows")]
mod imp {
    use std::{
        sync::{
            Mutex, OnceLock,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::Duration,
    };

    use windows::{
        Win32::{
            Foundation::CloseHandle,
            Media::Audio::{
                DEVICE_STATE_ACTIVE, IAudioSessionControl, IAudioSessionControl2, IAudioSessionManager2,
                IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDeviceEnumerator, ISimpleAudioVolume,
                MMDeviceEnumerator, eRender,
            },
            System::{
                Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
                },
            },
        },
        core::{Interface, Ref, Result as WinResult, implement},
    };

    static WANT_MUTE: AtomicBool = AtomicBool::new(false);
    static AUDIO_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    static WATCH_TX: OnceLock<mpsc::Sender<bool>> = OnceLock::new();

    fn is_target_process(name: &str) -> bool {
        name.eq_ignore_ascii_case("LeagueClient.exe")
            || name.eq_ignore_ascii_case("LeagueClientUx.exe")
            || name.eq_ignore_ascii_case("LeagueClientUxRender.exe")
    }

    fn snapshot_client_pids() -> Vec<u32> {
        let mut found = Vec::new();
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if is_target_process(&name) {
                    found.push(entry.th32ProcessID);
                }
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        found
    }

    #[implement(IAudioSessionNotification)]
    struct SessionWatcher;

    impl IAudioSessionNotification_Impl for SessionWatcher_Impl {
        fn OnSessionCreated(&self, new_session: Ref<'_, IAudioSessionControl>) -> WinResult<()> {
            if !WANT_MUTE.load(Ordering::Acquire) {
                return Ok(());
            }
            let Some(ctrl) = new_session.as_ref() else { return Ok(()) };
            unsafe {
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else { return Ok(()) };
                let Ok(pid) = ctrl2.GetProcessId() else { return Ok(()) };
                if pid != 0
                    && snapshot_client_pids().contains(&pid)
                    && let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>()
                {
                    let _ = vol.SetMute(true, std::ptr::null());
                }
            }
            Ok(())
        }
    }

    fn ensure_watcher(active: bool) {
        if !active {
            if let Some(tx) = WATCH_TX.get() {
                let _ = tx.send(false);
            }
            return;
        }
        let tx = WATCH_TX.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<bool>();
            let _ = std::thread::Builder::new().name("ux-audio-watch".into()).spawn(move || watcher_loop(rx));
            tx
        });
        let _ = tx.send(true);
    }

    fn watcher_loop(rx: mpsc::Receiver<bool>) {
        unsafe {
            let com_init = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let mut active = false;
            let mut registered: Vec<(IAudioSessionManager2, IAudioSessionNotification)> = Vec::new();

            let clear = |registered: &mut Vec<(IAudioSessionManager2, IAudioSessionNotification)>| {
                for (mgr, cb) in registered.drain(..) {
                    let _ = mgr.UnregisterSessionNotification(&cb);
                }
            };

            let attach = |registered: &mut Vec<(IAudioSessionManager2, IAudioSessionNotification)>| {
                clear(registered);
                let Ok(enumerator): WinResult<IMMDeviceEnumerator> = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                else {
                    return;
                };
                let Ok(devices) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return };
                let Ok(count) = devices.GetCount() else { return };
                for d in 0..count {
                    let Ok(device) = devices.Item(d) else { continue };
                    let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                    // WASAPI 规范要求先枚举一次当前会话，后续新会话通知才会触发
                    if let Ok(sessions) = mgr.GetSessionEnumerator() {
                        let _ = sessions.GetCount();
                    }
                    let cb: IAudioSessionNotification = SessionWatcher.into();
                    if mgr.RegisterSessionNotification(&cb).is_ok() {
                        registered.push((mgr, cb));
                    }
                }
            };

            loop {
                let next = if active {
                    match rx.recv_timeout(Duration::from_secs(4)) {
                        Ok(v) => Some(v),
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            // 定时刷新设备注册，兼容热插拔耳机或切换默认播放设备
                            if WANT_MUTE.load(Ordering::Acquire) {
                                attach(&mut registered);
                            }
                            continue;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                } else {
                    match rx.recv() {
                        Ok(v) => Some(v),
                        Err(_) => break,
                    }
                };
                if let Some(mut want) = next {
                    while let Ok(newer) = rx.try_recv() {
                        want = newer;
                    }
                    if want != active {
                        active = want;
                        if active {
                            attach(&mut registered);
                        } else {
                            clear(&mut registered);
                        }
                    }
                }
            }
            clear(&mut registered);
            if com_init {
                CoUninitialize();
            }
        }
    }

    fn apply_ux_muted(muted: bool, only_if_still_muted: bool) {
        let _guard = AUDIO_LOCK.get_or_init(|| Mutex::new(())).lock().ok();
        if only_if_still_muted && !WANT_MUTE.load(Ordering::Acquire) {
            return;
        }
        let pids = snapshot_client_pids();
        if pids.is_empty() {
            return;
        }

        unsafe {
            let com_init = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let result: WinResult<()> = (|| {
                let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                // 遍历所有正在工作的播放设备，默认设备切换或输出到副设备时也不漏音
                let devices = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
                let device_count = devices.GetCount()?;
                for d in 0..device_count {
                    if only_if_still_muted && !WANT_MUTE.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    let Ok(device) = devices.Item(d) else { continue };
                    let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                    let Ok(sessions) = manager.GetSessionEnumerator() else { continue };
                    let Ok(count) = sessions.GetCount() else { continue };
                    for i in 0..count {
                        if only_if_still_muted && !WANT_MUTE.load(Ordering::Acquire) {
                            return Ok(());
                        }
                        let Ok(ctrl) = sessions.GetSession(i) else { continue };
                        let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else { continue };
                        let Ok(pid) = ctrl2.GetProcessId() else { continue };
                        if pids.contains(&pid)
                            && let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>()
                        {
                            let _ = vol.SetMute(muted, std::ptr::null());
                        }
                    }
                }
                Ok(())
            })();
            let _ = result;
            if com_init {
                CoUninitialize();
            }
        }
    }

    pub fn set_ux_muted(muted: bool) {
        WANT_MUTE.store(muted, Ordering::SeqCst);
        ensure_watcher(muted);
        apply_ux_muted(muted, muted);
    }

    /// 仅在当前仍处于静音目标态时补扫新会话，绝不与切回官方/退出时的恢复音量产生竞态覆盖。
    pub fn rescan_ux_muted() {
        if WANT_MUTE.load(Ordering::Acquire) {
            apply_ux_muted(true, true);
        }
    }
}

#[cfg(target_os = "windows")]
pub use imp::{rescan_ux_muted, set_ux_muted};

#[cfg(not(target_os = "windows"))]
pub fn set_ux_muted(_muted: bool) {}

#[cfg(not(target_os = "windows"))]
pub fn rescan_ux_muted() {}
