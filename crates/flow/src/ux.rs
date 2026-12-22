//! 官方界面看管。
//!
//! 客户端后台自己会在找到对局、进入选人、选人倒计时将尽、对局结束这几个时刻把官方界面拉起来或提到前台，
//! 这是它的正常行为，拦不住。所以这里的原则是不和它对抗：
//!
//! - 只有在大厅里（没有排队、没有对局）才关官方界面。选人末尾关掉它会被当成秒退，绝不能做；
//! - 就位确认、选人、结算期间，它每冒出来一回最多替用户收起一次，再出来就随它去，并在界面上说明；
//! - 回到大厅后关一次；又回来就隔一段时间再试一次；还回来就停手，直到用户自己点。

use crate::Millis;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UxMode {
    /// 还没接管（刚连上，等首批数据到齐）。
    Pending,
    /// 本程序接管。
    Ours,
    /// 用户切回了官方界面，不去动它。
    Official,
    /// 在大厅里关了两次都又回来，已停手，两边并存。
    GaveUp,
}

/// 当前处在哪一段。决定能不能动官方界面、怎么动。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zone {
    /// 还没读到阶段，或是不认识的阶段：什么都不做。
    #[default]
    Unknown,
    /// 大厅：可以关。
    Calm,
    /// 排队、就位确认、选人、结算：不能关，每段最多收起一次。带的数字区分是第几段。
    Busy(u32),
    /// 选人末尾到游戏里：完全不碰。
    HandsOff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UxAct {
    Kill,
    Minimize,
}

/// 官方界面进程与窗口的现状。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub running: bool,
    /// 窗口是否正显示在桌面上；看不出来时是 `None`，按显示处理。
    pub visible: Option<bool>,
}

impl Seen {
    fn on_screen(self) -> bool {
        self.running && self.visible != Some(false)
    }
}

/// 进大厅或看到它回来后先等一会儿：后台可能正在启动它，立刻关容易反复。
const SETTLE: Millis = 3_000;
/// 同一次回到大厅，第二次关之前至少隔这么久。
const BACKOFF: Millis = 30_000;
/// 窗口露面后等这么久再收，避开它还没画完的那一下。
const SHOWN: Millis = 600;
/// 收起后这么久还在，就算它不肯走。
const STUBBORN: Millis = 3_000;
const TRIES: usize = 2;

#[derive(Debug)]
pub struct UxGuard {
    pub mode: UxMode,
    /// 只收起、不关闭：多占内存，换来进选人时后台不用重新启动它。
    pub keep: bool,
    /// 这一段里已经收过一次又出来了，不再动它。界面据此说明。
    pub yielded: bool,
    zone: Zone,
    zone_since: Millis,
    seen: Seen,
    running_since: Millis,
    shown_since: Millis,
    /// 这次回到大厅以来已经动手的时刻
    tries: Vec<Millis>,
    /// 当前忙碌段里收起的时刻
    tucked: Option<Millis>,
}

impl Default for UxGuard {
    fn default() -> Self {
        Self {
            mode: UxMode::Pending,
            keep: false,
            yielded: false,
            zone: Zone::Unknown,
            zone_since: 0,
            seen: Seen::default(),
            running_since: 0,
            shown_since: 0,
            tries: vec![],
            tucked: None,
        }
    }
}

impl UxGuard {
    /// 每次探测、阶段变化和定时器都调用；返回现在该做的事。
    pub fn observe(&mut self, seen: Seen, zone: Zone, now: Millis) -> Option<UxAct> {
        if seen.running && !self.seen.running {
            self.running_since = now;
        }
        if seen.on_screen() && !self.seen.on_screen() {
            self.shown_since = now;
        }
        self.seen = seen;
        if zone != self.zone {
            if zone != Zone::Calm && zone != Zone::Unknown {
                // 后台每局都会重新拉起它，所以每经过一局重新计数
                self.tries.clear();
            }
            if zone != Zone::HandsOff {
                self.tucked = None;
                self.yielded = false;
            }
            self.zone = zone;
            self.zone_since = now;
        }
        if self.mode != UxMode::Ours || !seen.running {
            return None;
        }
        match zone {
            Zone::Unknown | Zone::HandsOff => None,
            Zone::Calm => self.calm(now),
            Zone::Busy(_) => self.busy(now),
        }
    }

    fn calm(&mut self, now: Millis) -> Option<UxAct> {
        if self.keep && !self.seen.on_screen() {
            return None;
        }
        if now < self.calm_at() {
            return None;
        }
        if self.tries.len() >= TRIES {
            self.mode = UxMode::GaveUp;
            return None;
        }
        self.tries.push(now);
        Some(if self.keep { UxAct::Minimize } else { UxAct::Kill })
    }

    fn calm_at(&self) -> Millis {
        let since = if self.keep { self.shown_since } else { self.running_since };
        let settled = since.max(self.zone_since) + SETTLE;
        match self.tries.last() {
            // 两次之间拉开距离；最后一次之后也用同样的时间判断它是不是真的不肯走
            Some(last) => settled.max(last + BACKOFF),
            None => settled,
        }
    }

    fn busy(&mut self, now: Millis) -> Option<UxAct> {
        if !self.seen.on_screen() || self.yielded || now < self.busy_at() {
            return None;
        }
        if self.tucked.is_some() {
            self.yielded = true;
            return None;
        }
        self.tucked = Some(now);
        Some(UxAct::Minimize)
    }

    fn busy_at(&self) -> Millis {
        match self.tucked {
            // 收起后又重新露面，立刻认输；一直没收下去则多等一会儿
            Some(at) if self.shown_since > at => self.shown_since,
            Some(at) => at + STUBBORN,
            None => self.shown_since.max(self.zone_since) + SHOWN,
        }
    }

    /// 刚连上并登录完成时自动接管。
    pub fn begin(&mut self) {
        if self.mode == UxMode::Pending {
            self.mode = UxMode::Ours;
        }
    }

    /// 用户明确要求接管：清掉历史，在大厅里立刻动手。
    pub fn take_over(&mut self) {
        self.mode = UxMode::Ours;
        self.tries.clear();
        self.tucked = None;
        self.yielded = false;
        self.zone_since = 0;
        self.running_since = 0;
        self.shown_since = 0;
    }

    pub fn hand_back(&mut self) {
        self.mode = UxMode::Official;
        self.yielded = false;
    }

    /// 和后台断开。连的还是同一个客户端时，动手次数要接着算，否则断线重连就成了无限对抗。
    pub fn offline(&mut self) {
        if self.mode == UxMode::Ours {
            self.mode = UxMode::Pending;
        }
        self.zone = Zone::Unknown;
        self.yielded = false;
    }

    /// 客户端整个退出了，下次是全新的开始。
    pub fn restart(&mut self) {
        if self.mode != UxMode::Official {
            *self = Self { keep: self.keep, ..Self::default() };
        }
    }

    pub fn in_calm(&self) -> bool {
        self.zone == Zone::Calm
    }

    /// 该不该把本程序的窗口提到前台：用户在用官方界面，或两边并存时，不能抢焦点。
    pub fn may_steal_focus(&self) -> bool {
        matches!(self.mode, UxMode::Pending | UxMode::Ours) && !self.yielded
    }

    /// 下一次需要重新判断的时间，供调用方设定时器。
    pub fn next_check(&self, now: Millis) -> Option<Millis> {
        if self.mode != UxMode::Ours || !self.seen.running {
            return None;
        }
        let at = match self.zone {
            Zone::Unknown | Zone::HandsOff => return None,
            Zone::Calm if self.keep && !self.seen.on_screen() => return None,
            Zone::Calm => self.calm_at(),
            Zone::Busy(_) if self.yielded || !self.seen.on_screen() => return None,
            Zone::Busy(_) => self.busy_at(),
        };
        Some(at.max(now + 50))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GONE: Seen = Seen { running: false, visible: Some(false) };
    const HIDDEN: Seen = Seen { running: true, visible: Some(false) };
    const SHOWN: Seen = Seen { running: true, visible: Some(true) };

    fn ours() -> UxGuard {
        UxGuard { mode: UxMode::Ours, ..Default::default() }
    }

    /// 每 100 毫秒看一次，收集动作。
    fn watch(g: &mut UxGuard, seen: Seen, zone: Zone, from: Millis, to: Millis) -> Vec<(Millis, UxAct)> {
        (from..to).step_by(100).filter_map(|t| g.observe(seen, zone, t).map(|a| (t, a))).collect()
    }

    #[test]
    fn does_nothing_before_takeover_or_before_phase_is_known() {
        assert!(watch(&mut UxGuard::default(), SHOWN, Zone::Calm, 0, 60_000).is_empty());
        assert!(watch(&mut ours(), SHOWN, Zone::Unknown, 0, 60_000).is_empty());
    }

    #[test]
    fn closes_once_in_lobby_after_settling() {
        let mut g = ours();
        assert_eq!(watch(&mut g, SHOWN, Zone::Calm, 1_000, 5_000), [(4_000, UxAct::Kill)]);
        assert!(watch(&mut g, GONE, Zone::Calm, 5_000, 90_000).is_empty());
    }

    #[test]
    fn never_kills_outside_lobby() {
        for zone in [Zone::Busy(1), Zone::HandsOff, Zone::Unknown] {
            for seen in [SHOWN, HIDDEN, Seen { running: true, visible: None }] {
                assert!(watch(&mut ours(), seen, zone, 0, 200_000).iter().all(|(_, a)| *a != UxAct::Kill));
            }
        }
        assert!(watch(&mut ours(), SHOWN, Zone::HandsOff, 0, 200_000).is_empty(), "选人末尾连收起都不做");
    }

    #[test]
    fn tucks_away_once_per_stretch_then_yields() {
        let mut g = ours();
        assert_eq!(watch(&mut g, SHOWN, Zone::Busy(1), 0, 1_000), [(600, UxAct::Minimize)]);
        assert!(watch(&mut g, HIDDEN, Zone::Busy(1), 1_000, 3_000).is_empty());
        assert!(watch(&mut g, SHOWN, Zone::Busy(1), 3_000, 100_000).is_empty());
        assert!(g.yielded && !g.may_steal_focus());
        // 下一段（例如就位确认之后的选人）可以再收一次
        assert_eq!(watch(&mut g, SHOWN, Zone::Busy(2), 100_000, 101_000), [(100_600, UxAct::Minimize)]);
    }

    #[test]
    fn yields_when_minimize_has_no_effect() {
        let mut g = ours();
        assert_eq!(watch(&mut g, SHOWN, Zone::Busy(1), 0, 60_000).len(), 1);
        assert!(g.yielded);
    }

    #[test]
    fn lobby_rebounds_back_off_then_stop() {
        let mut g = ours();
        let (mut acts, mut t) = (vec![], 0);
        // 每次关掉半秒后就回来
        while t < 600_000 {
            if let Some(a) = g.observe(SHOWN, Zone::Calm, t) {
                acts.push((t, a));
                g.observe(GONE, Zone::Calm, t + 50);
            }
            t += 500;
        }
        assert_eq!(acts.len(), 2);
        assert!(acts[1].0 - acts[0].0 >= BACKOFF);
        assert_eq!(g.mode, UxMode::GaveUp);
        // 停手后，过再多局也不会自己重新开始
        assert!(watch(&mut g, SHOWN, Zone::Busy(3), 600_000, 700_000).is_empty());
        assert!(watch(&mut g, SHOWN, Zone::Calm, 700_000, 800_000).is_empty());
    }

    #[test]
    fn each_game_allows_one_more_close() {
        let mut g = ours();
        let mut t = 0;
        for n in 0..10 {
            assert_eq!(watch(&mut g, SHOWN, Zone::Calm, t, t + 5_000).len(), 1, "第 {n} 局");
            watch(&mut g, GONE, Zone::Calm, t + 5_000, t + 6_000);
            watch(&mut g, SHOWN, Zone::HandsOff, t + 6_000, t + 9_000);
            t += 9_000;
        }
        assert_eq!(g.mode, UxMode::Ours);
    }

    #[test]
    fn reconnecting_does_not_reset_the_count() {
        let mut g = ours();
        let mut kills = 0;
        for n in 0..20 {
            let t = n * 20_000;
            kills += watch(&mut g, SHOWN, Zone::Calm, t, t + 15_000).len();
            g.offline();
            g.begin();
        }
        assert_eq!((kills, g.mode), (2, UxMode::GaveUp));
        g.restart();
        assert_eq!(g.mode, UxMode::Pending, "客户端重启后重新开始");
    }

    #[test]
    fn keep_mode_only_minimizes() {
        let mut g = UxGuard { keep: true, ..ours() };
        assert_eq!(watch(&mut g, SHOWN, Zone::Calm, 0, 4_000), [(3_000, UxAct::Minimize)]);
        assert!(watch(&mut g, HIDDEN, Zone::Calm, 4_000, 100_000).is_empty());
        assert_eq!(g.next_check(100_000), None, "收起后不再需要定时器");
    }

    #[test]
    fn leaves_official_ui_alone_after_hand_back() {
        let mut g = ours();
        g.hand_back();
        for zone in [Zone::Calm, Zone::Busy(1)] {
            assert!(watch(&mut g, SHOWN, zone, 0, 99_000).is_empty());
        }
        assert!(!g.may_steal_focus());
        g.observe(SHOWN, Zone::Calm, 99_000);
        g.take_over();
        assert_eq!(g.observe(SHOWN, Zone::Calm, 100_000), Some(UxAct::Kill), "用户点了就立即关");
    }

    #[test]
    fn asking_to_close_mid_select_only_minimizes() {
        let mut g = ours();
        g.hand_back();
        g.observe(SHOWN, Zone::Busy(4), 50_000);
        g.take_over();
        assert_eq!(g.observe(SHOWN, Zone::Busy(4), 50_100), Some(UxAct::Minimize));
    }
}
