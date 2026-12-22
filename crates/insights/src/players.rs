//! 玩家近况：近期战绩、常用英雄、段位、组队识别。
//! 组队识别的思路改写自 LeagueAkari（MIT，见 THIRD_PARTY_NOTICES.md）。

use std::collections::{BTreeMap, HashMap, HashSet};

use lcu::types::RankedStats;
use serde::Deserialize;

use crate::{
    Fault, Status,
    notes::Note,
    record::{GameRecord, Outcome},
};

/// 看最近多少局。
pub(crate) const RECENT: usize = 20;
/// 近期战绩里至少同队这么多局才推断为组队，与 LeagueAkari 的默认值一致。
const TOGETHER: usize = 5;
const FAVORITES: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// 国服战绩服务器，每局十个人的数据都有
    #[default]
    Sgp,
    /// 客户端后台，每局只有查询的那个人
    Client,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rank {
    /// 单双排
    pub solo: Option<RankLine>,
    /// 灵活组排
    pub flex: Option<RankLine>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RankLine {
    pub tier: String,
    pub division: String,
    pub points: i64,
    pub wins: i64,
    pub losses: i64,
}

pub(crate) fn rank(stats: RankedStats) -> Rank {
    let line = |kind: &str| {
        let q = stats.queues.iter().find(|q| q.queue_type == kind)?;
        let ranked = !matches!(q.tier.as_str(), "" | "NONE" | "NA");
        ranked.then(|| RankLine {
            tier: q.tier.clone(),
            division: q.division.clone(),
            points: q.league_points,
            wins: q.wins,
            losses: q.losses,
        })
    };
    Rank { solo: line("RANKED_SOLO_5x5"), flex: line("RANKED_FLEX_SR") }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub games: u32,
    pub wins: u32,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
}

impl Tally {
    fn add(&mut self, p: &crate::record::PlayerRecord) {
        self.games += 1;
        self.wins += u32::from(p.outcome == Outcome::Win);
        self.kills += p.kills;
        self.deaths += p.deaths;
        self.assists += p.assists;
    }

    pub fn win_rate(&self) -> f64 {
        self.wins as f64 / self.games.max(1) as f64
    }

    pub fn kda(&self) -> f64 {
        (self.kills + self.assists) as f64 / self.deaths.max(1) as f64
    }
}

/// 近期的一局，新的在前。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brief {
    pub id: i64,
    pub queue: i64,
    pub at: i64,
    pub champion: i64,
    pub outcome: Outcome,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Favorite {
    pub champion: i64,
    /// 近期用它打的
    pub recent: Tally,
    /// 成就等级与点数，读不到时为 0
    pub level: i64,
    pub points: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerCard {
    /// 选人时的座位号；进游戏后没有
    pub cell: Option<i64>,
    pub me: bool,
    /// 只用来写备注和打开战绩，不要显示，也不要写进日志
    pub puuid: String,
    pub name: String,
    pub tag: String,
    /// 客户端隐藏了身份，什么都查不到
    pub hidden: bool,
    pub champion: i64,
    pub status: Status,
    pub source: Source,
    pub rank: Option<Rank>,
    /// 不含重开、中止、自定义和人机
    pub total: Tally,
    /// 正数是连胜，负数是连败
    pub streak: i32,
    pub recent: Vec<Brief>,
    /// 近期用得多的在前，不够再用成就点数补
    pub favorites: Vec<Favorite>,
    /// 当前这个英雄的近期数据；没用过时场次为 0
    pub on_champion: Option<Favorite>,
    pub party: Option<Party>,
    pub note: Option<Note>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Party {
    /// 同一编号是一队，从 1 开始，两边不重复
    pub id: u8,
    /// 真为客户端给的，假为按近期同队次数推断的
    pub sure: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayersView {
    pub allies: Vec<PlayerCard>,
    /// 选人时对面没有身份，进游戏后才有
    pub enemies: Vec<PlayerCard>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Mastery {
    pub champion_id: i64,
    pub champion_level: i64,
    pub champion_points: i64,
}

impl PlayerCard {
    pub(crate) fn fill(&mut self, games: &[GameRecord], mastery: &[Mastery]) {
        let mut by_champion: HashMap<i64, Tally> = HashMap::new();
        self.recent.clear();
        for game in games.iter().filter(|g| g.counted) {
            let Some(p) = game.player(&self.puuid) else { continue };
            if self.name.is_empty() && !p.name.is_empty() {
                (self.name, self.tag) = (p.name.clone(), p.tag.clone());
            }
            if !matches!(p.outcome, Outcome::Win | Outcome::Loss) {
                continue;
            }
            self.total.add(p);
            by_champion.entry(p.champion).or_default().add(p);
            self.recent.push(Brief {
                id: game.id,
                queue: game.queue,
                at: game.at,
                champion: p.champion,
                outcome: p.outcome,
                kills: p.kills,
                deaths: p.deaths,
                assists: p.assists,
            });
        }
        if let Some(first) = self.recent.first() {
            let run = self.recent.iter().take_while(|g| g.outcome == first.outcome).count() as i32;
            self.streak = if first.outcome == Outcome::Win { run } else { -run };
        }
        let favorite = |champion: i64| {
            let m = mastery.iter().find(|m| m.champion_id == champion).copied().unwrap_or_default();
            let recent = by_champion.get(&champion).copied().unwrap_or_default();
            Favorite { champion, recent, level: m.champion_level, points: m.champion_points }
        };
        let mut played: Vec<Favorite> = by_champion.keys().filter(|c| **c > 0).map(|c| favorite(*c)).collect();
        // 只玩过一局的不算常用
        played.retain(|f| f.recent.games > 1);
        played.sort_by_key(|f| (std::cmp::Reverse((f.recent.games, f.points)), f.champion));
        let mut veterans: Vec<&Mastery> = mastery.iter().collect();
        veterans.sort_by_key(|m| std::cmp::Reverse(m.champion_points));
        for m in veterans {
            if played.len() >= FAVORITES {
                break;
            }
            if !played.iter().any(|f| f.champion == m.champion_id) {
                played.push(favorite(m.champion_id));
            }
        }
        played.truncate(FAVORITES);
        self.favorites = played;
        self.on_champion = (self.champion > 0).then(|| favorite(self.champion));
    }
}

/// 进游戏后客户端给出的两边名单。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Live {
    pub teams: [Vec<LivePlayer>; 2],
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct LivePlayer {
    pub puuid: String,
    pub champion_id: i64,
    /// 同一组队的人相同；0 表示没有
    pub team_participant_id: i64,
}

impl Live {
    pub fn read(value: serde_json::Value) -> Result<Self, Fault> {
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        struct Session {
            game_data: Data,
        }
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        struct Data {
            team_one: Vec<LivePlayer>,
            team_two: Vec<LivePlayer>,
        }
        let session: Session = lcu::json::parse(value).map_err(|_| Fault::BadData)?;
        Ok(Self { teams: [session.game_data.team_one, session.game_data.team_two] })
    }

    /// 名单有时晚几秒才齐。
    pub fn complete(&self) -> bool {
        self.teams.iter().all(|t| !t.is_empty() && t.iter().all(|p| !p.puuid.is_empty()))
    }
}

/// 找出组队。`teams` 是当前两边的人；`sure` 是客户端明说的分组。
/// 推断只看同一边的两个人在近期同队过多少局，跨边的老朋友不算。
pub(crate) fn parties(teams: [&[String]; 2], sure: &[Vec<String>], games: &[&GameRecord]) -> HashMap<String, Party> {
    let mut seen = HashSet::new();
    let mut together: HashMap<(&str, &str), usize> = HashMap::new();
    // 同一局会出现在好几个人的战绩里，只数一次
    for game in games.iter().filter(|g| g.counted && seen.insert(g.id)) {
        for team in teams {
            let here: Vec<_> = team.iter().filter_map(|p| Some((p.as_str(), game.player(p)?.team))).collect();
            for (i, a) in here.iter().enumerate() {
                for b in here[i + 1..].iter().filter(|b| b.1 == a.1) {
                    *together.entry((a.0, b.0)).or_default() += 1;
                }
            }
        }
    }
    let mut out = HashMap::new();
    let mut next = 1;
    for team in teams {
        let mut group: Vec<usize> = (0..team.len()).collect();
        let mut known = vec![false; team.len()];
        let at = |p: &str| team.iter().position(|t| t == p);
        for claimed in sure {
            let members: Vec<usize> = claimed.iter().filter_map(|p| at(p)).collect();
            if members.len() > 1 {
                members.iter().for_each(|&m| known[m] = true);
                let to = group[members[0]];
                let from: Vec<usize> = members.iter().map(|&m| group[m]).collect();
                group.iter_mut().filter(|g| from.contains(g)).for_each(|g| *g = to);
            }
        }
        for ((a, b), _) in together.iter().filter(|(_, n)| **n >= TOGETHER) {
            // 客户端明说的分组不再被推断改动
            if let (Some(a), Some(b)) = (at(a), at(b))
                && !known[a]
                && !known[b]
            {
                let (from, to) = (group[b], group[a]);
                group.iter_mut().filter(|g| **g == from).for_each(|g| *g = to);
            }
        }
        let mut sets: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        group.iter().enumerate().for_each(|(member, g)| sets.entry(*g).or_default().push(member));
        let mut sets: Vec<_> = sets.into_values().filter(|s| s.len() > 1).collect();
        sets.sort();
        for set in sets {
            for member in set {
                out.insert(team[member].clone(), Party { id: next, sure: known[member] });
            }
            next += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::PlayerRecord;

    fn game(id: i64, blue: &[&str], red: &[&str]) -> GameRecord {
        let one = |p: &&str, team| PlayerRecord { puuid: p.to_string(), team, ..Default::default() };
        GameRecord {
            id,
            counted: true,
            players: blue.iter().map(|p| one(p, 100)).chain(red.iter().map(|p| one(p, 200))).collect(),
            ..Default::default()
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn find(teams: [&[&str]; 2], sure: &[&[&str]], games: &[GameRecord]) -> HashMap<String, Party> {
        let (a, b) = (names(teams[0]), names(teams[1]));
        let sure: Vec<_> = sure.iter().map(|s| names(s)).collect();
        parties([&a, &b], &sure, &games.iter().collect::<Vec<_>>())
    }

    #[test]
    fn five_shared_games_make_a_party_and_repeats_count_once() {
        let many: Vec<_> = (0..5).map(|i| game(i, &["a", "b"], &["x"])).collect();
        assert_eq!(find([&["a", "b", "c"], &[]], &[], &many)["a"], Party { id: 1, sure: false });
        // 同一局从五个人的战绩里各来一份
        let same: Vec<_> = (0..5).map(|_| game(7, &["a", "b"], &[])).collect();
        assert!(find([&["a", "b"], &[]], &[], &same).is_empty());
    }

    #[test]
    fn being_opponents_is_not_a_party() {
        let past: Vec<_> = (0..9).map(|i| game(i, &["a"], &["b"])).collect();
        assert!(find([&["a", "b"], &[]], &[], &past).is_empty());
        let past: Vec<_> = (0..9).map(|i| game(i, &["a", "b"], &[])).collect();
        assert!(find([&["a"], &["b"]], &[], &past).is_empty(), "现在分在两边就不是一队");
    }

    #[test]
    fn overlapping_pairs_merge_and_sides_get_distinct_ids() {
        let mut past: Vec<_> = (0..5).map(|i| game(i, &["a", "b"], &["x", "y"])).collect();
        past.extend((5..10).map(|i| game(i, &["b", "c"], &[])));
        let got = find([&["a", "b", "c", "d"], &["x", "y"]], &[], &past);
        assert_eq!((got["a"].id, got["c"].id, got["x"].id), (1, 1, 2));
        assert!(!got.contains_key("d"));
    }

    #[test]
    fn client_groups_win_over_inference() {
        let past: Vec<_> = (0..9).map(|i| game(i, &["b", "c"], &[])).collect();
        let got = find([&["a", "b", "c"], &[]], &[&["a", "b"]], &past);
        assert_eq!(got["a"], Party { id: 1, sure: true });
        assert_eq!(got["b"], got["a"]);
        assert!(!got.contains_key("c"), "以前常一起玩，但这局客户端说没有");
    }

    #[test]
    fn card_skips_remakes_and_counts_streaks() {
        let one = |id, champion, outcome| GameRecord {
            id,
            counted: true,
            players: vec![PlayerRecord {
                puuid: "p".into(),
                name: "名".into(),
                champion,
                outcome,
                kills: 6,
                deaths: 2,
                assists: 4,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut custom = one(9, 5, Outcome::Win);
        custom.counted = false;
        let games =
            [custom, one(1, 1, Outcome::Remake), one(2, 1, Outcome::Loss), one(3, 1, Outcome::Loss), one(4, 2, Outcome::Win)];
        let mastery = [Mastery { champion_id: 77, champion_level: 9, champion_points: 900_000 }];
        let mut card = PlayerCard { puuid: "p".into(), champion: 2, ..Default::default() };
        card.fill(&games, &mastery);
        assert_eq!((card.total.games, card.total.wins, card.streak), (3, 1, -2));
        assert_eq!(card.total.kda(), 5.0);
        assert_eq!(card.favorites.iter().map(|f| f.champion).collect::<Vec<_>>(), [1, 77]);
        assert_eq!(card.on_champion.unwrap().recent.wins, 1);
        assert_eq!(card.name, "名");
    }
}
