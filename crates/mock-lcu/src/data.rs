//! 静态数据与虚构的人物、战绩。champions 等文件只保留了编号、名称和路径，来自 CommunityDragon。

use serde_json::{Value, json};

pub const ME: i64 = 1001;

fn load(text: &str) -> Vec<Value> {
    serde_json::from_str(text).expect("内置数据有效")
}

pub fn champions() -> Vec<Value> {
    load(include_str!("../data/champions.json"))
}

pub fn statics() -> Vec<(&'static str, Value)> {
    const A: &str = "/lol-game-data/assets/v1/";
    let path = |n: &str| -> &'static str { Box::leak(format!("{A}{n}").into_boxed_str()) };
    vec![
        (path("champion-summary.json"), Value::Array(champions())),
        (path("perks.json"), perks()),
        (path("perkstyles.json"), json!({ "schemaVersion": 2, "styles": load(include_str!("../data/styles.json")) })),
        (path("summoner-spells.json"), Value::Array(load(include_str!("../data/spells.json")))),
        (path("items.json"), Value::Array(load(include_str!("../data/items.json")))),
        ("/lol-game-queues/v1/queues", queues()),
        ("/lol-game-queues/v1/custom", custom_queues()),
        ("/lol-game-queues/v1/custom-non-default", custom_non_default_queues()),
        ("/lol-perks/v1/recommended-champion-positions", lanes()),
    ]
}

/// 各英雄常去的分路。只有几个英雄是手写的，其余按类型凑，仅供预览。
fn lanes() -> Value {
    let guess = |c: &Value| -> Vec<&str> {
        match (c["id"].as_i64().unwrap_or(0), c["roles"][0].as_str().unwrap_or("")) {
            (64 | 254 | 104 | 234 | 5 | 11 | 141, _) => vec!["JUNGLE"],
            (86 | 122 | 164 | 266 | 58, _) => vec!["TOP"],
            (103 | 238 | 61, _) => vec!["MIDDLE"],
            (157, _) => vec!["MIDDLE", "TOP", "BOTTOM"],
            (_, "marksman") => vec!["BOTTOM"],
            (_, "support") => vec!["UTILITY"],
            (_, "mage") => vec!["MIDDLE", "UTILITY"],
            (_, "assassin") => vec!["MIDDLE", "JUNGLE"],
            (_, "tank") => vec!["TOP", "JUNGLE", "UTILITY"],
            _ => vec!["TOP", "JUNGLE"],
        }
    };
    let list = champions().into_iter().filter(|c| c["id"].as_i64() > Some(0));
    Value::Object(list.map(|c| (c["id"].to_string(), json!({ "recommendedPositions": guess(&c) }))).collect())
}

fn queues() -> Value {
    let q = |id: i64, name: &str, short: &str, map: i64, mode: &str, ranked: bool, pos: bool, max: i64, vis: bool, on: bool| {
        let group = match map {
            11 => "kSummonersRift",
            12 => "kARAM",
            22 => "kTeamfightTactics",
            _ => "kAlternativeLeagueGameModes",
        };
        json!({
            "id": id, "name": name, "shortName": short, "description": name, "mapId": map, "gameMode": mode,
            "category": "PvP", "isRanked": ranked, "isVisible": vis, "isCustom": false,
            "queueAvailability": if on { "Available" } else { "PlatformDisabled" },
            "showPositionSelector": pos, "maximumParticipantListSize": max,
            "gameSelectCategory": "kPvP", "gameSelectModeGroup": group, "gameSelectPriority": 0
        })
    };
    json!([
        q(420, "排位赛 单排/双排", "单双排", 11, "CLASSIC", true, true, 2, true, true),
        q(440, "排位赛 灵活排位", "灵活排位", 11, "CLASSIC", true, true, 5, true, true),
        q(430, "匹配模式", "匹配", 11, "CLASSIC", false, false, 5, true, true),
        q(480, "快速模式", "快速", 11, "SWIFTPLAY", false, true, 5, true, true),
        q(450, "极地大乱斗", "大乱斗", 12, "ARAM", false, false, 5, true, true),
        q(2400, "海克斯大乱斗", "海克斯", 12, "KIWI", false, false, 5, true, true),
        q(1100, "云顶之弈 排位赛", "云顶排位", 22, "TFT", true, false, 3, true, true),
        q(1090, "云顶之弈 匹配模式", "云顶之弈", 22, "TFT", false, false, 8, true, true),
        q(1160, "云顶之弈 双人作战", "云顶双人", 22, "TFT", true, false, 2, true, true),
        // 真实国服 /lol-game-queues/v1/queues 中常驻的隐藏/内部云顶队列（isVisible=false 但 queueAvailability=Available）
        q(1101, "单人 (排位赛)", "单人 (排位赛)", 22, "TFT", true, false, 1, false, true),
        q(7011, "《云顶之弈》个性化内容查看器", "《云顶之弈》个性化内容查看器", 22, "TFT", false, false, 1, false, true),
        q(1700, "斗魂竞技场", "斗魂", 30, "CHERRY", false, false, 8, true, false),
    ])
}

/// 真实 16.x 客户端 `/lol-game-queues/v1/custom` 返回结构（mutator id 即自定义队列 ID）。
fn custom_queues() -> Value {
    json!({
        "queueAvailability": "Available",
        "spectatorPolicies": ["LobbyAllowed", "FriendsAllowed", "AllAllowed", "NotAllowed"],
        "spectatorSlotLimit": 6,
        "gameServerRegions": [],
        "subcategories": [
            {
                "mapId": 11,
                "gameMode": "CLASSIC",
                "numPlayersPerTeam": 5,
                "queueAvailability": "Available",
                "customSpectatorPolicies": ["LobbyAllowed", "FriendsAllowed", "AllAllowed", "NotAllowed"],
                "mutators": [
                    { "id": 3100, "name": "GAME_CFG_PICK_BLIND", "pickMode": "SimulPickStrategy", "banMode": "SkipBanStrategy" },
                    { "id": 3110, "name": "GAME_CFG_DRAFT_STD", "pickMode": "DraftModePickStrategy", "banMode": "StandardBanStrategy" },
                    { "id": 3120, "name": "GAME_CFG_PICK_RANDOM", "pickMode": "AllRandomPickStrategy", "banMode": "SkipBanStrategy" }
                ]
            },
            {
                "mapId": 12,
                "gameMode": "ARAM",
                "numPlayersPerTeam": 5,
                "queueAvailability": "Available",
                "customSpectatorPolicies": ["LobbyAllowed", "FriendsAllowed", "AllAllowed", "NotAllowed"],
                "mutators": [
                    { "id": 3220, "name": "GAME_CFG_PICK_RANDOM", "pickMode": "AllRandomPickStrategy", "banMode": "SkipBanStrategy" },
                    { "id": 3200, "name": "GAME_CFG_PICK_BLIND", "pickMode": "SimulPickStrategy", "banMode": "SkipBanStrategy" }
                ]
            }
        ]
    })
}

fn custom_non_default_queues() -> Value {
    json!({
        "queueAvailability": "Available",
        "spectatorPolicies": ["AllAllowed", "NotAllowed"],
        "spectatorSlotLimit": 0,
        "gameServerRegions": [],
        "subcategories": [
            {
                "mapId": 11,
                "gameMode": "PRACTICETOOL",
                "numPlayersPerTeam": 5,
                "queueAvailability": "Available",
                "customSpectatorPolicies": ["AllAllowed", "NotAllowed"],
                "mutators": [
                    { "id": 3140, "name": "GAME_CFG_PICK_BLIND", "pickMode": "SimulPickStrategy", "banMode": "SkipBanStrategy" }
                ]
            }
        ]
    })
}

pub const ALLIES: [(&str, &str); 4] =
    [("青山入我怀", "0317"), ("别追我没闪", "8848"), ("晚风告白", "52013"), ("打野在吃烤肉", "6666")];

pub fn summoner(id: i64, name: &str, tag: &str, level: i64) -> Value {
    json!({
        "summonerId": id, "accountId": id, "puuid": format!("00000000-0000-4000-8000-{id:012}"),
        "gameName": name, "tagLine": tag, "displayName": name, "internalName": name,
        "summonerLevel": level, "profileIconId": 501 + id % 80, "percentCompleteForNextLevel": 63
    })
}

/// (编号, 名字, 标签, 状态, 签名, 对局状态, 分组)
const FRIENDS: [(i64, &str, &str, &str, &str, &str, &str); 14] = [
    (2001, "北辰不眠", "0001", "chat", "今晚上分", "outOfGame", "开黑"),
    (2002, "三更补刀", "1024", "chat", "", "hosting_RANKED_SOLO_5x5", "开黑"),
    (2003, "一碗阳春面", "777", "dnd", "", "inGame", "开黑"),
    (2004, "雾里看塔", "2333", "dnd", "只玩辅助", "championSelect", "开黑"),
    (2005, "橘子汽水", "CN1", "away", "吃饭去了", "outOfGame", "开黑"),
    (2006, "落日飞车", "9527", "chat", "", "inQueue", "一般"),
    (2007, "南巷旧人", "404", "dnd", "", "inGame", "一般"),
    (2008, "小熊软糖", "0520", "chat", "缺中单", "outOfGame", "一般"),
    (2009, "河道蟹保护协会", "110", "away", "", "outOfGame", "一般"),
    (2010, "折纸飞机", "2026", "mobile", "", "", "一般"),
    (2011, "夜航船", "3721", "offline", "", "", "一般"),
    (2012, "松间明月", "1314", "offline", "", "", "一般"),
    (2013, "半杯冰美式", "007", "offline", "戒游戏一个月", "", "一般"),
    (2014, "山外小楼", "12306", "offline", "", "", "一般"),
];

pub fn friend_groups() -> Vec<Value> {
    vec![
        json!({ "id": 1, "name": "开黑", "priority": 100, "collapsed": false, "isMetaGroup": false, "isLocalized": false }),
        json!({ "id": 0, "name": "一般", "priority": 0, "collapsed": false, "isMetaGroup": false, "isLocalized": true }),
    ]
}

pub fn friends() -> Vec<Value> {
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    FRIENDS
        .iter()
        .map(|(id, name, tag, availability, status, game, group)| {
            let started = if *game == "inGame" {
                let mins = 12 + (*id % 19);
                (now_ms - mins * 60_000).to_string()
            } else {
                String::new()
            };
            let queue_type = match *id {
                2003 | 2007 => "RANKED_SOLO_5x5",
                _ => "",
            };
            let game_id = if matches!(*id, 2003 | 2007) { "99001" } else { "" };
            let party_id = if matches!(*id, 2001 | 2002) { "party-duo-1" } else { "" };
            json!({
                "id": format!("{id}@hn10.pvp.net"), "pid": format!("{id}@hn10.pvp.net"), "summonerId": id,
                "puuid": format!("00000000-0000-4000-8000-{id:012}"),
                "gameName": name, "gameTag": tag, "name": name, "note": "", "icon": 501 + id % 80,
                "availability": availability, "statusMessage": status,
                "groupId": if *group == "一般" { 0 } else { 1 }, "groupName": group, "product": "league_of_legends",
                "lastSeenOnlineTimestamp": null,
                "lol": {
                    "gameStatus": game, "championId": (id % 150).to_string(), "level": (30 + id % 400).to_string(),
                    "timeStamp": started, "gameQueueType": queue_type, "gameId": game_id, "partyId": party_id,
                    "rankedLeagueTier": (["GOLD", "PLATINUM", "EMERALD", "DIAMOND"][*id as usize % 4]),
                    "rankedLeagueDivision": (["I", "II", "III", "IV"][*id as usize % 4])
                }
            })
        })
        .collect()
}

pub fn friend_summoner(id: i64) -> Option<Value> {
    if id == ME {
        return Some(summoner(ME, "渡口听雨", "60606", 312));
    }
    if let Some((_, name, tag)) = ALLIES.iter().enumerate().map(|(i, a)| (3001 + i as i64, a.0, a.1)).find(|a| a.0 == id) {
        return Some(summoner(id, name, tag, 100 + id % 200));
    }
    FRIENDS.iter().find(|f| f.0 == id).map(|f| summoner(id, f.1, f.2, 80 + id % 300))
}

/// 占位说明带上真实数据里常见的标签，用来验证去标签和换行。
fn perks() -> Value {
    let mut list = load(include_str!("../data/perks.json"));
    for perk in &mut list {
        perk["shortDesc"] = json!(
            "模拟环境的占位说明：命中敌方英雄后获得<font color='#fff'>一层效果</font>，叠满后效果增强，脱离战斗一段时间后消失。"
        );
    }
    Value::Array(list)
}

pub fn ranked(lp: i64) -> Value {
    json!({ "queues": [
        { "queueType": "RANKED_SOLO_5x5", "tier": "EMERALD", "division": "II", "leaguePoints": lp, "wins": 87, "losses": 79,
          "isProvisional": false, "previousSeasonEndTier": "PLATINUM", "previousSeasonEndDivision": "I" },
        { "queueType": "RANKED_FLEX_SR", "tier": "PLATINUM", "division": "I", "leaguePoints": 41, "wins": 23, "losses": 18,
          "isProvisional": false, "previousSeasonEndTier": "GOLD", "previousSeasonEndDivision": "III" },
        { "queueType": "RANKED_TFT", "tier": "DIAMOND", "division": "IV", "leaguePoints": 34, "wins": 19, "losses": 15,
          "isProvisional": false, "previousSeasonEndTier": "EMERALD", "previousSeasonEndDivision": "II" }
    ]})
}

pub fn pages() -> Vec<Value> {
    let page = |id: i64, name: &str, p: i64, s: i64, perks: [i64; 9], current: bool| {
        json!({ "id": id, "name": name, "primaryStyleId": p, "subStyleId": s, "selectedPerkIds": perks, "current": current,
                "isEditable": true, "isDeletable": true, "isValid": true, "isTemporary": false, "order": id })
    };
    vec![
        page(1, "上单 征服者", 8000, 8400, [8010, 9111, 9104, 8299, 8444, 8242, 5005, 5008, 5001], true),
        page(2, "对线 不灭", 8400, 8000, [8437, 8446, 8444, 8451, 9111, 9104, 5005, 5008, 5001], false),
        page(3, "中单 电刑", 8100, 8200, [8112, 8143, 8140, 8135, 8226, 8210, 5008, 5008, 5001], false),
    ]
}

/// 伪随机但固定，保证截图和测试可重复。
pub fn dice(seed: i64, salt: i64, range: std::ops::Range<i64>) -> i64 {
    let mut x = (seed.wrapping_mul(6_364_136_223_846_793_005) ^ salt.wrapping_mul(1_442_695_040_888_963_407)) as u64;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    range.start + (x % (range.end - range.start) as u64) as i64
}

pub fn games(now_ms: i64) -> Vec<Value> {
    let champs: Vec<i64> = champions().iter().filter_map(|c| c["id"].as_i64()).collect();
    let items: Vec<i64> = load(include_str!("../data/items.json"))
        .iter()
        .filter_map(|i| i["id"].as_i64())
        .filter(|i| (3000..4000).contains(i))
        .collect();
    let mut at = now_ms - 2_400_000;
    (0..20)
        .map(|n| {
            let id = 8_800_000_000 - n * 137;
            at -= dice(id, 1, 2_200_000..9_000_000) + if n % 5 == 4 { 50_000_000 } else { 0 };
            let win = dice(id, 2, 0..100) < 55;
            let remake = n == 6;
            let duration = if remake { 192 } else { dice(id, 3, 1_080..2_460) };
            let queue = [420, 420, 440, 420, 450, 420, 420, 430][n as usize % 8];
            let participants: Vec<Value> = (1..=10)
                .map(|p| {
                    let d = |salt: i64, r| dice(id * 11 + p, salt, r);
                    let blue = p <= 5;
                    let won = blue == win;
                    let carry = if won { 3 } else { 0 };
                    let support = p % 5 == 0;
                    json!({
                        "participantId": p, "teamId": if blue { 100 } else { 200 },
                        "championId": champs[d(9, 0..champs.len() as i64) as usize], "spell1Id": 4,
                        "spell2Id": ([12, 11, 14, 7, 3][(p as usize - 1) % 5]),
                        "timeline": { "lane": (["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "BOTTOM"][(p as usize - 1) % 5]), "role": if support { "DUO_SUPPORT" } else { "SOLO" } },
                        "stats": {
                            "win": won, "kills": if remake { 0 } else { d(10, 0..11) + carry }, "deaths": if remake { 0 } else { d(11, 1..12) - carry.min(1) },
                            "assists": if remake { 0 } else { d(12, 2..16) + carry }, "champLevel": if remake { 3 } else { d(13, 12..19) },
                            "goldEarned": d(14, 8_000..17_000) * duration / 1_700, "totalMinionsKilled": if support { 30 } else { d(15, 120..260) * duration / 1_700 },
                            "neutralMinionsKilled": d(16, 0..30), "totalDamageDealtToChampions": d(17, 9_000..41_000) * duration / 1_700,
                            "totalDamageTaken": d(18, 12_000..45_000) * duration / 1_700, "visionScore": d(19, 8..60), "largestMultiKill": d(20, 1..5),
                            "gameEndedInEarlySurrender": remake, "teamEarlySurrendered": false,
                            "item0": items[d(21, 0..items.len() as i64) as usize], "item1": items[d(22, 0..items.len() as i64) as usize],
                            "item2": items[d(23, 0..items.len() as i64) as usize], "item3": items[d(24, 0..items.len() as i64) as usize],
                            "item4": if d(25, 0..3) > 0 { items[d(26, 0..items.len() as i64) as usize] } else { 0 }, "item5": 0, "item6": 3340,
                            "perk0": 8010, "perkPrimaryStyle": 8000, "perkSubStyle": 8400
                        }
                    })
                })
                .collect();
            let identities: Vec<Value> = (1..=10)
                .map(|p| {
                    let (name, tag) = match p { 1 => ("渡口听雨".into(), "60606".to_string()), 2..=5 => { let a = ALLIES[p as usize - 2]; (a.0.to_string(), a.1.into()) } _ => (format!("对手{}号", p - 5), "0000".into()) };
                    json!({ "participantId": p, "player": { "gameName": name, "tagLine": tag, "summonerId": if p == 1 { ME } else { 9000 + p }, "puuid": if p == 1 { format!("00000000-0000-4000-8000-{ME:012}") } else { format!("p{p}") }, "profileIcon": 20 + p } })
                })
                .collect();
            let team = |t: i64, w: bool| json!({ "teamId": t, "win": if w { "Win" } else { "Fail" }, "towerKills": dice(id, t, 1..11), "dragonKills": dice(id, t + 1, 0..5), "baronKills": dice(id, t + 2, 0..2), "bans": [] });
            json!({
                "gameId": id, "gameCreation": at, "gameDuration": duration, "gameMode": if queue == 450 { "ARAM" } else { "CLASSIC" },
                "queueId": queue, "mapId": if queue == 450 { 12 } else { 11 }, "endOfGameResult": "GameComplete",
                "participants": participants, "participantIdentities": identities, "teams": [team(100, win), team(200, !win)]
            })
        })
        .collect()
}

// ------------------------------------------------------------ 皮肤、守卫、表情

/// 只保留编号和名称，路径按客户端的固定格式拼出来。
fn skin_file() -> &'static Value {
    static FILE: std::sync::LazyLock<Value> =
        std::sync::LazyLock::new(|| serde_json::from_str(include_str!("../data/skins.json")).expect("内置数据有效"));
    &FILE
}

pub fn skins() -> Vec<(i64, String)> {
    let list = skin_file()["skins"].as_array().into_iter().flatten();
    list.map(|s| (s[0].as_i64().unwrap_or(0), s[1].as_str().unwrap_or("").to_string())).collect()
}

/// (炫彩编号, 名称, 所属皮肤)
pub fn chromas() -> Vec<(i64, String, i64)> {
    let list = skin_file()["chromas"].as_array().into_iter().flatten();
    list.map(|s| (s[0].as_i64().unwrap_or(0), s[1].as_str().unwrap_or("").to_string(), s[2].as_i64().unwrap_or(0))).collect()
}

pub fn wards() -> Vec<Value> {
    load(include_str!("../data/wards.json"))
}

pub fn emotes() -> Vec<Value> {
    load(include_str!("../data/emotes.json"))
}

pub fn skin_name(id: i64) -> String {
    skins().into_iter().find(|s| s.0 == id).map_or_else(|| format!("皮肤 {id}"), |s| s.1)
}

pub fn champion_title(id: i64) -> String {
    champions().iter().find(|c| c["id"] == id).and_then(|c| c["description"].as_str()).unwrap_or("").to_string()
}

fn alias(champion: i64) -> &'static str {
    static NAMES: std::sync::LazyLock<std::collections::HashMap<i64, String>> = std::sync::LazyLock::new(|| {
        champions().iter().filter_map(|c| Some((c["id"].as_i64()?, c["alias"].as_str()?.to_string()))).collect()
    });
    NAMES.get(&champion).map_or("", String::as_str)
}

/// 和真实 `skins.json` 里的 `tilePath`、`splashPath` 同一格式；`kind` 是 tile 或 centered。
pub fn art_path(skin: i64, kind: &str) -> String {
    let (name, n) = (alias(skin / 1000), skin % 1000);
    let dir = if n == 0 { "Base".to_string() } else { format!("Skin{n:02}") };
    format!("/lol-game-data/assets/ASSETS/Characters/{name}/Skins/{dir}/Images/{}_splash_{kind}_{n}.jpg", name.to_lowercase())
}

/// 界面用来查名称和图片路径的几份清单。
pub fn asset_lists() -> Vec<(&'static str, Value)> {
    let mut map = serde_json::Map::new();
    for (id, name) in skins() {
        map.insert(id.to_string(), json!({ "id": id, "name": name, "tilePath": art_path(id, "tile"), "splashPath": art_path(id, "centered"), "chromas": null }));
    }
    for (id, name, base) in chromas() {
        let chroma = json!({ "id": id, "name": name, "chromaPath": format!("/lol-game-data/assets/ASSETS/Chroma/{id}.png") });
        match map.get_mut(&base.to_string()).map(|s| &mut s["chromas"]) {
            Some(Value::Array(list)) => list.push(chroma),
            Some(slot) => *slot = json!([chroma]),
            None => {}
        }
    }
    const A: &str = "/lol-game-data/assets/ASSETS/Loot/";
    let item =
        |id: &str, name: &str, image: &str| json!({ "id": id, "name": name, "description": "", "image": format!("{A}{image}") });
    let loot = json!({
        "LootItems": [
            item("CHEST_generic", "海克斯科技宝箱", "chest_generic.png"),
            item("CHEST_224", "杰作宝箱", "Masterwork_chest_224.png"),
            item("CHEST_96", "荣誉魔法引擎 1", "Capsule_3.png"),
            item("CURRENCY_champion", "", "currency_champion.png"),
            item("CURRENCY_cosmetic", "", "currency_cosmetic.png"),
            item("CURRENCY_mythic", "神话精萃", "Mythic_Essence_490px.png")
        ],
        "LootRecipes": [], "LootTables": [], "LootBundles": []
    });
    let tft_companions = json!([
        { "itemId": 30001, "contentId": "tft-comp-1", "name": "河灵", "loadoutsIcon": art_path(103_000, "tile"), "level": 1, "speciesName": "河灵" },
        { "itemId": 30002, "contentId": "tft-comp-2", "name": "羽饰骑士", "loadoutsIcon": art_path(86_000, "tile"), "level": 2, "speciesName": "羽饰骑士" },
        { "itemId": 30003, "contentId": "tft-comp-3", "name": "胖胖龙", "loadoutsIcon": art_path(157_000, "tile"), "level": 3, "speciesName": "胖胖龙" },
        { "itemId": 30004, "contentId": "tft-comp-4", "name": "小小亚索", "loadoutsIcon": art_path(157_001, "tile"), "level": 1, "speciesName": "小小英雄" },
        { "itemId": 30005, "contentId": "tft-comp-5", "name": "小小阿狸", "loadoutsIcon": art_path(103_015, "tile"), "level": 1, "speciesName": "小小英雄" },
        { "itemId": 30006, "contentId": "tft-comp-6", "name": "夜月兔", "loadoutsIcon": art_path(222_004, "tile"), "level": 2, "speciesName": "夜月兔" },
        { "itemId": 30099, "contentId": "tft-comp-99", "name": "未拥有小小英雄", "loadoutsIcon": art_path(238_003, "tile"), "level": 1, "speciesName": "其他" }
    ]);
    let tft_maps = json!([
        { "itemId": 1001, "contentId": "tft-map-1", "name": "默认棋盘", "loadoutsIcon": "/lol-game-data/assets/content/src/LeagueClient/GameModeAssets/TFT/img/parties-background.jpg", "level": 0, "groupName": "经典" },
        { "itemId": 1002, "contentId": "tft-map-2", "name": "弗雷尔卓德", "loadoutsIcon": "/lol-game-data/assets/content/src/LeagueClient/GameModeAssets/ARAM/img/parties-background.jpg", "level": 0, "groupName": "主题" },
        { "itemId": 1003, "contentId": "tft-map-3", "name": "神龙之境", "loadoutsIcon": "/lol-game-data/assets/content/src/LeagueClient/GameModeAssets/Classic_SRU/img/map-south.png", "level": 0, "groupName": "神话" },
        { "itemId": 1004, "contentId": "tft-map-4", "name": "星之守护者", "loadoutsIcon": "/lol-game-data/assets/content/src/LeagueClient/GameModeAssets/Cherry/img/parties-background.jpg", "level": 0, "groupName": "神话" },
        { "itemId": 1099, "contentId": "tft-map-99", "name": "未拥有棋盘", "loadoutsIcon": "", "level": 0, "groupName": "其他" }
    ]);
    let tft_booms = json!([
        { "itemId": 2001, "contentId": "tft-boom-1", "name": "默认进攻", "loadoutsIcon": format!("{A}chest_generic.png"), "level": 1, "groupName": "经典" },
        { "itemId": 2002, "contentId": "tft-boom-2", "name": "海克斯光束", "loadoutsIcon": format!("{A}Masterwork_chest_224.png"), "level": 2, "groupName": "海克斯" },
        { "itemId": 2003, "contentId": "tft-boom-3", "name": "星辰坠落", "loadoutsIcon": format!("{A}Mythic_Essence_490px.png"), "level": 3, "groupName": "神话" },
        { "itemId": 2004, "contentId": "tft-boom-4", "name": "金铲铲冲击", "loadoutsIcon": format!("{A}Capsule_3.png"), "level": 3, "groupName": "赛季" },
        { "itemId": 2099, "contentId": "tft-boom-99", "name": "未拥有特效", "loadoutsIcon": "", "level": 1, "groupName": "其他" }
    ]);
    vec![
        ("/lol-game-data/assets/v1/skins.json", Value::Object(map)),
        ("/lol-game-data/assets/v1/loot.json", loot),
        ("/lol-game-data/assets/v1/ward-skins.json", Value::Array(wards())),
        ("/lol-game-data/assets/v1/summoner-emotes.json", Value::Array(emotes())),
        ("/lol-game-data/assets/v1/companions.json", tft_companions),
        ("/lol-game-data/assets/v1/tftmapskins.json", tft_maps),
        ("/lol-game-data/assets/v1/tftdamageskins.json", tft_booms),
    ]
}
