//! 界面和数据层之间的连接点：持有最新的各份数据，管着自动接受与自动再来一局两个开关。
//! 和 `store` 分开：数据陆续到达时，不关心它的界面不用跟着重画。

use std::{collections::HashMap, path::Path, path::PathBuf, sync::Arc, time::Duration};

use flow::{Millis, champ::Seat};
use gpui::{Context, Entity, Task};
use insights::{
    Auto, AutoSettings, Config, DraftView, Endpoints, HallView, HistoryQuery, HistoryView, Insights, Lane, LoadoutQuery,
    LoadoutView, Note, PlayerCard, PlayersView, Region, SeatPicks, Update,
};
use lcu::{creds::Credentials, discover::ProcessSource};
use serde_json::{Value, json};

use crate::{diag, store::Store};

/// 自动接受前留给用户反悔的时间
const ACCEPT_DELAY: Millis = 3_000;

/// 连上或断开客户端时，引擎在自己的线程里调用
type Hook = Box<dyn Fn(Option<&Credentials>) + Send + Sync>;

/// 数据层与它的结果通道，以及给引擎用的凭据回调。
pub struct Feed {
    pub insights: Insights,
    pub updates: async_channel::Receiver<Update>,
    pub hook: Hook,
}

/// `dir` 是数据目录，空表示什么都不落盘；`mock` 是模拟后台的目录，给了就绝不访问外网。
pub fn feed(source: Arc<dyn ProcessSource>, dir: Option<PathBuf>, mock: Option<&Path>) -> Feed {
    let endpoints = match mock {
        None => Endpoints::default(),
        // 模拟后台还没开时指向一个连不上的本机端口
        Some(mock) => {
            Endpoints::mock(std::fs::read_to_string(mock.join("remote.url")).as_deref().unwrap_or("http://127.0.0.1:9").trim())
        }
    };
    let config =
        Config { cache: dir.as_ref().map(|d| d.join("insights")), notes: dir.as_ref().map(|d| d.join("notes.json")), endpoints };
    let (insights, updates) = Insights::spawn(config);
    let link = insights.link();
    let hook = Box::new(move |credentials: Option<&Credentials>| {
        // 在引擎线程里，可以读进程命令行
        let region = credentials.and_then(|_| lcu::discover::platform(&*source)).and_then(|p| Region::parse(&p));
        link.client(credentials, region);
    });
    Feed { insights, updates, hook }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Turns {
    pub draft: u32,
    pub loadout: u32,
    pub hall: u32,
    pub players: u32,
}

pub struct Insight {
    store: Entity<Store>,
    insights: Insights,
    pub draft: Arc<DraftView>,
    pub loadout: Arc<LoadoutView>,
    pub hall: Arc<HallView>,
    pub players: Arc<PlayersView>,
    pub history: Arc<HistoryView>,
    pub notes: Arc<HashMap<String, Note>>,
    /// 上一条备注没存上
    pub unsaved: bool,
    /// 每一类数据换过几次，界面据此只在用到的那类变了时重画
    pub turns: Turns,
    /// 正在看哪个队友，空表示自己
    pub focus: Option<i64>,
    asked: (Option<LoadoutQuery>, Option<i64>),
    pub auto: Auto,
    file: Option<PathBuf>,
    tick: Option<Task<()>>,
    /// 画出来的倒计时秒数，变了才重画
    counted: [Option<u64>; 2],
    _pump: Task<()>,
}

impl Insight {
    pub fn new(
        store: Entity<Store>,
        insights: Insights,
        updates: async_channel::Receiver<Update>,
        file: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&store, |this: &mut Self, store, cx| {
            let model = &store.read(cx).model;
            this.insights.observe(model);
            if model.board.is_none() && this.focus.is_some() {
                this.focus = None;
                cx.notify();
            }
            this.aim(cx);
            this.poll(cx);
        })
        .detach();
        let pump = cx.spawn(async move |this, cx| {
            while let Ok(first) = updates.recv().await {
                let mut batch = vec![first];
                while let Ok(more) = updates.try_recv() {
                    batch.push(more);
                }
                let done = this.update(cx, |this, cx| {
                    let quiet = batch.iter().all(|u| matches!(u, Update::Trace(_)));
                    batch.into_iter().for_each(|u| this.take(u));
                    if !quiet {
                        this.aim(cx);
                        cx.notify();
                    }
                });
                if done.is_err() {
                    break;
                }
            }
        });
        let settings = file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .map_or_else(|| settings(&Value::Null), |b| settings(&serde_json::from_slice(&b).unwrap_or_default()));
        Self {
            store,
            insights,
            draft: Arc::default(),
            loadout: Arc::default(),
            hall: Arc::default(),
            players: Arc::default(),
            history: Arc::default(),
            notes: Arc::default(),
            unsaved: false,
            turns: Turns::default(),
            focus: None,
            asked: (None, None),
            auto: Auto::new(settings),
            file,
            tick: None,
            counted: [None; 2],
            _pump: pump,
        }
    }

    fn take(&mut self, update: Update) {
        let turns = &mut self.turns;
        match update {
            Update::Draft(v) => (self.draft, turns.draft) = (v, turns.draft + 1),
            Update::Loadout(v) => (self.loadout, turns.loadout) = (v, turns.loadout + 1),
            Update::Hall(v) => (self.hall, turns.hall) = (v, turns.hall + 1),
            Update::Players(v) => (self.players, turns.players) = (v, turns.players + 1),
            Update::History(v) => self.history = v,
            Update::Notes(v) => (self.notes, self.unsaved) = (v, false),
            Update::NoteFailed => self.unsaved = true,
            Update::Trace(line) => diag::line(format_args!("数据：{line}")),
        }
    }

    // ------------------------------------------------------------ 看谁

    /// 正在看的座位，默认是自己。
    pub fn seat<'a>(&self, store: &'a Store) -> Option<&'a Seat> {
        let board = store.model.board.as_ref()?;
        self.focus.and_then(|cell| board.allies.iter().find(|s| s.cell == cell)).or(board.me())
    }

    pub fn picks(&self, cell: i64) -> Option<&SeatPicks> {
        self.draft.allies.iter().find(|s| s.cell == cell)
    }

    pub fn card(&self, cell: i64) -> Option<&PlayerCard> {
        self.players.allies.iter().find(|c| c.cell == Some(cell))
    }

    /// 点队友就看他的；再点一次，或点自己，回到自己。
    pub fn look(&mut self, cell: i64, cx: &mut Context<Self>) {
        let me = self.store.read(cx).model.board.as_ref().and_then(|b| b.me()).map(|m| m.cell);
        self.focus = (self.focus != Some(cell) && me != Some(cell)).then_some(cell);
        self.aim(cx);
        cx.notify();
    }

    /// 看别人时要指明他的英雄；看自己时数据层会自己跟着走。
    fn aim(&mut self, cx: &Context<Self>) {
        let seat = self.focus.and_then(|_| self.seat(self.store.read(cx))).filter(|s| s.champion > 0);
        let picks = seat.and_then(|s| self.picks(s.cell)).filter(|p| p.champion > 0);
        let loadout = picks.and_then(|p| Some(LoadoutQuery { champion: p.champion, lane: p.lane?, versus: p.opponent }));
        let hall = seat.filter(|_| self.hall.mode == Some(insights::HallMode::Kiwi)).map(|s| s.champion);
        if self.asked.0 != loadout {
            self.insights.loadout(loadout);
        }
        if self.asked.1 != hall {
            self.insights.hall(hall);
        }
        self.asked = (loadout, hall);
    }

    pub fn lane(&self, cell: i64, lane: Option<Lane>) {
        self.insights.lane(cell, lane);
    }

    pub fn open_history(&self, query: HistoryQuery) {
        self.insights.history(Some(query));
    }

    pub fn note(&mut self, puuid: &str, name: &str, text: &str) {
        self.unsaved = false;
        self.insights.note(puuid, name, text);
    }

    // ------------------------------------------------------------ 两个开关

    pub fn toggle(&mut self, which: Switch, cx: &mut Context<Self>) {
        let on = which.of(&mut self.auto.settings);
        *on = !*on;
        diag::line(format_args!("设置：{}{}", which.label(), if *on { "打开" } else { "关闭" }));
        if let Some(file) = &self.file {
            let _ = std::fs::write(file, saved(&self.auto.settings).to_string());
        }
        self.poll(cx);
        cx.notify();
    }

    /// 只取消这一次，开关不变。
    pub fn skip(&mut self, cx: &mut Context<Self>) {
        self.auto.skip();
        self.poll(cx);
        cx.notify();
    }

    /// 倒计时还剩几秒：接受、再来一局。
    pub fn counting(&self) -> [Option<u64>; 2] {
        self.counted
    }

    /// 到点就交给状态机，和用户点按钮走同一条路。没有等待中的事时不留定时器。
    fn poll(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let now = store.now();
        if let Some(intent) = self.auto.poll(&store.model, now) {
            diag::line(format_args!("自动：{}", if intent == flow::Intent::Accept { "接受对局" } else { "再来一局" }));
            let store = self.store.clone();
            cx.defer(move |cx| store.update(cx, |s, cx| s.act(intent, cx)));
        }
        let left = [self.auto.accept_in(now), self.auto.again_in(now)];
        let seconds = left.map(|l| l.map(|ms| ms.div_ceil(1000)));
        if seconds != self.counted {
            self.counted = seconds;
            cx.notify();
        }
        self.tick = left.iter().flatten().min().map(|&ms| {
            // 正好等到下一次换数字的时候
            let wait = Duration::from_millis(if ms % 1000 == 0 { ms.min(1000) } else { ms % 1000 }.max(10));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |this, cx| this.poll(cx));
            })
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Accept,
    Again,
}

impl Switch {
    pub const ALL: [Switch; 2] = [Switch::Accept, Switch::Again];

    pub fn label(self) -> &'static str {
        match self {
            Switch::Accept => "自动接受",
            Switch::Again => "自动再来一局",
        }
    }

    pub fn of(self, settings: &mut AutoSettings) -> &mut bool {
        match self {
            Switch::Accept => &mut settings.accept,
            Switch::Again => &mut settings.again,
        }
    }
}

/// 文件缺失、损坏或字段不对，一律按关处理。
fn settings(saved: &Value) -> AutoSettings {
    let on = |key: &str| saved[key].as_bool().unwrap_or(false);
    AutoSettings { accept: on("accept"), accept_delay: ACCEPT_DELAY, again: on("again"), ..Default::default() }
}

fn saved(settings: &AutoSettings) -> Value {
    json!({ "accept": settings.accept, "again": settings.again })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_stay_off_unless_clearly_saved_as_on() {
        for broken in [Value::Null, json!([]), json!({ "accept": "true", "again": 1 })] {
            let s = settings(&broken);
            assert!(!s.accept && !s.again);
        }
        let s = settings(&saved(&AutoSettings { accept: true, ..Default::default() }));
        assert!(s.accept && !s.again && s.accept_delay == ACCEPT_DELAY);
    }
}
