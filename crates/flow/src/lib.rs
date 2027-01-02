//! 纯逻辑层。规则只有一条：所有变化都从 [`Model::on_event`] 或 [`Model::act`] 进来，
//! 要做的事都以 [`Effect`] 返回。这里没有时钟、线程和网络，时间由调用方传入，方便测试。

pub mod champ;
pub mod deal;
pub mod goods;
pub mod model;
pub mod ops;
pub mod room;
pub mod runes;
pub mod tft;
pub mod ux;

pub use champ::{Board, Form, Seat, Stage, SwapKind};
pub use deal::{Deal, DealKind, Step};
pub use goods::{ClaimJob, Goods, Section};
pub use model::{Effect, Intent, Model, Phase, Toast, ToastKind, wanted};
pub use ops::{OpKey, OpState, Ops};
pub use room::Hall;
pub use runes::RuneDraft;
pub use tft::{TftLoadout, TftSlot};
pub use ux::{UxGuard, UxMode};

/// 单调时钟毫秒。与墙上时间分开，避免系统改时间影响倒计时。
pub type Millis = u64;
