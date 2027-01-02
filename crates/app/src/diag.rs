//! 诊断日志：实测出问题时靠它判断是哪一步。
//!
//! 只记阶段变化、接口路径和结果，禁用和选择另记英雄编号。绝不记端口、密码、其他请求内容、聊天内容；
//! 路径里的好友与会话编号打码。

use std::{
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Instant,
};

static LOG: OnceLock<(Mutex<File>, Instant)> = OnceLock::new();

pub fn path() -> PathBuf {
    home().join("RustLeague").join("log.txt")
}

fn home() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from)
}

/// 用户选过“官方界面只收起不关闭”的标记文件。
pub const KEEP: &str = "keep-official-ui";
/// 用户关闭提示音的标记文件。
pub const MUTE: &str = "mute-sound";
/// 用户开启“自动领取无多选歧义的任务与活动奖励”的标记文件。
pub const AUTO_CLAIM: &str = "auto-claim-rewards";
/// 用户开启“启动时自动拉起客户端”的标记文件。
pub const AUTO_LAUNCH: &str = "auto-launch-client";
/// 用户上次选择的快捷启动方式（wegame / tcls / riot）。
pub const LAUNCH_PREF: &str = "launch-pref.txt";
/// 用户开启“大厅 / 排位背景音乐”的标记文件。
pub const BGM_ENABLED: &str = "bgm-enabled";
/// 自定义背景音乐目录（放入 lobby.wav / champ_select.wav 等）。
pub const BGM_DIR: &str = "bgm";
/// 选人界面只看已拥有皮肤的偏好标记文件。
pub const OWNED_SKINS_ONLY: &str = "owned-skins-only";
/// 选人界面常用英雄收藏列表。
pub const FAVORITES: &str = "favorites.json";
/// 大厅隐藏模式清单。
pub const HIDDEN_MODES: &str = "hidden-modes.json";
/// 上次检测到的客户端目录，用于免 WeGame 直接启动。
pub const CLIENT_DIR: &str = "client-dir.txt";

/// 0.2 及以前目录叫 qingduan。第一次用新名字启动时把设置带过来，旧目录原样留着。
/// 只在新目录还不存在时做，否则用户后来关掉的设置会被旧文件改回去。
fn adopt(base: &Path) {
    let new = base.join("RustLeague");
    if new.exists() || std::fs::create_dir_all(&new).is_err() {
        return;
    }
    if base.join("qingduan").join(KEEP).exists() {
        let _ = File::create(new.join(KEEP));
    }
}

/// 每次启动重新开始写，上一次的留作 log.old.txt。
pub fn start() {
    adopt(&home());
    let path = path();
    let _ = std::fs::rename(&path, path.with_file_name("log.old.txt"));
    if let Ok(file) = File::create(&path) {
        let _ = LOG.set((Mutex::new(file), Instant::now()));
        line(format_args!("RustLeague {} 启动，系统 {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS));
    }
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // 只记位置：崩溃信息里可能带有数据内容
        if let Some(at) = info.location() {
            line(format_args!("程序崩溃：{}:{}", at.file(), at.line()));
        }
        default(info);
    }));
}

pub fn line(text: std::fmt::Arguments) {
    if let Some((file, start)) = LOG.get()
        && let Ok(mut file) = file.lock()
    {
        let _ = writeln!(file, "{:>9.3} {text}", start.elapsed().as_secs_f64());
    }
}

/// 去掉查询参数；含 @、%40 或很长的编号一律换成 *。
pub fn mask(path: &str) -> String {
    let path = path.split('?').next().unwrap_or_default();
    path.split('/')
        .map(|part| {
            let digits = part.chars().filter(char::is_ascii_digit).count();
            if part.contains('@') || part.contains("%40") || digits >= 8 { "*" } else { part }
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_come_along_once() {
        let base = std::env::temp_dir().join(format!("rustleague-adopt-{}", std::process::id()));
        std::fs::create_dir_all(base.join("qingduan")).unwrap();
        File::create(base.join("qingduan").join(KEEP)).unwrap();
        adopt(&base);
        let new = base.join("RustLeague").join(KEEP);
        assert!(new.exists() && base.join("qingduan").join(KEEP).exists());
        // 用户在新版里关掉以后，再启动不会被旧文件改回来
        std::fs::remove_file(&new).unwrap();
        adopt(&base);
        assert!(!new.exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn masks_people_but_keeps_actions() {
        assert_eq!(mask("/lol-chat/v1/conversations/ab-12@hn10.pvp.net/messages"), "/lol-chat/v1/conversations/*/messages");
        assert_eq!(mask("/lol-summoner/v1/summoners/4007123456"), "/lol-summoner/v1/summoners/*");
        assert_eq!(mask("/lol-champ-select/v1/session/actions/12?x=1"), "/lol-champ-select/v1/session/actions/12");
    }
}
