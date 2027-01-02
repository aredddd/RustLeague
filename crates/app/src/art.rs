//! 客户端里现成的美术在哪儿：段位、模式、原画。全部走 `/lol-game-data/assets/`，
//! 国服实测能取；`/fe/` 开头的界面资源取不到（404），所以这里一条都不用。

use flow::Model;

const MODES: &str = "/lol-game-data/assets/content/src/LeagueClient/GameModeAssets";
const EXTRA: &str = "/lol-game-data/assets/ASSETS/LeagueClient/GameModeAssets";

/// 模式的大图：依次尝试，前面的更有画面，后面的是所有版本都有的地图背景。
pub fn mode(queue: i64, mode: &str, map: i64) -> [String; 2] {
    let ground = ground(mode, map);
    let first = match (queue, mode) {
        (420, _) => format!("{MODES}/Classic_SRU/img/map-south.png"),
        (440, _) => format!("{EXTRA}/Ranked/tutorial-modal-landscape.png"),
        (_, "SWIFTPLAY") => format!("{EXTRA}/Swiftplay/Image-1.jpg"),
        (_, "KIWI") => format!("{EXTRA}/Kiwi/kiwi-tutorial-set3.png"),
        (_, "TFT") | (1090 | 1100 | 1130 | 1160 | 1220, _) => format!("{MODES}/TFT/img/parties-background.jpg"),
        (0, _) | (_, "PRACTICETOOL") => format!("{MODES}/Classic_SRU/img/champ-select-planning-intro.jpg"),
        _ => ground.clone(),
    };
    [first, ground]
}

/// 只有地图背景、没有人物画面的模式，中间补上客户端里它自己的图标。
pub fn emblem(queue: i64, mode_name: &str, map: i64) -> Option<String> {
    let [first, ground] = mode(queue, mode_name, map);
    (first == ground).then(|| format!("{MODES}/{}/img/game-select-icon-hover.png", folder(mode_name, map)))
}

fn folder(mode: &str, map: i64) -> &'static str {
    match (mode, map) {
        ("URF" | "ARURF", _) => "URF",
        ("CHERRY", _) | (_, 30) => "Cherry",
        (m, _) if m.starts_with("TFT") => "TFT",
        (_, 22) => "TFT",
        (_, 12) => "ARAM",
        _ => "Classic_SRU",
    }
}

fn ground(mode: &str, map: i64) -> String {
    let dir = folder(mode, map);
    format!("{MODES}/{dir}/img/parties-background.jpg")
}

/// 选人时还没有英雄可看，用整张地图当背景。
pub fn map(map: i64) -> String {
    match map {
        12 => ground("ARAM", 12),
        30 => ground("CHERRY", 30),
        _ => format!("{MODES}/Classic_SRU/img/map-south.png"),
    }
}

pub enum Crest {
    /// 整张就是徽章，280×320
    Mask(String),
    None,
}

/// 段位徽章。翡翠是后加的段位，那套图里没有，由界面自己画一枚。
pub fn crest(tier: &str) -> Crest {
    let (n, name) = match tier {
        "IRON" => ("01", "Iron"),
        "BRONZE" => ("02", "Bronze"),
        "SILVER" => ("03", "Silver"),
        "GOLD" => ("04", "Gold"),
        "PLATINUM" => ("05", "Platinum"),
        "DIAMOND" => ("06", "Diamond"),
        "MASTER" => ("07", "Master"),
        "GRANDMASTER" => ("08", "GrandMaster"),
        "CHALLENGER" => ("09", "Challenger"),
        _ => return Crest::None,
    };
    let dir = if name == "GrandMaster" { "Grandmaster" } else { name };
    Crest::Mask(format!("/lol-game-data/assets/content/src/LeagueClient/RankedCrests/{n}_{dir}/images/{name}_BaseFace_MATTE.png"))
}

/// 皮肤原画。清单还没到或没有这张时为空。
pub fn splash(model: &Model, skin: i64) -> String {
    let find = |id: i64| model.goods.art.get(&format!("skin:{id}")).map(|a| a.splash.clone()).filter(|s| !s.is_empty());
    find(skin).or_else(|| find(skin / 1000 * 1000)).unwrap_or_default()
}
