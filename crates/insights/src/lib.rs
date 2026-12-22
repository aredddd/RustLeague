//! 数据层：推荐选人、克制、出装符文、战绩、组队识别、海斗数据、备注、自动接受与再来一局。
//!
//! 用法见 docs/insights.md。所有请求都在自己的后台线程里，界面只管喂状态、收结果。
//! 本 crate 只读：套用符文、接受对局、再来一局都返回 `flow::Intent`，由界面交给状态机发出。

mod auto;
mod disk;
mod draft;
mod hall;
mod input;
mod lane;
mod loadout;
mod net;
mod notes;
mod opgg;
mod own;
mod players;
mod qq;
mod record;
mod region;
mod service;
mod web;

pub use auto::{ACCEPT_DELAY_MAX, Auto, AutoSettings};
pub use draft::{Candidate, DraftView, EnemyPick, FEW_BASE, FEW_MATCHUP, SeatPicks};
pub use hall::{HallBuild, HallMode, HallView};
pub use lane::{Lane, LaneFrom};
pub use loadout::{Choice, LoadoutQuery, LoadoutView, RUNE_PAGE, RuneIssue, Section};
pub use net::Fault;
pub use notes::{NOTE_MAX, Note};
pub use opgg::RuneSet;
pub use own::{HistoryQuery, PAGE, Who};
pub use players::{Brief, Favorite, Party, PlayerCard, PlayersView, Rank, RankLine, Source, Tally};
pub use qq::{Augment, CnRate, Pick, Rarity};
pub use record::{GameRecord, Outcome, PlayerRecord};
pub use region::Region;
pub use service::{Config, Endpoints, HistoryView, Insights, Link, Update};

/// 胜率总是和场次一起给，界面不要只画胜率。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    /// 0 到 1
    pub win_rate: f64,
    pub games: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// 现在不需要，或条件不够（例如还不知道分路）
    #[default]
    Idle,
    Loading,
    Ready,
    /// 有数据但没能更新或不完整，照常画，可以加个小标记
    Stale(Fault),
    /// 没有数据。会自己隔一会儿再试
    Failed(Fault),
}
