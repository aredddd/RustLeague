//! 分路，以及从阵容推断谁走哪一路。
//! 推断算法改写自 LeagueAkari（MIT，见 THIRD_PARTY_NOTICES.md）。

use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lane {
    Top,
    Jungle,
    Mid,
    Bot,
    Support,
}

impl Lane {
    pub const ALL: [Lane; 5] = [Lane::Top, Lane::Jungle, Lane::Mid, Lane::Bot, Lane::Support];

    /// 各来源写法不一（BOTTOM 与 ADC，UTILITY 与 SUPPORT）。不认识就返回 `None`，不猜默认值。
    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw.to_ascii_uppercase().as_str() {
            "TOP" => Lane::Top,
            "JUNGLE" => Lane::Jungle,
            "MIDDLE" | "MID" => Lane::Mid,
            "BOTTOM" | "ADC" => Lane::Bot,
            "UTILITY" | "SUPPORT" => Lane::Support,
            _ => return None,
        })
    }

    /// 客户端的写法，也是发给客户端时用的。
    pub fn key(self) -> &'static str {
        match self {
            Lane::Top => "TOP",
            Lane::Jungle => "JUNGLE",
            Lane::Mid => "MIDDLE",
            Lane::Bot => "BOTTOM",
            Lane::Support => "UTILITY",
        }
    }

    /// 全部界面共用的叫法。
    pub fn label(self) -> &'static str {
        match self {
            Lane::Top => "上单",
            Lane::Jungle => "打野",
            Lane::Mid => "中单",
            Lane::Bot => "下路",
            Lane::Support => "辅助",
        }
    }

    pub(crate) fn opgg(self) -> &'static str {
        match self {
            Lane::Top => "top",
            Lane::Jungle => "jungle",
            Lane::Mid => "mid",
            Lane::Bot => "adc",
            Lane::Support => "support",
        }
    }
}

/// 分路是怎么知道的。猜的要让界面能标出来，用户也可以改。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneFrom {
    Client,
    Guess,
    User,
}

/// 英雄在各路的登场占比，0 到 1。
pub type LaneRates = HashMap<i64, [f64; 5]>;

pub(crate) struct Sitter {
    pub champion: i64,
    pub client: Option<Lane>,
    pub user: Option<Lane>,
}

/// 占比为零的分路也给一点可能，否则冷门选法会让整队无解。
const UNPLAYED: f64 = 0.001;

/// 整队一起推断：逐个看会把两个摇摆英雄放到同一路。用户指定的优先，其次是客户端给的。
/// 没有英雄也没有已知分路的人返回 `None`。
pub(crate) fn assign(team: &[Sitter], rates: &LaneRates) -> Vec<Option<(Lane, LaneFrom)>> {
    let mut lanes: Vec<Option<(Lane, LaneFrom)>> = vec![None; team.len()];
    let mut taken = [false; 5];
    let known = [
        (LaneFrom::User, team.iter().map(|s| s.user).collect::<Vec<_>>()),
        (LaneFrom::Client, team.iter().map(|s| s.client).collect()),
    ];
    for (from, claims) in known {
        for (i, lane) in claims.into_iter().enumerate() {
            if let Some(lane) = lane
                && lanes[i].is_none()
                && !taken[lane as usize]
            {
                lanes[i] = Some((lane, from));
                taken[lane as usize] = true;
            }
        }
    }
    let open: Vec<usize> = (0..team.len()).filter(|&i| lanes[i].is_none() && team[i].champion > 0).collect();
    // 多于五人的模式没有分路可言
    if open.len() <= taken.iter().filter(|t| !**t).count() {
        let mut best = (f64::NEG_INFINITY, Vec::new());
        search(team, rates, &open, &mut taken, &mut Vec::new(), 0.0, &mut best);
        for (&i, lane) in open.iter().zip(best.1) {
            lanes[i] = Some((lane, LaneFrom::Guess));
        }
    }
    lanes
}

fn search(
    team: &[Sitter],
    rates: &LaneRates,
    open: &[usize],
    taken: &mut [bool; 5],
    path: &mut Vec<Lane>,
    score: f64,
    best: &mut (f64, Vec<Lane>),
) {
    let Some(&member) = open.get(path.len()) else {
        if score > best.0 {
            *best = (score, path.clone());
        }
        return;
    };
    for lane in Lane::ALL {
        if taken[lane as usize] {
            continue;
        }
        let rate = rates.get(&team[member].champion).map_or(0.0, |r| r[lane as usize]);
        taken[lane as usize] = true;
        path.push(lane);
        search(team, rates, open, taken, path, score + rate.max(UNPLAYED).ln(), best);
        path.pop();
        taken[lane as usize] = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sit(champion: i64) -> Sitter {
        Sitter { champion, client: None, user: None }
    }

    fn lanes(team: &[Sitter], rates: &LaneRates) -> Vec<Option<Lane>> {
        assign(team, rates).into_iter().map(|l| l.map(|l| l.0)).collect()
    }

    #[test]
    fn client_values_from_both_vocabularies() {
        assert_eq!(Lane::parse("BOTTOM"), Lane::parse("adc"));
        assert_eq!(Lane::parse("utility"), Some(Lane::Support));
        // 队友的 assignedPosition 到查询参数，一路不能串
        let asked = ["top", "jungle", "middle", "bottom", "utility"].map(|p| Lane::parse(p).unwrap().opgg());
        assert_eq!(asked, ["top", "jungle", "mid", "adc", "support"]);
        assert!(Lane::ALL.iter().all(|l| Lane::parse(l.key()) == Some(*l) && Lane::parse(l.opgg()) == Some(*l)));
        // “补位”是排队时的选择，不是一条分路
        assert!(["FILL", "", "NONE", "UNSELECTED"].iter().all(|p| Lane::parse(p).is_none()));
        assert_eq!(Lane::parse(""), None);
        assert_eq!(Lane::parse("NONE"), None);
    }

    #[test]
    fn two_flexible_picks_do_not_share_a_lane() {
        // 1 上中都行但更常走上，2 几乎只走上
        let rates = HashMap::from([(1, [0.6, 0.0, 0.4, 0.0, 0.0]), (2, [0.98, 0.0, 0.02, 0.0, 0.0])]);
        assert_eq!(lanes(&[sit(1), sit(2)], &rates), [Some(Lane::Mid), Some(Lane::Top)]);
    }

    #[test]
    fn user_beats_client_and_the_loser_is_moved() {
        let rates = HashMap::from([(1, [0.9, 0.0, 0.1, 0.0, 0.0]), (2, [0.5, 0.0, 0.5, 0.0, 0.0])]);
        let team = [
            Sitter { champion: 1, client: Some(Lane::Top), user: None },
            Sitter { champion: 2, client: None, user: Some(Lane::Top) },
        ];
        let got = assign(&team, &rates);
        assert_eq!(got[1], Some((Lane::Top, LaneFrom::User)));
        assert_eq!(got[0], Some((Lane::Mid, LaneFrom::Guess)));
    }

    #[test]
    fn nobody_is_guessed_without_a_champion_or_in_huge_teams() {
        assert_eq!(lanes(&[sit(0)], &LaneRates::new()), [None]);
        let crowd: Vec<_> = (1..=8).map(sit).collect();
        assert!(lanes(&crowd, &LaneRates::new()).iter().all(Option::is_none));
    }
}
