//! 权限不足时，由用户点一下、经系统弹窗确认后，以管理员身份重新打开自己。

#[cfg(not(target_os = "windows"))]
pub fn available() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn relaunch(_: &mut gpui::App) {}

#[cfg(target_os = "windows")]
pub fn available() -> bool {
    true
}

#[cfg(target_os = "windows")]
pub fn relaunch(cx: &mut gpui::App) {
    use windows::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::{HSTRING, w},
    };
    let Ok(exe) = std::env::current_exe() else { return };
    // 返回值大于 32 表示成功；用户在系统弹窗里点了“否”就留在原地。
    let result = unsafe { ShellExecuteW(None, w!("runas"), &HSTRING::from(exe.as_os_str()), None, None, SW_SHOWNORMAL) };
    if result.0 as usize > 32 {
        cx.quit();
    }
}
