//! 对局记录。国服战绩服务器与客户端后台的格式不同，统一成一种。
//! 字段对应关系与胜负判定改写自 LeagueAkari（MIT，见 THIRD_PARTY_NOTICES.md）。

use serde::{Deserialize, Deserializer};

use crate::Fault;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outcome {
    Win,
    #[default]
    Loss,
    /// 重开
    Remake,
    /// 服务器中止，不计胜负
    Abort,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameRecord {
    pub id: i64,
    pub queue: i64,
    pub mode: String,
    /// 开始时间，Unix 毫秒
    pub at: i64,
    pub seconds: i64,
    /// 匹配对局，不含自定义和人机
    pub counted: bool,
    /// 来自客户端后台的列表时只有查询的那个人
    pub players: Vec<PlayerRecord>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerRecord {
    pub puuid: String,
    pub name: String,
    pub tag: String,
    pub icon: i64,
    pub champion: i64,
    /// 斗魂竞技场是小队编号，其他模式是 100 或 200
    pub team: i64,
    pub outcome: Outcome,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub level: i64,
    pub cs: i64,
    pub gold: i64,
    pub damage: i64,
    pub taken: i64,
    pub vision: i64,
    pub items: [i64; 7],
    pub spells: [i64; 2],
    pub keystone: i64,
    pub sub_style: i64,
    /// 海斗与斗魂的强化，没有的位置为 0
    pub augments: [i64; 6],
    /// 客户端给的位置原文，可能为空
    pub position: String,
}

impl GameRecord {
    pub fn player(&self, puuid: &str) -> Option<&PlayerRecord> {
        self.players.iter().find(|p| p.puuid == puuid)
    }
}

/// 后台常把字段填成 `null`，一个空字段不该让整局读不出来。
fn lax<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

macro_rules! wire {
    ($($name:ident { $($(#[$meta:meta])* $field:ident : $ty:ty),* $(,)? })*) => {$(
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        struct $name { $(#[serde(deserialize_with = "lax")] $(#[$meta])* $field: $ty,)* }
    )*};
}

wire! {
    Game {
        game_id: i64, queue_id: i64, game_mode: String, game_type: String,
        game_creation: i64, game_duration: i64, end_of_game_result: String,
    }
    // 两种来源的个人数据字段同名，只是一层与两层的差别
    Stats {
        win: bool, game_ended_in_early_surrender: bool, team_early_surrendered: bool,
        kills: i64, deaths: i64, assists: i64, champ_level: i64,
        total_minions_killed: i64, neutral_minions_killed: i64, gold_earned: i64,
        total_damage_dealt_to_champions: i64, total_damage_taken: i64, vision_score: i64,
        item0: i64, item1: i64, item2: i64, item3: i64, item4: i64, item5: i64, item6: i64,
        player_augment1: i64, player_augment2: i64, player_augment3: i64,
        player_augment4: i64, player_augment5: i64, player_augment6: i64,
        player_subteam_id: i64,
        perk0: i64, perk_sub_style: i64,
    }
    SgpPlayer {
        puuid: String, riot_id_game_name: String, riot_id_tagline: String, profile_icon: i64,
        champion_id: i64, team_id: i64, spell1_id: i64, spell2_id: i64, team_position: String, perks: Perks,
    }
    Perks { styles: Vec<Style> }
    Style { style: i64, selections: Vec<Selection> }
    Selection { perk: i64 }
    ClientPlayer { participant_id: i64, champion_id: i64, team_id: i64, spell1_id: i64, spell2_id: i64, stats: Stats }
    Identity { participant_id: i64, player: Who }
    Who { puuid: String, game_name: String, tag_line: String, summoner_name: String, profile_icon: i64 }
}

/// 人机、新手教程与活动合作模式。
fn versus_ai(queue: i64) -> bool {
    matches!(queue, 31..=36 | 52 | 90..=92 | 800..=890 | 950..=961 | 981..=990 | 1030..=1071 | 1800..=1890 | 2000..=2020)
}

impl Game {
    fn head(&self) -> GameRecord {
        GameRecord {
            id: self.game_id,
            queue: self.queue_id,
            mode: self.game_mode.clone(),
            at: self.game_creation,
            seconds: self.game_duration,
            counted: self.game_type == "MATCHED_GAME" && !versus_ai(self.queue_id),
            players: Vec::new(),
        }
    }

    fn player(&self, s: &Stats, team: i64) -> PlayerRecord {
        let outcome = match () {
            _ if self.end_of_game_result.starts_with("Abort_") => Outcome::Abort,
            _ if s.game_ended_in_early_surrender => Outcome::Remake,
            _ if s.win && !s.team_early_surrendered => Outcome::Win,
            _ => Outcome::Loss,
        };
        PlayerRecord {
            team: if self.game_mode == "CHERRY" { s.player_subteam_id } else { team },
            outcome,
            kills: s.kills,
            deaths: s.deaths,
            assists: s.assists,
            level: s.champ_level,
            cs: s.total_minions_killed + s.neutral_minions_killed,
            gold: s.gold_earned,
            damage: s.total_damage_dealt_to_champions,
            taken: s.total_damage_taken,
            vision: s.vision_score,
            items: [s.item0, s.item1, s.item2, s.item3, s.item4, s.item5, s.item6],
            augments: [
                s.player_augment1,
                s.player_augment2,
                s.player_augment3,
                s.player_augment4,
                s.player_augment5,
                s.player_augment6,
            ],
            keystone: s.perk0,
            sub_style: s.perk_sub_style,
            ..Default::default()
        }
    }
}

/// 国服战绩服务器的一页。坏掉的单局跳过，返回值第二项是服务器给的条数，用来判断还有没有下一页。
pub(crate) fn from_sgp(body: &[u8]) -> Result<(Vec<GameRecord>, usize), Fault> {
    #[derive(Deserialize)]
    struct Page<'a> {
        #[serde(borrow)]
        games: Vec<Entry<'a>>,
    }
    #[derive(Deserialize)]
    struct Entry<'a> {
        #[serde(borrow)]
        json: Option<&'a serde_json::value::RawValue>,
    }
    // 头部、名单、个人分几次读：用 flatten 会先把整局缓存成通用值，几兆数据明显变慢
    #[derive(Deserialize)]
    struct Roster<'a> {
        #[serde(borrow)]
        participants: Vec<&'a serde_json::value::RawValue>,
    }
    let page: Page = serde_json::from_slice(body).map_err(|_| Fault::BadData)?;
    let total = page.games.len();
    let read = |raw: &str| -> Option<GameRecord> {
        let game: Game = serde_json::from_str(raw).ok()?;
        let roster: Roster = serde_json::from_str(raw).ok()?;
        let mut record = game.head();
        for one in roster.participants {
            let who: SgpPlayer = serde_json::from_str(one.get()).ok()?;
            let stats: Stats = serde_json::from_str(one.get()).ok()?;
            let style = |i: usize| who.perks.styles.get(i);
            record.players.push(PlayerRecord {
                keystone: style(0).and_then(|s| s.selections.first()).map_or(0, |s| s.perk),
                sub_style: style(1).map_or(0, |s| s.style),
                icon: who.profile_icon,
                champion: who.champion_id,
                spells: [who.spell1_id, who.spell2_id],
                puuid: who.puuid,
                name: who.riot_id_game_name,
                tag: who.riot_id_tagline,
                position: who.team_position,
                ..game.player(&stats, who.team_id)
            });
        }
        Some(record)
    };
    let games: Vec<_> = page.games.iter().filter_map(|g| g.json).filter_map(|raw| read(raw.get())).collect();
    if total > 0 && games.is_empty() { Err(Fault::BadData) } else { Ok((games, total)) }
}

/// 客户端后台的战绩列表。
pub(crate) fn from_client(body: &[u8]) -> Result<(Vec<GameRecord>, usize), Fault> {
    #[derive(Deserialize)]
    struct Page {
        games: Games,
    }
    #[derive(Deserialize)]
    struct Games {
        games: Vec<serde_json::Value>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Roster {
        participants: Vec<ClientPlayer>,
        participant_identities: Vec<Identity>,
    }
    let page: Page = serde_json::from_slice(body).map_err(|_| Fault::BadData)?;
    let total = page.games.games.len();
    let read = |raw: &serde_json::Value| -> Option<GameRecord> {
        let (game, roster) = (Game::deserialize(raw).ok()?, Roster::deserialize(raw).ok()?);
        let mut record = game.head();
        for p in &roster.participants {
            let who = &roster.participant_identities.iter().find(|i| i.participant_id == p.participant_id)?.player;
            record.players.push(PlayerRecord {
                icon: who.profile_icon,
                champion: p.champion_id,
                spells: [p.spell1_id, p.spell2_id],
                puuid: who.puuid.clone(),
                name: if who.game_name.is_empty() { who.summoner_name.clone() } else { who.game_name.clone() },
                tag: who.tag_line.clone(),
                ..game.player(&p.stats, p.team_id)
            });
        }
        Some(record)
    };
    let games: Vec<_> = page.games.games.iter().filter_map(read).collect();
    if total > 0 && games.is_empty() { Err(Fault::BadData) } else { Ok((games, total)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn game(change: impl Fn(&mut Value)) -> Value {
        let mut game = json!({ "json": {
            "gameId": 7, "queueId": 420, "gameMode": "CLASSIC", "gameType": "MATCHED_GAME", "gameCreation": 5, "gameDuration": 1500,
            "endOfGameResult": "GameComplete", "participants": [{
                "puuid": "p1", "riotIdGameName": "甲", "riotIdTagline": "1", "championId": 266, "teamId": 100, "win": true,
                "kills": 3, "deaths": 1, "assists": 4, "totalMinionsKilled": 180, "neutralMinionsKilled": 12, "item0": 3153,
                "spell1Id": 4, "spell2Id": 12, "playerAugment1": null, "teamPosition": null, "playerSubteamId": 3,
                "perks": { "styles": [{ "style": 8000, "selections": [{ "perk": 8010 }] }, { "style": 8400, "selections": [] }] }
            }]
        }});
        change(&mut game);
        game
    }

    fn read(games: &[Value]) -> Result<(Vec<GameRecord>, usize), Fault> {
        from_sgp(&serde_json::to_vec(&json!({ "games": games })).unwrap())
    }

    #[test]
    fn sgp_fields_land_in_the_right_places() {
        let (games, total) = read(&[game(|_| {})]).unwrap();
        let p = games[0].player("p1").unwrap();
        assert_eq!((total, games[0].id, games[0].counted), (1, 7, true));
        assert_eq!((p.outcome, p.cs, p.keystone, p.sub_style, p.items[0]), (Outcome::Win, 192, 8010, 8400, 3153));
        assert_eq!((p.name.as_str(), p.spells, p.team), ("甲", [4, 12], 100));
    }

    #[test]
    fn remakes_aborts_and_bots_are_told_apart() {
        let outcome = |change: fn(&mut Value)| read(&[game(change)]).unwrap().0[0].players[0].outcome;
        assert_eq!(outcome(|g| g["json"]["participants"][0]["gameEndedInEarlySurrender"] = true.into()), Outcome::Remake);
        assert_eq!(outcome(|g| g["json"]["endOfGameResult"] = "Abort_AntiCheatExit".into()), Outcome::Abort);
        assert_eq!(outcome(|g| g["json"]["participants"][0]["win"] = false.into()), Outcome::Loss);
        let counted = |change: fn(&mut Value)| read(&[game(change)]).unwrap().0[0].counted;
        assert!(!counted(|g| g["json"]["queueId"] = 890.into()));
        assert!(!counted(|g| g["json"]["gameType"] = "CUSTOM_GAME".into()));
        let arena = read(&[game(|g| g["json"]["gameMode"] = "CHERRY".into())]).unwrap();
        assert_eq!(arena.0[0].players[0].team, 3);
    }

    #[test]
    fn one_bad_game_is_skipped_but_all_bad_is_an_error() {
        let bad = game(|g| g["json"]["participants"] = "?".into());
        let empty = json!({ "metadata": {}, "json": null });
        let (games, total) = read(&[bad.clone(), game(|_| {}), empty]).unwrap();
        assert_eq!((games.len(), total), (1, 3), "条数照原样给，不影响翻页");
        assert_eq!(read(&[bad]), Err(Fault::BadData));
        assert_eq!(read(&[]).unwrap().0.len(), 0);
        assert_eq!(from_sgp(b"<html>"), Err(Fault::BadData));
    }

    /// 按真实体积造：二十局、每局十人、每人三百来个字段。
    #[test]
    fn a_full_page_parses_quickly() {
        let one = game(|g| {
            let mut p = g["json"]["participants"][0].clone();
            p["challenges"] =
                (0..260).map(|i| (format!("unusedStatisticField{i}"), Value::from(i as f64 * 1.5))).collect::<Value>();
            g["json"]["participants"] = vec![p; 10].into();
        });
        let body = serde_json::to_vec(&json!({ "games": vec![one; 20] })).unwrap();
        let started = std::time::Instant::now();
        assert_eq!(from_sgp(&body).unwrap().0.len(), 20);
        println!("解析一页战绩 {} KB 耗时 {:?}", body.len() / 1024, started.elapsed());
    }
}
