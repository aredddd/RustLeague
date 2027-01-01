//! 免 WeGame 直接启动客户端（Windows）：只读取注册表、官方安装清单和上次运行目录，绝不改任何客户端文件。
//!
//! - 国服：无法单独双点 `LeagueClient.exe` 登录（缺少腾讯登录态），但可直接启动游戏目录下的 `TCLS\Client.exe` 登录；
//! - 外服：直接启动 `RiotClientServices.exe --launch-product=league_of_legends --launch-patchline=live`。

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchTarget {
    pub exe: PathBuf,
    pub args: Vec<String>,
    /// 界面按钮标签，简短不写解释
    pub label: &'static str,
}

fn cache_file() -> PathBuf {
    crate::diag::path().with_file_name(crate::diag::CLIENT_DIR)
}

/// 记住本次检测到的 `LeagueClient.exe` 所在目录，下次客户端未启动时可直接定位启动器。
pub fn remember_client_dir(dir: &Path) {
    if let Some(text) = dir.to_str() {
        let _ = std::fs::write(cache_file(), text);
    }
}

/// 从一个 `LeagueClient` 目录推断出免 WeGame 的直接启动入口。
pub fn target_from_client_dir(dir: &Path) -> Option<LaunchTarget> {
    // 国服结构：<LOL>/LeagueClient/LeagueClient.exe，同级有 <LOL>/TCLS/Client.exe
    if let Some(root) = dir.parent() {
        let tcls = root.join("TCLS").join("Client.exe");
        if tcls.is_file() {
            return Some(LaunchTarget { exe: tcls, args: vec![], label: "启动国服客户端" });
        }
    }
    let tcls = dir.join("TCLS").join("Client.exe");
    if tcls.is_file() {
        return Some(LaunchTarget { exe: tcls, args: vec![], label: "启动国服客户端" });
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

fn riot_target(exe: PathBuf) -> LaunchTarget {
    LaunchTarget {
        exe,
        args: vec!["--launch-product=league_of_legends".into(), "--launch-patchline=live".into()],
        label: "启动外服客户端",
    }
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

/// 探测本机可用的直接启动入口。
pub fn detect() -> Option<LaunchTarget> {
    if let Ok(saved) = std::fs::read_to_string(cache_file())
        && let Some(found) = target_from_client_dir(Path::new(saved.trim()))
    {
        return Some(found);
    }
    #[cfg(target_os = "windows")]
    {
        detect_windows()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

#[cfg(target_os = "windows")]
fn detect_windows() -> Option<LaunchTarget> {
    // 1. 注册表里的国服安装路径
    for root in registry_cn_paths() {
        if let Some(found) = target_from_client_dir(&root) {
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
fn registry_cn_paths() -> Vec<PathBuf> {
    use windows::{
        Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
        core::{HSTRING, PCWSTR},
    };
    let read = |root: HKEY, subkey: &str, value: &str| -> Option<PathBuf> {
        let sub = HSTRING::from(subkey);
        let val = HSTRING::from(value);
        let mut size = 0u32;
        unsafe {
            RegGetValueW(root, PCWSTR(sub.as_ptr()), PCWSTR(val.as_ptr()), RRF_RT_REG_SZ, None, None, Some(&mut size))
                .ok()
                .ok()?;
        }
        if !(2..=4096).contains(&size) {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        unsafe {
            RegGetValueW(
                root,
                PCWSTR(sub.as_ptr()),
                PCWSTR(val.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut size),
            )
            .ok()
            .ok()?;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let text = String::from_utf16_lossy(&buf[..len]);
        (!text.is_empty()).then(|| PathBuf::from(text))
    };
    [
        read(HKEY_CURRENT_USER, r"Software\Tencent\LOL", "InstallPath"),
        read(HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Tencent\LOL", "InstallPath"),
        read(HKEY_LOCAL_MACHINE, r"SOFTWARE\Tencent\LOL", "InstallPath"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// 启动检测到的官方客户端（不经过 WeGame）。
pub fn start(target: &LaunchTarget) -> std::io::Result<()> {
    let mut cmd = std::process::Command::new(&target.exe);
    cmd.args(&target.args);
    if let Some(dir) = target.exe.parent() {
        cmd.current_dir(dir);
    }
    cmd.spawn().map(drop)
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
    fn resolves_tcls_and_riot_launchers_from_client_dir() {
        let base = std::env::temp_dir().join(format!("rustleague-launch-{}", std::process::id()));
        let cn_tcls = base.join("cn").join("TCLS");
        let cn_lc = base.join("cn").join("LeagueClient");
        std::fs::create_dir_all(&cn_tcls).unwrap();
        std::fs::create_dir_all(&cn_lc).unwrap();
        std::fs::write(cn_tcls.join("Client.exe"), b"").unwrap();
        let found = target_from_client_dir(&cn_lc).unwrap();
        assert_eq!(found.exe, cn_tcls.join("Client.exe"));
        assert_eq!(found.label, "启动国服客户端");

        let intl_rc = base.join("intl").join("Riot Client");
        let intl_lc = base.join("intl").join("League of Legends");
        std::fs::create_dir_all(&intl_rc).unwrap();
        std::fs::create_dir_all(&intl_lc).unwrap();
        std::fs::write(intl_rc.join("RiotClientServices.exe"), b"").unwrap();
        let found = target_from_client_dir(&intl_lc).unwrap();
        assert_eq!(found.exe, intl_rc.join("RiotClientServices.exe"));
        assert_eq!(found.label, "启动外服客户端");
        assert!(found.args.iter().any(|a| a.contains("league_of_legends")));

        std::fs::remove_dir_all(base).unwrap();
    }
}
