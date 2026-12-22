//! 推荐选人：每个座位一份完整列表，对面亮英雄后按对位胜率重排。
//! 打分思路改写自 LeagueAkari 的 draft-advisor（MIT，见 THIRD_PARTY_NOTICES.md）。
//! 改动：小样本往回拉时，先验会扣掉对手本身的强弱；队友只是预选的英雄不剔除，只做标记。

use std::{collections::HashMap, sync::Arc};

use crate::{
    Sample, Status,
    input::Draft,
    lane::{Lane, LaneFrom, Sitter, assign},
    opgg::{Matchups, Ranked},
    qq::{CnRate, Tiers},
};

/// 场次远小于它时，胜率基本等于先验，几十局的“神仙对位”带不偏排名。
const SMOOTHING: f64 = 1500.0;
/// 低于这些场次时界面应当调暗，不隐藏。
pub const FEW_BASE: u64 = 500;
pub const FEW_MATCHUP: u64 = 100;

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub champion: i64,
    /// 预计胜率，0 到 1，列表按它排
    pub score: f64,
    /// 这个英雄在这一路的总体数据（国际服，翡翠以上）
    pub base: Sample,
    /// 对上当前对手的数据；对手没亮或没有数据时为空
    pub matchup: Option<Sample>,
    /// 国服同一路的数据，只供参考，不参与打分
    pub cn: Option<CnRate>,
    /// 样本偏少，界面调暗
    pub small: bool,
    /// 有队友正亮着它但还没锁，值是队友的座位号
    pub wanted_by: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SeatPicks {
    pub cell: i64,
    pub me: bool,
    pub lane: Option<Lane>,
    pub lane_from: Option<LaneFrom>,
    pub champion: i64,
    /// 对面同一路已亮出的英雄
    pub opponent: Option<i64>,
    /// 当前英雄的预计胜率
    pub score: Option<f64>,
    /// 当前英雄对上对手的数据
    pub matchup: Option<Sample>,
    /// 完整列表，好的在前。还不知道分路时为空
    pub candidates: Arc<[Candidate]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnemyPick {
    pub cell: i64,
    pub champion: i64,
    pub lane: Option<Lane>,
    pub lane_from: Option<LaneFrom>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DraftView {
    pub status: Status,
    /// 国际服数据的版本
    pub patch: String,
    pub allies: Vec<SeatPicks>,
    /// 只有已亮出的
    pub enemies: Vec<EnemyPick>,
    /// 这些对手的克制数据没拿到，排名暂时没算上
    pub missing: Vec<i64>,
}

impl DraftView {
    pub fn me(&self) -> Option<&SeatPicks> {
        self.allies.iter().find(|s| s.me)
    }
}

pub(crate) struct Lineup {
    pub allies: Vec<Option<(Lane, LaneFrom)>>,
    pub enemies: Vec<Option<(Lane, LaneFrom)>>,
}

impl Lineup {
    pub fn new(draft: &Draft, forced: &HashMap<i64, Lane>, ranked: &Ranked) -> Self {
        let team = |members: &[crate::input::Member]| {
            let team: Vec<Sitter> = members
                .iter()
                .map(|m| Sitter { champion: m.champion, client: m.lane, user: forced.get(&m.cell).copied() })
                .collect();
            assign(&team, &ranked.rates)
        };
        Self { allies: team(&draft.allies), enemies: team(&draft.enemies) }
    }

    /// 对面已亮出的英雄与分路，我的对手排第一。
    pub fn foes(&self, draft: &Draft) -> Vec<(i64, Lane)> {
        let mine = draft.allies.iter().position(|m| m.me).and_then(|i| self.allies[i]).map(|l| l.0);
        let mut foes: Vec<_> = draft
            .enemies
            .iter()
            .zip(&self.enemies)
            .filter_map(|(m, lane)| Some((m.champion, (*lane)?.0)).filter(|f| f.0 > 0))
            .collect();
        foes.sort_by_key(|f| Some(f.1) != mine);
        foes
    }
}

/// 场次越少越往先验拉。
fn shrink(sample: Sample, prior: f64) -> f64 {
    let games = sample.games as f64;
    (sample.win_rate * games + prior * SMOOTHING) / (games + SMOOTHING)
}

pub(crate) fn compute(
    draft: &Draft,
    lineup: &Lineup,
    ranked: &Ranked,
    matchups: &HashMap<(i64, Lane), Arc<Matchups>>,
    cn: Option<&Tiers>,
) -> DraftView {
    let foes = lineup.foes(draft);
    let taken: Vec<i64> = draft
        .banned
        .iter()
        .copied()
        .chain(draft.allies.iter().filter(|m| m.locked).map(|m| m.champion))
        .chain(draft.enemies.iter().map(|m| m.champion))
        .filter(|&c| c > 0)
        .collect();

    let seat = |(member, lane): (&crate::input::Member, &Option<(Lane, LaneFrom)>)| {
        let mut seat = SeatPicks {
            cell: member.cell,
            me: member.me,
            lane: lane.map(|l| l.0),
            lane_from: lane.map(|l| l.1),
            champion: member.champion,
            opponent: None,
            score: None,
            matchup: None,
            candidates: Arc::new([]),
        };
        let Some(lane) = seat.lane else { return seat };
        seat.opponent = foes.iter().find(|f| f.1 == lane).map(|f| f.0);
        let table = &ranked.base[lane as usize];
        let versus = seat.opponent.and_then(|foe| matchups.get(&(foe, lane)));
        // 对手本身偏强时，没有样本的候选也该一起往下调
        let edge = seat.opponent.and_then(|foe| table.get(&foe)).map_or(0.0, |s| shrink(*s, 0.5) - 0.5);
        let rate = |champion: i64, base: Sample| {
            let prior = shrink(base, 0.5);
            let matchup = versus.and_then(|t| t.get(&champion)).copied();
            let expected = if versus.is_some() { prior - edge } else { prior };
            let score = matchup.map_or(expected, |m| shrink(m, expected));
            Candidate {
                champion,
                score,
                base,
                matchup,
                cn: cn.and_then(|t| t.get(&(champion, lane))).copied(),
                small: base.games < FEW_BASE || matchup.is_some_and(|m| m.games < FEW_MATCHUP),
                wanted_by: draft.allies.iter().find(|m| m.cell != member.cell && m.champion == champion).map(|m| m.cell),
            }
        };
        if let Some(mine) = table.get(&member.champion).map(|b| rate(member.champion, *b)) {
            (seat.score, seat.matchup) = (Some(mine.score), mine.matchup);
        }
        let mut list: Vec<Candidate> = table
            .iter()
            // 自己手上的留在列表里，方便和别的比
            .filter(|(champion, _)| **champion == member.champion || !taken.contains(champion))
            .map(|(champion, base)| rate(*champion, *base))
            .collect();
        list.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.champion.cmp(&b.champion)));
        seat.candidates = list.into();
        seat
    };

    DraftView {
        status: Status::Ready,
        patch: ranked.patch.clone(),
        allies: draft.allies.iter().zip(&lineup.allies).map(seat).collect(),
        enemies: draft
            .enemies
            .iter()
            .zip(&lineup.enemies)
            .filter(|(m, _)| m.champion > 0)
            .map(|(m, lane)| EnemyPick {
                cell: m.cell,
                champion: m.champion,
                lane: lane.map(|l| l.0),
                lane_from: lane.map(|l| l.1),
            })
            .collect(),
        missing: foes.iter().filter(|(c, lane)| !matchups.contains_key(&(*c, *lane))).map(|f| f.0).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{input::Member, opgg, opgg::tests::real, qq};

    fn member(cell: i64, lane: Option<Lane>, champion: i64, locked: bool) -> Member {
        Member { cell, lane, champion, locked, me: cell == 0, ..Default::default() }
    }

    fn draft(enemies: &[i64]) -> Draft {
        Draft {
            allies: Lane::ALL.iter().enumerate().map(|(i, l)| member(i as i64, Some(*l), 0, false)).collect(),
            enemies: enemies.iter().enumerate().map(|(i, c)| member(5 + i as i64, None, *c, *c > 0)).collect(),
            ..Default::default()
        }
    }

    fn view(draft: &Draft, matchups: &HashMap<(i64, Lane), Arc<Matchups>>) -> DraftView {
        let ranked = opgg::ranked(real!("opgg-ranked")).unwrap();
        let lineup = Lineup::new(draft, &HashMap::new(), &ranked);
        compute(draft, &lineup, &ranked, matchups, qq::tiers(real!("qq-tiers")).unwrap().as_ref())
    }

    fn aatrox() -> HashMap<(i64, Lane), Arc<Matchups>> {
        HashMap::from([((266, Lane::Top), Arc::new(opgg::counters(real!("opgg-counters-266-top")).unwrap()))])
    }

    #[test]
    fn every_ally_gets_a_full_list_for_their_own_lane() {
        let v = view(&draft(&[]), &HashMap::new());
        assert_eq!(v.allies.len(), 5);
        for seat in &v.allies {
            assert!(seat.candidates.len() >= 40, "{:?} 只有 {}", seat.lane, seat.candidates.len());
            assert!(seat.candidates.is_sorted_by(|a, b| a.score >= b.score));
            assert!(seat.candidates.iter().any(|c| c.cn.is_some()));
        }
    }

    #[test]
    fn revealing_the_opponent_reorders_only_that_lane() {
        let before = view(&draft(&[]), &aatrox());
        let after = view(&draft(&[266]), &aatrox());
        let order = |v: &DraftView, i: usize| v.allies[i].candidates.iter().map(|c| c.champion).collect::<Vec<_>>();
        assert_eq!(after.allies[0].opponent, Some(266));
        assert_ne!(order(&before, 0), order(&after, 0));
        assert_eq!(order(&before, 2), order(&after, 2));
        assert!(!order(&after, 0).contains(&266), "对面拿走的不能再推荐");
        assert!(after.missing.is_empty());
    }

    #[test]
    fn missing_counters_are_reported_and_do_not_shift_scores() {
        let v = view(&draft(&[266]), &HashMap::new());
        assert_eq!(v.missing, [266]);
        let plain = view(&draft(&[]), &HashMap::new());
        let of = |v: &DraftView| v.allies[0].candidates.iter().find(|c| c.champion == 86).unwrap().score;
        assert_eq!(of(&v), of(&plain));
    }

    #[test]
    fn a_tiny_miracle_sample_does_not_reach_the_top() {
        let mut table = (*aatrox()[&(266, Lane::Top)]).clone();
        table.insert(86, Sample { win_rate: 0.95, games: 20 });
        let v = view(&draft(&[266]), &HashMap::from([((266, Lane::Top), Arc::new(table))]));
        let garen = v.allies[0].candidates.iter().position(|c| c.champion == 86).unwrap();
        assert!(garen > 0 && v.allies[0].candidates[garen].small);
        assert!(v.allies[0].candidates[garen].score < 0.53);
    }

    #[test]
    fn banned_and_locked_leave_the_list_but_hovered_ones_are_marked() {
        let mut d = draft(&[]);
        d.banned = vec![122];
        d.allies[1].champion = 86;
        d.allies[2].champion = 54;
        d.allies[2].locked = true;
        let v = view(&d, &HashMap::new());
        let find = |c: i64| v.allies[0].candidates.iter().find(|x| x.champion == c);
        assert!(find(122).is_none() && find(54).is_none());
        assert_eq!(find(86).unwrap().wanted_by, Some(1));
    }

    #[test]
    fn my_own_pick_stays_for_comparison() {
        let mut d = draft(&[266]);
        d.allies[0].champion = 777;
        d.allies[0].locked = true;
        let v = view(&d, &aatrox());
        let me = v.me().unwrap();
        assert_eq!(me.matchup.unwrap().games, 3013);
        assert!(me.candidates.iter().any(|c| c.champion == 777) && me.score.is_some());
    }

    #[test]
    fn blind_pick_has_no_list_until_a_lane_is_known() {
        let mut d = draft(&[]);
        d.allies[0].lane = None;
        assert!(view(&d, &HashMap::new()).allies[0].candidates.is_empty());
        let ranked = opgg::ranked(real!("opgg-ranked")).unwrap();
        d.allies.truncate(1);
        let lineup = Lineup::new(&d, &HashMap::from([(0, Lane::Mid)]), &ranked);
        let v = compute(&d, &lineup, &ranked, &HashMap::new(), None);
        assert_eq!(v.allies[0].lane_from, Some(LaneFrom::User));
        assert!(!v.allies[0].candidates.is_empty());
    }

    /// 真实规模：每路几十个英雄，五个对手的克制表都到齐。
    #[test]
    fn full_recompute_is_fast() {
        let ranked = opgg::ranked(real!("opgg-ranked")).unwrap();
        let cn = qq::tiers(real!("qq-tiers")).unwrap();
        let d = draft(&[266, 64, 103, 222, 412]);
        let lineup = Lineup::new(&d, &HashMap::new(), &ranked);
        let tables: HashMap<_, _> = lineup
            .foes(&d)
            .into_iter()
            .map(|(foe, lane)| {
                let rows = ranked.base[lane as usize].iter().map(|(id, s)| (*id, Sample { games: s.games / 60, ..*s }));
                ((foe, lane), Arc::new(rows.collect::<Matchups>()))
            })
            .collect();
        assert_eq!(tables.len(), 5);
        let mut spent: Vec<_> = (0..400)
            .map(|_| {
                let start = std::time::Instant::now();
                let lineup = Lineup::new(&d, &HashMap::new(), &ranked);
                std::hint::black_box(compute(&d, &lineup, &ranked, &tables, cn.as_ref()));
                start.elapsed()
            })
            .collect();
        spent.sort();
        println!("整份重算：中位 {:?}，99% {:?}", spent[200], spent[396]);
        assert!(spent[200].as_millis() < 20, "调试构建也不该这么慢");
    }
}
