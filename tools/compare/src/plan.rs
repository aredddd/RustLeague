//! 测什么、按什么顺序测。

/// 两边。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    Official,
    Ours,
}

impl Side {
    pub fn label(self) -> &'static str {
        match self {
            Side::Official => "官方",
            Side::Ours => "RustLeague",
        }
    }

    /// 进程名（不分大小写，不带 .exe）是不是这一边的界面进程。
    pub fn owns(self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        match self {
            Side::Official => name.starts_with("leagueclientux"),
            Side::Ours => name.starts_with("rustleague"),
        }
    }
}

/// 客户端后台，两边都要它，单独列。
pub fn backend(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), "leagueclient")
}

/// 正式对局的进程。它在的时候一律不测。
pub fn in_game(name: &str) -> bool {
    name.eq_ignore_ascii_case("League of Legends")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action {
    Idle,
    Tabs,
    Modes,
    Friends,
    Grid,
}

impl Action {
    pub const ALL: [Action; 5] = [Action::Idle, Action::Tabs, Action::Modes, Action::Friends, Action::Grid];

    pub fn label(self) -> &'static str {
        match self {
            Action::Idle => "大厅静止",
            Action::Tabs => "切页",
            Action::Modes => "换模式",
            Action::Friends => "滚动好友",
            Action::Grid => "滚动英雄",
        }
    }

    /// 屏幕上的一句提示。
    pub fn cue(self) -> &'static str {
        match self {
            Action::Idle => "手离开鼠标",
            Action::Tabs => "战绩、战利品、商城，每秒点一下",
            Action::Modes => "换模式页里，每秒点一个模式",
            Action::Friends => "好友列表来回滚",
            Action::Grid => "英雄格子来回滚",
        }
    }

    pub fn seconds(self) -> u64 {
        match self {
            Action::Idle => 8,
            Action::Tabs | Action::Modes | Action::Friends => 6,
            Action::Grid => 8,
        }
    }

    /// 点一下才变一次的动作，只看每次点击之后那一小段。
    pub fn clicks(self) -> bool {
        matches!(self, Action::Tabs | Action::Modes)
    }
}

/// 一次连续的测量，中途不换客户端。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    pub round: usize,
    pub side: Side,
    /// 接着上一段的同一边测，人还在自定义房间里，先测滚动英雄，少进一次房间
    pub grid_first: bool,
}

pub fn blocks() -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    for (i, sides) in ROUNDS.iter().enumerate() {
        for side in *sides {
            let grid_first = out.last().is_some_and(|b| b.side == side && !b.grid_first);
            out.push(Block { round: i + 1, side, grid_first });
        }
    }
    out
}

/// 三轮，先后交换。中间相邻的同一边不用切换。
pub const ROUNDS: [[Side; 2]; 3] = [[Side::Official, Side::Ours], [Side::Ours, Side::Official], [Side::Official, Side::Ours]];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_names_go_to_the_right_side() {
        for name in ["LeagueClientUx", "LeagueClientUxRender", "leagueclientuxrender"] {
            assert!(Side::Official.owns(name) && !Side::Ours.owns(name) && !backend(name));
        }
        assert!(Side::Ours.owns("RustLeague-0.5.0"));
        assert!(backend("LeagueClient") && !Side::Official.owns("LeagueClient"));
        assert!(in_game("League of Legends") && !in_game("LeagueClient"));
    }

    #[test]
    fn each_side_goes_first_and_is_measured_three_times() {
        for side in [Side::Official, Side::Ours] {
            assert_eq!(ROUNDS.iter().flatten().filter(|s| **s == side).count(), 3);
            assert!(ROUNDS.iter().any(|r| r[0] == side));
        }
    }

    #[test]
    fn staying_on_one_side_starts_in_the_room() {
        let first: Vec<bool> = blocks().iter().map(|b| b.grid_first).collect();
        assert_eq!(first, [false, false, true, false, true, false]);
    }
}
