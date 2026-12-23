//! 把后台的选人会话整理成界面直接能画的“看板”。

use lcu::types::{Action, ChampSelectSession, SwapContract, TeamMember, Timer};

use crate::Millis;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// 亮出想玩的英雄
    Planning,
    MyBan,
    WaitBan,
    MyPick,
    WaitPick,
    /// 全部选完，调整符文皮肤
    Finalizing,
    Starting,
}

/// 选人的形态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// 从自己拥有的全部英雄里选（排位、匹配）
    Grid,
    /// 先从发到手的几张英雄卡片里选一张，剩下的进备战席（大乱斗、海克斯大乱斗）
    Cards,
    /// 后台直接给英雄，只能和备战席交换
    Bench,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SwapKind {
    Champion,
    Order,
    Position,
}

impl SwapKind {
    pub fn path(self) -> &'static str {
        match self {
            SwapKind::Champion => "champion-swaps",
            SwapKind::Order => "pick-order-swaps",
            SwapKind::Position => "position-swaps",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SwapKind::Champion => "换英雄",
            SwapKind::Order => "换楼层",
            SwapKind::Position => "换位置",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swap {
    pub kind: SwapKind,
    pub id: i64,
    pub state: SwapState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwapState {
    Available,
    Sent,
    Received,
    Busy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acting {
    Ban,
    Pick,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Seat {
    pub cell: i64,
    /// 从 1 开始的楼层
    pub floor: usize,
    pub me: bool,
    /// 没有分路的模式为空
    pub position: String,
    /// 空串表示名字被隐藏
    pub name: String,
    /// 已锁定、悬停或预选的英雄；0 表示还没有
    pub champion: i64,
    pub locked: bool,
    /// 当前显示的只是意向
    pub intent: bool,
    pub acting: Option<Acting>,
    /// 正在禁用时悬停的英雄
    pub ban_hover: i64,
    pub spells: [i64; 2],
    pub skin: i64,
    pub swaps: Vec<Swap>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    pub stage: Stage,
    pub form: Form,
    pub allies: Vec<Seat>,
    pub enemies: Vec<Seat>,
    pub ally_bans: Vec<i64>,
    pub enemy_bans: Vec<i64>,
    pub ban_slots: usize,
    /// 当前轮到我的动作
    pub my_action: Option<Action>,
    /// 点英雄时作用在哪个动作上：轮到我时是当前动作，否则是我之后的选择（预选）
    pub hover_target: Option<Action>,
}

impl Board {
    pub fn build(s: &ChampSelectSession) -> Self {
        let actions = || s.actions.iter().flatten();
        let mine = |a: &&Action| a.actor_cell_id == s.local_player_cell_id && !a.completed;
        let real = |a: &&Action| matches!(a.kind.as_str(), "ban" | "pick");
        let planning = s.timer.phase == "PLANNING";
        // 官方界面不看 isInProgress，而是把第一组没做完的当作当前组；没有任何动作标着进行中时照它的办法
        let current = s.actions.iter().find(|g| g.iter().any(|a| !a.completed));
        let waiting = s.timer.phase == "BAN_PICK" && !actions().any(|a| a.is_in_progress);
        let my_action = actions()
            .filter(real)
            // 预选阶段禁用那一组可能已经标成进行中，但这时点英雄是亮意向，不能写进禁用动作
            .find(|a| mine(a) && a.is_in_progress && !(planning && a.kind == "ban"))
            .or_else(|| current.filter(|_| waiting)?.iter().filter(real).find(mine))
            .cloned();
        let next_pick = actions().find(|a| mine(a) && a.kind == "pick").cloned();

        let has_picks = actions().any(|a| a.kind == "pick");
        let form = match () {
            _ if s.allow_subset_champion_picks => Form::Cards,
            _ if s.bench_enabled && !has_picks => Form::Bench,
            _ => Form::Grid,
        };
        let laned = form == Form::Grid && !s.is_custom_game;

        let stage = match s.timer.phase.as_str() {
            "PLANNING" => Stage::Planning,
            "FINALIZATION" => Stage::Finalizing,
            "GAME_STARTING" => Stage::Starting,
            _ => match my_action.as_ref().map(|a| a.kind.as_str()) {
                Some("ban") => Stage::MyBan,
                Some(_) => Stage::MyPick,
                None if actions().any(|a| a.is_in_progress && a.kind == "ban") => Stage::WaitBan,
                None => Stage::WaitPick,
            },
        };

        let seat = |(i, m): (usize, &TeamMember), ally: bool| {
            let acts = || actions().filter(|a| a.actor_cell_id == m.cell_id);
            let current = acts().filter(real).find(|a| a.is_in_progress && !a.completed && stage != Stage::Planning);
            let pick = acts().find(|a| a.kind == "pick");
            let hovering = pick.map_or(0, |a| a.champion_id);
            let committed = pick.is_some_and(|a| a.completed);
            // 自定义、大乱斗等没有选择动作的模式，后台直接给出英雄，视为已定。
            let locked = m.champion_id > 0 && (committed || pick.is_none());
            let champion = [m.champion_id, hovering, m.champion_pick_intent].into_iter().find(|&id| id > 0).unwrap_or(0);
            let me = ally && m.cell_id == s.local_player_cell_id;
            Seat {
                cell: m.cell_id,
                floor: i + 1,
                me,
                position: if laned { m.assigned_position.to_ascii_uppercase() } else { String::new() },
                name: visible_name(m),
                champion,
                locked,
                intent: champion > 0 && !locked,
                acting: current.map(|a| if a.kind == "ban" { Acting::Ban } else { Acting::Pick }),
                ban_hover: current.filter(|a| a.kind == "ban").map_or(0, |a| a.champion_id),
                spells: [m.spell1_id, m.spell2_id].map(valid_spell),
                skin: m.selected_skin_id,
                swaps: if ally && !me { swaps_with(s, m.cell_id) } else { Vec::new() },
            }
        };

        let bans = |ally: bool, listed: &[i64]| -> Vec<i64> {
            // `bans` 在部分模式里要到阶段结束才填，动作列表更及时；-1 表示空禁。
            let from_actions: Vec<i64> = actions()
                .filter(|a| a.kind == "ban" && a.completed && a.is_ally_action == ally && a.champion_id != 0)
                .map(|a| a.champion_id)
                .collect();
            if from_actions.len() >= listed.len() { from_actions } else { listed.to_vec() }
        };

        let ban_actions = actions().filter(|a| a.kind == "ban" && a.actor_cell_id >= 0).count();
        Self {
            stage,
            form,
            allies: s.my_team.iter().enumerate().map(|m| seat(m, true)).collect(),
            enemies: s.their_team.iter().enumerate().map(|m| seat(m, false)).collect(),
            ally_bans: bans(true, &s.bans.my_team_bans),
            enemy_bans: bans(false, &s.bans.their_team_bans),
            ban_slots: (ban_actions.max(s.bans.num_bans.max(0) as usize)).div_ceil(2),
            hover_target: my_action.clone().or(next_pick),
            my_action,
        }
    }

    /// 正轮到我禁用。
    pub fn banning(&self) -> bool {
        self.my_action.as_ref().is_some_and(|a| a.kind == "ban")
    }

    pub fn me(&self) -> Option<&Seat> {
        self.allies.iter().find(|s| s.me)
    }

    /// 已被禁用或被人锁定，不能再选。
    pub fn taken(&self, champion: i64) -> bool {
        self.ally_bans.contains(&champion)
            || self.enemy_bans.contains(&champion)
            || self.allies.iter().chain(&self.enemies).any(|s| s.locked && s.champion == champion)
    }

    /// 队友亮出的英雄：禁用时要提醒，避免误禁。
    pub fn wanted_by_ally(&self, champion: i64) -> bool {
        self.allies.iter().any(|s| !s.me && s.champion == champion)
    }
}

fn visible_name(m: &TeamMember) -> String {
    if m.name_visibility_type == "HIDDEN" {
        return String::new();
    }
    if m.game_name.is_empty() { m.player_alias.clone() } else { m.game_name.clone() }
}

/// 未知技能有时是 0 或一个巨大的无符号数。
fn valid_spell(id: i64) -> i64 {
    if (1..10_000).contains(&id) { id } else { 0 }
}

fn swaps_with(s: &ChampSelectSession, cell: i64) -> Vec<Swap> {
    let pick = |kind, list: &[SwapContract]| {
        list.iter().find(|c| c.cell_id == cell).and_then(|c| {
            let state = match c.state.as_str() {
                "AVAILABLE" => SwapState::Available,
                "SENT" => SwapState::Sent,
                "RECEIVED" => SwapState::Received,
                "BUSY" => SwapState::Busy,
                _ => return None,
            };
            Some(Swap { kind, id: c.id, state })
        })
    };
    [pick(SwapKind::Champion, &s.trades), pick(SwapKind::Order, &s.pick_order_swaps), pick(SwapKind::Position, &s.position_swaps)]
        .into_iter()
        .flatten()
        .collect()
}

/// 倒计时换算成本机单调时钟上的截止时刻。
/// `epoch_ms` 是收到数据时的墙上时间，用来扣掉数据在途的时间；两边时钟差得离谱时不修正。
pub fn deadline(timer: &Timer, epoch_ms: f64, now: Millis) -> Option<Millis> {
    if timer.is_infinite {
        return None;
    }
    let lag = epoch_ms - timer.internal_now_in_epoch_ms;
    let lag = if (0.0..=timer.total_time_in_phase.max(0.0)).contains(&lag) { lag } else { 0.0 };
    Some(now + (timer.adjusted_time_left_in_phase - lag).max(0.0) as Millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(id: i64, cell: i64, kind: &str, champion: i64, completed: bool, now: bool) -> Action {
        Action {
            id,
            actor_cell_id: cell,
            champion_id: champion,
            completed,
            is_ally_action: cell < 5,
            is_in_progress: now,
            kind: kind.into(),
            ..Default::default()
        }
    }

    fn session(phase: &str, actions: Vec<Vec<Action>>) -> ChampSelectSession {
        let member = |cell_id| TeamMember { cell_id, assigned_position: "top".into(), ..Default::default() };
        ChampSelectSession {
            local_player_cell_id: 1,
            my_team: (0..5).map(member).collect(),
            their_team: (5..10).map(member).collect(),
            timer: Timer { phase: phase.into(), ..Default::default() },
            actions,
            ..Default::default()
        }
    }

    #[test]
    fn planning_targets_my_future_pick() {
        let b = Board::build(&session(
            "PLANNING",
            vec![vec![action(1, 1, "ban", 0, false, false)], vec![action(9, 1, "pick", 0, false, false)]],
        ));
        assert_eq!(b.stage, Stage::Planning);
        assert_eq!(b.hover_target.unwrap().id, 9);
        assert!(b.my_action.is_none());
    }

    #[test]
    fn my_ban_then_my_pick() {
        let b = Board::build(&session(
            "BAN_PICK",
            vec![vec![action(1, 1, "ban", 33, false, true)], vec![action(9, 1, "pick", 0, false, false)]],
        ));
        assert_eq!((b.stage, b.my_action.as_ref().unwrap().id), (Stage::MyBan, 1));
        assert_eq!(b.me().unwrap().ban_hover, 33);
        let b = Board::build(&session(
            "BAN_PICK",
            vec![vec![action(1, 1, "ban", 33, true, false)], vec![action(9, 1, "pick", 0, false, true)]],
        ));
        assert_eq!(b.stage, Stage::MyPick);
        assert_eq!(b.ally_bans, [33]);
        assert!(b.taken(33));
    }

    /// 预选阶段后台已经把禁用组标成进行中：点英雄只能是亮意向，不能发到禁用动作上。
    #[test]
    fn planning_never_touches_the_ban_even_when_it_is_marked_in_progress() {
        let b = Board::build(&session(
            "PLANNING",
            vec![vec![action(1, 1, "ban", 0, false, true)], vec![action(9, 1, "pick", 0, false, false)]],
        ));
        assert!(b.my_action.is_none() && !b.banning());
        assert_eq!(b.hover_target.unwrap().id, 9);
    }

    #[test]
    fn my_turn_is_found_without_the_in_progress_mark() {
        let groups = |marked: bool| {
            vec![
                vec![action(1, 0, "ban", 5, true, false), action(2, 1, "ban", 0, false, false)],
                vec![action(9, 1, "pick", 0, false, marked)],
            ]
        };
        let b = Board::build(&session("BAN_PICK", groups(false)));
        assert_eq!((b.stage, b.my_action.unwrap().id), (Stage::MyBan, 2));
        // 有动作标着进行中时，以标记为准
        assert_eq!(Board::build(&session("BAN_PICK", groups(true))).my_action.unwrap().id, 9);
    }

    #[test]
    fn positions_only_where_lanes_exist() {
        let s = session("BAN_PICK", vec![vec![action(9, 1, "pick", 0, false, true)]]);
        assert_eq!(Board::build(&s).allies[0].position, "TOP");
        for (cards, custom) in [(true, false), (false, true)] {
            let s = ChampSelectSession { allow_subset_champion_picks: cards, is_custom_game: custom, ..s.clone() };
            assert!(Board::build(&s).allies.iter().all(|a| a.position.is_empty()));
        }
    }

    #[test]
    fn after_locking_i_have_no_action() {
        let mut s = session("BAN_PICK", vec![vec![action(9, 1, "pick", 7, true, false), action(10, 2, "pick", 0, false, true)]]);
        s.my_team[1].champion_id = 7;
        let b = Board::build(&s);
        assert_eq!(b.stage, Stage::WaitPick);
        assert!(b.hover_target.is_none() && b.me().unwrap().locked);
        assert!(b.taken(7));
    }

    #[test]
    fn reveal_action_is_not_mine_even_with_minus_one_cell() {
        let mut s = session("BAN_PICK", vec![vec![action(100, -1, "ten_bans_reveal", 0, false, true)]]);
        s.local_player_cell_id = -1;
        assert!(Board::build(&s).my_action.is_none());
    }

    #[test]
    fn swap_shows_only_actionable_states() {
        let mut s = session("BAN_PICK", vec![]);
        s.pick_order_swaps = vec![
            SwapContract { id: 5, cell_id: 2, state: "AVAILABLE".into() },
            SwapContract { id: 6, cell_id: 3, state: "INVALID".into() },
        ];
        let b = Board::build(&s);
        assert_eq!(b.allies[2].swaps, [Swap { kind: SwapKind::Order, id: 5, state: SwapState::Available }]);
        assert!(b.allies[3].swaps.is_empty());
    }

    #[test]
    fn hidden_names_stay_hidden() {
        let mut s = session("PLANNING", vec![]);
        s.my_team[0].game_name = "不该显示".into();
        s.my_team[0].name_visibility_type = "HIDDEN".into();
        assert_eq!(Board::build(&s).allies[0].name, "");
    }

    #[test]
    fn deadline_corrects_small_lag_only() {
        let t = Timer {
            adjusted_time_left_in_phase: 30_000.0,
            internal_now_in_epoch_ms: 1_000_000.0,
            total_time_in_phase: 30_000.0,
            ..Default::default()
        };
        assert_eq!(deadline(&t, 1_002_000.0, 500), Some(28_500));
        assert_eq!(deadline(&t, 9_000_000.0, 500), Some(30_500), "时钟差太大时不修正");
        assert_eq!(deadline(&t, 900_000.0, 500), Some(30_500));
        assert_eq!(deadline(&Timer { is_infinite: true, ..t }, 0.0, 0), None);
    }
}
