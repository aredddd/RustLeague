//! 快捷启动客户端（Windows）：支持 WeGame 快捷直启（免输密码）与 TCLS / Riot Client 直启。
//!
//! 安全边界：只读取注册表、官方安装清单和上次运行目录，绝不修改任何客户端文件、绝不触碰游戏本体进程。

use std::path::{Path, PathBuf};

/// WeGame 内《英雄联盟》国服固定 gameId。
pub const WEGAME_LOL_GAME_ID: &str = "26";
/// WeGame 自定义协议直启链接。
pub const WEGAME_LOL_PROTOCOL: &str = "wegame://launch/game?id=26";
/// Windows `ERROR_ELEVATION_REQUIRED`。
const ERROR_ELEVATION_REQUIRED: i32 = 740;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchKind {
    WeGame,
    Tcls,
    Riot,
}

impl LaunchKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::WeGame => "wegame",
            Self::Tcls => "tcls",
            Self::Riot => "riot",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "wegame" => Some(Self::WeGame),
            "tcls" => Some(Self::Tcls),
            "riot" => Some(Self::Riot),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchTarget {
    pub kind: LaunchKind,
    pub exe: PathBuf,
    pub args: Vec<String>,
    /// 仅当未定位到可执行文件但系统注册了自定义协议时使用（例如 `wegame://`）
    pub protocol: Option<String>,
    /// 界面按钮标签，简短不写解释
    pub label: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchPlan {
    pub targets: Vec<LaunchTarget>,
    pub preferred: Option<LaunchKind>,
}

impl LaunchPlan {
    /// 首选启动入口：记住上次选择优先，否则默认国服优先 WeGame 快捷直启（无则 TCLS），外服 Riot Client。
    pub fn primary(&self) -> Option<&LaunchTarget> {
        if let Some(pref) = self.preferred
            && let Some(found) = self.targets.iter().find(|t| t.kind == pref)
        {
            return Some(found);
        }
        self.targets.first()
    }

    /// 备选启动入口（例如主入口是 WeGame 时，次入口是 TCLS 直启免 WeGame）。
    pub fn secondary(&self) -> Option<&LaunchTarget> {
        let primary = self.primary()?;
        self.targets.iter().find(|t| t.kind != primary.kind)
    }
}

fn cache_file() -> PathBuf {
    crate::diag::path().with_file_name(crate::diag::CLIENT_DIR)
}

fn pref_file() -> PathBuf {
    crate::diag::path().with_file_name(crate::diag::LAUNCH_PREF)
}

fn auto_launch_file() -> PathBuf {
    crate::diag::path().with_file_name(crate::diag::AUTO_LAUNCH)
}

/// 读取用户上次选择的启动方式偏好。
pub fn preferred_kind() -> Option<LaunchKind> {
    if cfg!(test) || cfg!(feature = "shots") {
        return None;
    }
    std::fs::read_to_string(pref_file()).ok().and_then(|s| LaunchKind::parse(&s))
}

/// 记住用户本次选择的启动方式偏好。
pub fn remember_kind(kind: LaunchKind) {
    if cfg!(test) || cfg!(feature = "shots") {
        return;
    }
    let _ = std::fs::write(pref_file(), kind.key());
}

/// 是否开启“打开 RustLeague 时自动拉起客户端”（默认关闭）。
pub fn auto_launch_enabled() -> bool {
    if cfg!(test) || cfg!(feature = "shots") {
        return false;
    }
    auto_launch_file().exists()
}

/// 持久化切换“打开时自动拉起客户端”。
pub fn set_auto_launch(on: bool) {
    if cfg!(test) || cfg!(feature = "shots") {
        return;
    }
    let file = auto_launch_file();
    let _ = if on { std::fs::write(file, "") } else { std::fs::remove_file(file) };
    crate::diag::line(format_args!("设置：启动时自动拉起客户端{}", if on { "开启" } else { "关闭" }));
}

/// 记住本次检测到的 `LeagueClient.exe` 所在目录，下次客户端未启动时可直接定位启动器。
pub fn remember_client_dir(dir: &Path) {
    if let Some(text) = dir.to_str() {
        let _ = std::fs::write(cache_file(), text);
    }
}

/// 从一个 `LeagueClient` 目录推断出免 WeGame 的直接启动入口（TCLS 或外服 Riot Client）。
pub fn target_from_client_dir(dir: &Path) -> Option<LaunchTarget> {
    // 国服结构：<LOL>/LeagueClient/LeagueClient.exe，同级有 <LOL>/TCLS/Client.exe
    if let Some(root) = dir.parent() {
        let tcls = root.join("TCLS").join("Client.exe");
        if tcls.is_file() {
            return Some(tcls_target(tcls));
        }
    }
    let tcls = dir.join("TCLS").join("Client.exe");
    if tcls.is_file() {
        return Some(tcls_target(tcls));
    }
    // 外服常见结构：<Riot Games>/League of Legends/LeagueClient.exe，同级有 Riot Client/RiotClientServices.exe
    if let Some(root) = dir.parent() {
        let riot = root.join("Riot Client").join("RiotClientServices.exe");
        if riot.is_file() {
            return Some(riot_target(riot));
        }
    }
    None
}

fn tcls_target(exe: PathBuf) -> LaunchTarget {
    LaunchTarget { kind: LaunchKind::Tcls, exe, args: vec![], protocol: None, label: "TCLS 直启（免 WeGame）" }
}

fn riot_target(exe: PathBuf) -> LaunchTarget {
    LaunchTarget {
        kind: LaunchKind::Riot,
        exe,
        args: vec!["--launch-product=league_of_legends".into(), "--launch-patchline=live".into()],
        protocol: None,
        label: "启动外服客户端",
    }
}

#[cfg(any(target_os = "windows", test))]
fn wegame_target(exe: PathBuf) -> LaunchTarget {
    LaunchTarget {
        kind: LaunchKind::WeGame,
        exe,
        args: vec![format!("--gameid={WEGAME_LOL_GAME_ID}")],
        protocol: Some(WEGAME_LOL_PROTOCOL.into()),
        label: "WeGame 快捷直启",
    }
}

#[cfg(target_os = "windows")]
fn wegame_protocol_target() -> LaunchTarget {
    LaunchTarget {
        kind: LaunchKind::WeGame,
        exe: PathBuf::new(),
        args: vec![],
        protocol: Some(WEGAME_LOL_PROTOCOL.into()),
        label: "WeGame 快捷直启",
    }
}

/// 从 WeGame 安装目录或快捷命令行解析 `wegame.exe`。
#[cfg(any(target_os = "windows", test))]
fn wegame_from_dir(dir: &Path) -> Option<LaunchTarget> {
    if dir.is_file() && dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("wegame.exe")) {
        return Some(wegame_target(dir.to_path_buf()));
    }
    for candidate in [dir.join("wegame.exe"), dir.join("WeGame.exe")] {
        if candidate.is_file() {
            return Some(wegame_target(candidate));
        }
    }
    None
}

/// 解析注册表 `HKCR\wegame\shell\open\command` 里包裹在引号或空格前的可执行文件路径。
#[cfg(any(target_os = "windows", test))]
fn parse_protocol_exe(command: &str) -> Option<PathBuf> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or_default()
    } else {
        trimmed.split_whitespace().next().unwrap_or_default()
    };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// 解析外服 `RiotClientInstalls.json` 里的 `RiotClientServices.exe` 路径。
#[cfg(any(target_os = "windows", test))]
fn parse_riot_installs(text: &str) -> Option<PathBuf> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    for key in ["rc_live", "rc_default", "rc_beta"] {
        if let Some(path) = value[key].as_str().filter(|s| !s.is_empty()) {
            return Some(PathBuf::from(path));
        }
    }
    None
}

/// 探测本机可用的全部启动入口（国服支持 WeGame + TCLS 双入口，外服返回 Riot Client）。
pub fn detect_plan() -> LaunchPlan {
    let mut targets = Vec::new();
    let direct = std::fs::read_to_string(cache_file())
        .ok()
        .and_then(|saved| target_from_client_dir(Path::new(saved.trim())))
        .or_else(detect_direct_platform);

    let is_riot = direct.as_ref().is_some_and(|t| t.kind == LaunchKind::Riot);
    if !is_riot && let Some(wegame) = detect_wegame_platform() {
        targets.push(wegame);
    }
    if let Some(d) = direct {
        targets.push(d);
    }
    LaunchPlan { targets, preferred: preferred_kind() }
}

/// 兼容单入口探测：返回当前首选入口。
pub fn detect() -> Option<LaunchTarget> {
    detect_plan().primary().cloned()
}

fn detect_direct_platform() -> Option<LaunchTarget> {
    #[cfg(target_os = "windows")]
    {
        detect_direct_windows()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

fn detect_wegame_platform() -> Option<LaunchTarget> {
    #[cfg(target_os = "windows")]
    {
        detect_wegame_windows()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

#[cfg(target_os = "windows")]
fn read_reg_sz(root: windows::Win32::System::Registry::HKEY, subkey: &str, value: &str) -> Option<String> {
    use windows::{
        Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW},
        core::{HSTRING, PCWSTR},
    };
    let sub = HSTRING::from(subkey);
    let val = HSTRING::from(value);
    let val_ptr = if value.is_empty() { PCWSTR::null() } else { PCWSTR(val.as_ptr()) };
    let mut size = 0u32;
    unsafe {
        RegGetValueW(root, PCWSTR(sub.as_ptr()), val_ptr, RRF_RT_REG_SZ, None, None, Some(&mut size)).ok().ok()?;
    }
    if !(2..=4096).contains(&size) {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    unsafe {
        RegGetValueW(root, PCWSTR(sub.as_ptr()), val_ptr, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size))
            .ok()
            .ok()?;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..len]);
    (!text.is_empty()).then_some(text)
}

#[cfg(target_os = "windows")]
fn detect_direct_windows() -> Option<LaunchTarget> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    // 1. 注册表里的国服安装路径
    for root in [
        read_reg_sz(HKEY_CURRENT_USER, r"Software\Tencent\LOL", "InstallPath"),
        read_reg_sz(HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Tencent\LOL", "InstallPath"),
        read_reg_sz(HKEY_LOCAL_MACHINE, r"SOFTWARE\Tencent\LOL", "InstallPath"),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(found) = target_from_client_dir(Path::new(&root)) {
            return Some(found);
        }
    }
    // 2. 常见国服安装目录
    for drive in ['C', 'D', 'E', 'F', 'G'] {
        for sub in [r"WeGameApps\英雄联盟", r"Program Files\腾讯游戏\英雄联盟", r"腾讯游戏\英雄联盟", r"英雄联盟"]
        {
            let dir = PathBuf::from(format!(r"{drive}:\{sub}"));
            if let Some(found) = target_from_client_dir(&dir) {
                return Some(found);
            }
        }
    }
    // 3. 外服官方安装清单
    if let Some(program_data) = std::env::var_os("ProgramData") {
        let installs = PathBuf::from(program_data).join("Riot Games").join("RiotClientInstalls.json");
        if let Ok(text) = std::fs::read_to_string(installs)
            && let Some(exe) = parse_riot_installs(&text).filter(|p| p.is_file())
        {
            return Some(riot_target(exe));
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn detect_wegame_windows() -> Option<LaunchTarget> {
    use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    // 1. 注册表安装目录
    for path in [
        read_reg_sz(HKEY_CURRENT_USER, r"Software\Tencent\WeGame", "InstallPath"),
        read_reg_sz(HKEY_CURRENT_USER, r"Software\Tencent\WeGame", "path"),
        read_reg_sz(HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Tencent\WeGame", "InstallPath"),
        read_reg_sz(HKEY_LOCAL_MACHINE, r"SOFTWARE\Tencent\WeGame", "InstallPath"),
        read_reg_sz(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\WeGame",
            "InstallLocation",
        ),
        read_reg_sz(HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\WeGame", "DisplayIcon"),
    ]
    .into_iter()
    .flatten()
    {
        let clean = path.split(',').next().unwrap_or(&path).trim().trim_matches('"');
        if let Some(found) = wegame_from_dir(Path::new(clean)) {
            return Some(found);
        }
    }
    // 2. wegame:// 协议注册项
    let protocol_cmd = read_reg_sz(HKEY_CLASSES_ROOT, r"wegame\shell\open\command", "");
    if let Some(cmd) = &protocol_cmd
        && let Some(exe) = parse_protocol_exe(cmd)
        && exe.is_file()
    {
        return Some(wegame_target(exe));
    }
    // 3. 常见 WeGame 安装路径
    for drive in ['C', 'D', 'E', 'F', 'G'] {
        for sub in [r"WeGame", r"Program Files (x86)\WeGame", r"Program Files\WeGame", r"Tencent\WeGame"] {
            let dir = PathBuf::from(format!(r"{drive}:\{sub}"));
            if let Some(found) = wegame_from_dir(&dir) {
                return Some(found);
            }
        }
    }
    // 4. 仅注册了 wegame:// 协议但未定位到文件时走协议唤起
    protocol_cmd.map(|_| wegame_protocol_target())
}

/// 判断是否属于 Windows `ERROR_ELEVATION_REQUIRED` (740) 提权错误。
pub fn is_elevation_required(err: &std::io::Error) -> bool {
    err.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED)
}

/// 启动选定的客户端入口，并记住本次启动偏好。
/// 若拉起 TCLS 等遇到 `ERROR_ELEVATION_REQUIRED(740)`，自动通过 `ShellExecuteW("runas")` 走标准 UAC 提权。
pub fn start(target: &LaunchTarget) -> std::io::Result<()> {
    remember_kind(target.kind);
    crate::diag::line(format_args!("快捷启动：{}", target.label));
    #[cfg(target_os = "windows")]
    {
        if target.exe.as_os_str().is_empty()
            && let Some(proto) = &target.protocol
        {
            return shell_execute("open", proto, "", None);
        }
    }
    let mut cmd = std::process::Command::new(&target.exe);
    cmd.args(&target.args);
    if let Some(dir) = target.exe.parent() {
        cmd.current_dir(dir);
    }
    match cmd.spawn() {
        Ok(_) => Ok(()),
        #[cfg(target_os = "windows")]
        Err(err) if is_elevation_required(&err) => {
            crate::diag::line(format_args!("快捷启动遇到 UAC 提权要求，自动走 runas"));
            let file = target.exe.to_string_lossy();
            let params = target.args.join(" ");
            let dir = target.exe.parent().map(|p| p.to_string_lossy().into_owned());
            shell_execute("runas", &file, &params, dir.as_deref())
        }
        Err(err) => Err(err),
    }
}

#[cfg(target_os = "windows")]
fn shell_execute(verb: &str, file: &str, params: &str, dir: Option<&str>) -> std::io::Result<()> {
    use windows::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::{HSTRING, PCWSTR},
    };
    let verb_w = HSTRING::from(verb);
    let file_w = HSTRING::from(file);
    let params_w = HSTRING::from(params);
    let dir_w = dir.map(HSTRING::from);
    let code = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(file_w.as_ptr()),
            if params.is_empty() { PCWSTR::null() } else { PCWSTR(params_w.as_ptr()) },
            dir_w.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            SW_SHOWNORMAL,
        )
    }
    .0 as isize;
    if code > 32 { Ok(()) } else { Err(std::io::Error::other(format!("ShellExecuteW({verb}) failed with code {code}"))) }
}

/// 接管 `LeagueClient` 成功后，温和最小化 WeGame 主窗口（不结束进程、不隐藏句柄、绝不碰游戏本体）。
pub fn minimize_wegame_window() {
    #[cfg(target_os = "windows")]
    imp_wegame::minimize_main_window();
}

#[cfg(target_os = "windows")]
mod imp_wegame {
    use windows::{
        Win32::{
            Foundation::{CloseHandle, HWND, LPARAM, RECT},
            System::Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
            },
            UI::WindowsAndMessaging::{
                EnumWindows, GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
                IsWindowVisible, SW_SHOWMINNOACTIVE, ShowWindowAsync, WS_CHILD, WS_DISABLED, WS_EX_TOOLWINDOW,
            },
        },
        core::BOOL,
    };

    pub(super) fn minimize_main_window() {
        let pids = snapshot_wegame_pids();
        if pids.is_empty() {
            return;
        }
        let mut ctx = (pids, 0usize);
        unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let (pids, count) = unsafe { &mut *(lparam.0 as *mut (Vec<u32>, usize)) };
            let mut pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
            }
            if !pids.contains(&pid) {
                return BOOL(1);
            }
            unsafe {
                if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                    return BOOL(1);
                }
                let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
                let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                if (style & WS_CHILD.0) != 0 || (style & WS_DISABLED.0) != 0 || (ex & WS_EX_TOOLWINDOW.0) != 0 {
                    return BOOL(1);
                }
                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect).is_ok() && (rect.right - rect.left) >= 400 && (rect.bottom - rect.top) >= 300 {
                    let _ = ShowWindowAsync(hwnd, SW_SHOWMINNOACTIVE);
                    *count += 1;
                }
            }
            BOOL(1)
        }
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM((&mut ctx as *mut (Vec<u32>, usize)) as isize));
        }
        if ctx.1 > 0 {
            crate::diag::line(format_args!("已温和最小化 WeGame 主窗口（{} 个）", ctx.1));
        }
    }

    fn snapshot_wegame_pids() -> Vec<u32> {
        let mut found = Vec::new();
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case("wegame.exe") {
                    found.push(entry.th32ProcessID);
                }
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_riot_client_installs_json() {
        let json = r#"{ "rc_live": "C:\\Riot Games\\Riot Client\\RiotClientServices.exe" }"#;
        assert_eq!(parse_riot_installs(json), Some(PathBuf::from(r"C:\Riot Games\Riot Client\RiotClientServices.exe")));
        assert_eq!(parse_riot_installs("{}"), None);
    }

    #[test]
    fn resolves_tcls_riot_and_wegame_launchers_and_respects_preference() {
        let base = std::env::temp_dir().join(format!("rustleague-launch-{}", std::process::id()));
        let cn_tcls = base.join("cn").join("TCLS");
        let cn_lc = base.join("cn").join("LeagueClient");
        let wg_dir = base.join("WeGame");
        std::fs::create_dir_all(&cn_tcls).unwrap();
        std::fs::create_dir_all(&cn_lc).unwrap();
        std::fs::create_dir_all(&wg_dir).unwrap();
        std::fs::write(cn_tcls.join("Client.exe"), b"").unwrap();
        std::fs::write(wg_dir.join("wegame.exe"), b"").unwrap();

        let tcls = target_from_client_dir(&cn_lc).unwrap();
        assert_eq!(tcls.kind, LaunchKind::Tcls);
        assert_eq!(tcls.exe, cn_tcls.join("Client.exe"));
        assert_eq!(tcls.label, "TCLS 直启（免 WeGame）");

        let wg = wegame_from_dir(&wg_dir).unwrap();
        assert_eq!(wg.kind, LaunchKind::WeGame);
        assert!(wg.args.iter().any(|a| a.contains("26")));
        assert_eq!(wg.protocol.as_deref(), Some(WEGAME_LOL_PROTOCOL));

        let plan = LaunchPlan { targets: vec![wg.clone(), tcls.clone()], preferred: Some(LaunchKind::Tcls) };
        assert_eq!(plan.primary().map(|t| t.kind), Some(LaunchKind::Tcls));
        assert_eq!(plan.secondary().map(|t| t.kind), Some(LaunchKind::WeGame));

        let intl_rc = base.join("intl").join("Riot Client");
        let intl_lc = base.join("intl").join("League of Legends");
        std::fs::create_dir_all(&intl_rc).unwrap();
        std::fs::create_dir_all(&intl_lc).unwrap();
        std::fs::write(intl_rc.join("RiotClientServices.exe"), b"").unwrap();
        let found = target_from_client_dir(&intl_lc).unwrap();
        assert_eq!(found.kind, LaunchKind::Riot);
        assert_eq!(found.exe, intl_rc.join("RiotClientServices.exe"));
        assert_eq!(found.label, "启动外服客户端");
        assert!(found.args.iter().any(|a| a.contains("league_of_legends")));

        assert_eq!(
            parse_protocol_exe(r#""C:\Program Files (x86)\WeGame\wegame.exe" "%1""#),
            Some(PathBuf::from(r"C:\Program Files (x86)\WeGame\wegame.exe"))
        );
        assert!(is_elevation_required(&std::io::Error::from_raw_os_error(740)));
        assert!(!is_elevation_required(&std::io::Error::from_raw_os_error(2)));

        std::fs::remove_dir_all(base).unwrap();
    }
}
