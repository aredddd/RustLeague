//! 静音原生客户端（`LeagueClientUx.exe` / `LeagueClientUxRender.exe`）的 Windows 音频会话。
//!
//! 仅调用系统标准 Core Audio（WASAPI）音量合成器接口（与系统音量合成器相同），不打开目标进程、
//! 不读写内存、不注入、不修改任何客户端文件，也绝不触碰游戏本体 `League of Legends.exe`。
//! 目的：避免后台原生客户端音乐/音效与 RustLeague 重叠，以及原生 CEF 音频在收起或重启时卡死在单音调循环。

#[cfg(target_os = "windows")]
pub fn set_ux_muted(muted: bool) {
    use windows::{
        Win32::{
            Foundation::CloseHandle,
            Media::Audio::{
                IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
                eConsole, eRender,
            },
            System::{
                Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
                },
            },
        },
        core::Interface,
    };

    let pids = {
        let mut found = Vec::new();
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return };
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                if name.eq_ignore_ascii_case("LeagueClientUx.exe") || name.eq_ignore_ascii_case("LeagueClientUxRender.exe") {
                    found.push(entry.th32ProcessID);
                }
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        found
    };
    if pids.is_empty() {
        return;
    }

    unsafe {
        let com_init = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let result: windows::core::Result<()> = (|| {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            let count = sessions.GetCount()?;
            for i in 0..count {
                let Ok(ctrl) = sessions.GetSession(i) else { continue };
                let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else { continue };
                let Ok(pid) = ctrl2.GetProcessId() else { continue };
                if pids.contains(&pid)
                    && let Ok(vol) = ctrl.cast::<ISimpleAudioVolume>()
                {
                    let _ = vol.SetMute(muted, std::ptr::null());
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

#[cfg(not(target_os = "windows"))]
pub fn set_ux_muted(_muted: bool) {}
