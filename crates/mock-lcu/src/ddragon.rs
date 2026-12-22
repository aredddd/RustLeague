//! 预览用的真图标：把客户端的资源路径换算成 Riot 公开的 Data Dragon 地址，下载到本机缓存。
//! Data Dragon 没有的（段位、模式、战利品等）换算成 CommunityDragon 的同名文件，它按客户端目录原样镜像。
//!
//! 只在 Mac 预览和截图时使用。图片不进仓库，也不打进程序；没网时退回自制占位图。

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

use tokio::{process::Command, sync::Semaphore};

use crate::data;

const CDN: &str = "https://ddragon.leagueoflegends.com";
const MIRROR: &str = "https://raw.communitydragon.org/latest/plugins/rcp-be-lol-game-data/global/default";

pub enum Found {
    Image(Vec<u8>),
    /// 两边都没有这一张
    None,
    /// 下载不了
    Offline,
}

static SLOTS: Semaphore = Semaphore::const_new(6);
/// 下载失败后歇一会儿再试，免得没网时每张图都等到超时
static OFFLINE: Mutex<Option<Instant>> = Mutex::new(None);
const REST: Duration = Duration::from_secs(30);

fn cache() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LOL_PREVIEW_CACHE") {
        return Some(dir.into());
    }
    let caches = PathBuf::from(std::env::var_os("HOME")?).join("Library/Caches");
    // 改名前下载过的接着用，不重复下
    let old = caches.join("lol-client-preview");
    Some(if old.is_dir() { old } else { caches.join("RustLeague-preview") })
}

fn text(v: &serde_json::Value) -> &str {
    v.as_str().unwrap_or_default()
}

/// 路径里的英雄别名与 Data Dragon 只差一个大小写。
fn champion(alias: &str) -> &str {
    if alias == "FiddleSticks" { "Fiddlesticks" } else { alias }
}

/// 装备与召唤师技能按图标路径反查编号。
static ICONS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    const SPELLS: [(i64, &str); 11] = [
        (1, "SummonerBoost"),
        (3, "SummonerExhaust"),
        (4, "SummonerFlash"),
        (6, "SummonerHaste"),
        (7, "SummonerHeal"),
        (11, "SummonerSmite"),
        (12, "SummonerTeleport"),
        (13, "SummonerMana"),
        (14, "SummonerDot"),
        (21, "SummonerBarrier"),
        (32, "SummonerSnowball"),
    ];
    let mut map = HashMap::new();
    for (path, list) in data::statics() {
        for x in list.as_array().into_iter().flatten() {
            let id = x["id"].as_i64().unwrap_or(0);
            let part = match () {
                _ if path.ends_with("/items.json") => format!("item/{id}.png"),
                _ if path.ends_with("/champion-summary.json") => format!("champion/{}.png", champion(text(&x["alias"]))),
                _ if path.ends_with("/summoner-spells.json") => match SPELLS.iter().find(|s| s.0 == id) {
                    Some((_, name)) => format!("spell/{name}.png"),
                    None => continue,
                },
                _ => continue,
            };
            let icon = if x["iconPath"].is_string() { &x["iconPath"] } else { &x["squarePortraitPath"] };
            map.insert(text(icon).to_string(), part);
        }
    }
    map
});

/// 返回 (是否带版本号, 相对路径)。
fn locate(path: &str) -> Option<(bool, String)> {
    if let Some(part) = ICONS.get(path) {
        return Some((true, part.clone()));
    }
    if let Some(id) = path.strip_prefix("/lol-game-data/assets/v1/profile-icons/").and_then(|p| p.strip_suffix(".jpg")) {
        return Some((true, format!("profileicon/{id}.png")));
    }
    if let Some(rest) = path.strip_prefix("/lol-game-data/assets/v1/perk-images/") {
        return Some((false, format!("perk-images/{rest}")));
    }
    let rest = path.strip_prefix("/lol-game-data/assets/ASSETS/Characters/")?;
    let alias = champion(rest.split('/').next()?);
    let file = rest.rsplit('/').next()?.strip_suffix(".jpg")?;
    let number = file.rsplit('_').next()?;
    let kind = if file.contains("_splash_tile_") {
        "tiles"
    } else if file.contains("_splash_centered_") {
        "centered"
    } else {
        return None;
    };
    Some((false, format!("champion/{kind}/{alias}_{number}.jpg")))
}

pub async fn image(path: &str) -> Found {
    let Some(dir) = cache() else { return Found::None };
    let (versioned, part) = match (locate(path), path.strip_prefix("/lol-game-data/assets/")) {
        (Some((versioned, part)), _) => (Some(versioned), part),
        // 镜像站的目录和客户端一致，只是全部小写
        (None, Some(rest)) => (None, format!("mirror/{}", rest.to_lowercase())),
        _ => return Found::None,
    };
    if part.contains("..") {
        return Found::None;
    }
    let file = dir.join(&part);
    if let Ok(bytes) = tokio::fs::read(&file).await {
        return Found::Image(bytes);
    }
    let _slot = SLOTS.acquire().await;
    if OFFLINE.lock().unwrap().is_some_and(|t| t.elapsed() < REST) {
        return Found::Offline;
    }
    let url = match versioned {
        Some(true) => {
            let Some(version) = version(&dir).await else { return offline() };
            format!("{CDN}/cdn/{version}/img/{part}")
        }
        Some(false) => format!("{CDN}/cdn/img/{part}"),
        None => format!("{MIRROR}/{}", part.trim_start_matches("mirror/")),
    };
    match download(&url, &file).await {
        Ok(()) => tokio::fs::read(&file).await.map_or(Found::None, Found::Image),
        Err(true) => Found::None,
        Err(false) => offline(),
    }
}

fn offline() -> Found {
    *OFFLINE.lock().unwrap() = Some(Instant::now());
    Found::Offline
}

/// 版本号只取一次，之后一直用缓存里的那份。
async fn version(dir: &std::path::Path) -> Option<String> {
    let file = dir.join("versions.json");
    if !file.exists() {
        download(&format!("{CDN}/api/versions.json"), &file).await.ok()?;
    }
    let list: Vec<String> = serde_json::from_slice(&tokio::fs::read(file).await.ok()?).ok()?;
    list.into_iter().next().filter(|v| v.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// 用系统自带的 curl，免得为预览多引入一套联网组件。失败时返回“是不是服务器明确说没有”。
async fn download(url: &str, to: &std::path::Path) -> Result<(), bool> {
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if let Some(parent) = to.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|_| false)?;
    }
    let n = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let part = to.with_extension(format!("part-{}-{n}", std::process::id()));
    let done = Command::new("curl")
        .args(["--fail", "--silent", "--connect-timeout", "5", "--max-time", "20", "--output"])
        .arg(&part)
        .arg(url)
        .status()
        .await;
    let result = match done {
        Ok(s) if s.success() => tokio::fs::rename(&part, to).await.map_err(|_| false),
        // 22 是 curl 对 4xx/5xx 的退出码
        Ok(s) => Err(s.code() == Some(22)),
        Err(_) => Err(false),
    };
    if result.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_client_paths() {
        let at = |p: &str| locate(&format!("/lol-game-data/assets/{p}"));
        assert_eq!(at("v1/champion-icons/86.png"), Some((true, "champion/Garen.png".into())));
        assert_eq!(at("v1/profile-icons/29.jpg"), Some((true, "profileicon/29.png".into())));
        assert_eq!(
            at("ASSETS/Characters/Garen/Skins/Skin01/Images/garen_splash_tile_1.jpg"),
            Some((false, "champion/tiles/Garen_1.jpg".into()))
        );
        assert_eq!(at("DATA/Spells/Icons2D/Summoner_flash.png"), Some((true, "spell/SummonerFlash.png".into())));
        assert_eq!(at("ASSETS/Items/Icons2D/1001_Class_T1_BootsofSpeed.png"), Some((true, "item/1001.png".into())));
        assert_eq!(at("ASSETS/Loot/chest_generic.png"), None);
    }
}
