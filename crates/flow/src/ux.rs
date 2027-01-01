//! 官方界面看管。
//!
//! 客户端后台自己会在找到对局、进入选人、选人倒计时将尽、对局结束这几个时刻把官方界面拉起来或提到前台，
//! 这是它的正常行为，拦不住。所以这里的原则是不和它对抗：
//!
//! - 只有在大厅里（没有排队、没有对局）才关官方界面。选人末尾关掉它会被当成秒退，绝不能做；
//! - 就位确认、选人、结算期间只收起、不关闭。后台一局里会让它露面好几次（例如轮到自己选英雄时），
//!   每次露面收一次；收不下去，或短时间内反复弹，就随它去，并在界面上说明；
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
    /// 排队、就位确认、选人、结算：不能关，只能收起。带的数字区分是第几段。
    Busy(u32),
    /// 游戏进行中（`InProgress`）：游戏本体独立运行，稳定后关一次官方界面释放内存（每局最多一次，不碰游戏本体）。
    InGame,
    /// 选人末尾、拉起游戏（`GameStart`）、断线重连：完全不碰。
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
/// 进入对局进行中（InProgress）后多等一会儿，确保游戏本体完全稳定后再关一次原生界面释放内存。
const IN_GAME_SETTLE: Millis = 8_000;
/// 同一次回到大厅，第二次关之前至少隔这么久。
const BACKOFF: Millis = 30_000;
/// 窗口露面后等这么久再收，避开它还没画完的那一下。
const SHOWN: Millis = 300;
/// 收到后台主动推送“显示官方界面”（例如匹配到人、轮到禁选）时，尽快收起减少抢占。
const FAST: Millis = 80;
/// 收起后这么久还在，就算它不肯走。
const STUBBORN: Millis = 3_000;
const TRIES: usize = 2;
/// 收过一次又露面时不用再等它画完
const AGAIN: Millis = 120;
/// 一段里最多收这么多次（覆盖完整 BP 禁用/多轮选人/交换/最后调整，防止提前让出）
const TUCKS: usize = 24;
/// 这么短的时间里连续三次“无明确 BP 节点触发的自发反弹”，说明是在来回抢，停手
const FLURRY: Millis = 6_000;

#[derive(Debug)]
pub struct UxGuard {
    pub mode: UxMode,
    /// 只收起、不关闭：多占内存，换来进选人时后台不用重新启动它。
    pub keep: bool,
    /// 后台拒绝关闭官方界面（常见于部分外服环境）时，自动降级为只收起。
    auto_keep: bool,
    /// 这一段里收不住它，不再动它。界面据此说明。
    pub yielded: bool,
    zone: Zone,
    zone_since: Millis,
    seen: Seen,
    running_since: Millis,
    shown_since: Millis,
    /// 收到后台要求官方界面露面的时刻，用于更快收起
    nudged_at: Option<Millis>,
    /// 这次回到大厅以来已经动手的时刻
    tries: Vec<Millis>,
    /// 本局 InGame 是否已经尝试过一次关闭官方界面（每局最多一次，不重试也不触发 GaveUp）
    in_game_killed: bool,
    /// 当前忙碌段里每次收起的时刻与是否由明确 BP/后台通知触发（后者不计入自发反弹 flurry）
    tucks: Vec<(Millis, bool)>,
    /// 连续几次收了没反应
    stuck: usize,
}

impl Default for UxGuard {
    fn default() -> Self {
        Self {
            mode: UxMode::Pending,
            keep: false,
            auto_keep: false,
            yielded: false,
            zone: Zone::Unknown,
            zone_since: 0,
            seen: Seen::default(),
            running_since: 0,
            shown_since: 0,
            nudged_at: None,
            tries: vec![],
            in_game_killed: false,
            tucks: vec![],
            stuck: 0,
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
            let was_calm = self.zone == Zone::Calm;
            if zone != Zone::Calm && zone != Zone::Unknown {
                // 后台每局都会重新拉起它，所以每经过一局重新计数
                self.tries.clear();
            }
            if zone != Zone::InGame {
                self.in_game_killed = false;
            }
            if !matches!(zone, Zone::HandsOff | Zone::InGame) {
                let recent_nudge = self.nudged_at.filter(|&at| was_calm && now < at + STUBBORN);
                self.forget_tucks();
                self.nudged_at = recent_nudge;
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
            Zone::InGame => self.in_game(now),
            Zone::Busy(_) => self.busy(now),
        }
    }

    fn keeping(&self) -> bool {
        self.keep || self.auto_keep
    }

    fn calm(&mut self, now: Millis) -> Option<UxAct> {
        let keep = self.keeping();
        if keep && !self.seen.on_screen() {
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
        Some(if keep { UxAct::Minimize } else { UxAct::Kill })
    }

    fn calm_at(&self) -> Millis {
        let since = if self.keeping() { self.shown_since } else { self.running_since };
        let settled = since.max(self.zone_since) + SETTLE;
        match self.tries.last() {
            // 两次之间拉开距离；最后一次之后也用同样的时间判断它是不是真的不肯走
            Some(last) => settled.max(last + BACKOFF),
            None => settled,
        }
    }

    fn in_game(&mut self, now: Millis) -> Option<UxAct> {
        if self.keeping() || self.in_game_killed || now < self.in_game_at() {
            return None;
        }
        self.in_game_killed = true;
        Some(UxAct::Kill)
    }

    fn in_game_at(&self) -> Millis {
        self.running_since.max(self.zone_since) + IN_GAME_SETTLE
    }

    fn busy(&mut self, now: Millis) -> Option<UxAct> {
        if self.nudged_at.is_some_and(|at| now >= at + STUBBORN) {
            self.nudged_at = None;
        }
        // 仅在原生窗口确实已露面（或平台无法检测可见性时）才执行收起：
        // 若 CEF 还没把窗口弹出来就抢先收起，既收不到窗口又白耗一次次数，还会把之后真正弹出的窗口误判为 stuck。
        if !self.seen.on_screen() || self.yielded || now < self.busy_at() {
            return None;
        }
        let nudged = self.nudged_at.is_some();
        self.stuck = if self.tucks.last().is_some_and(|&(at, _)| self.shown_since <= at && self.nudged_at.is_none_or(|n| n <= at))
        {
            self.stuck + 1
        } else {
            0
        };
        // 只有无 BP 节点触发的“自发反复弹回”才计入 flurry；正常 BP 连续轮转（禁人/选人/交换/最后调整）绝不误判为互抢
        let flurry = !nudged
            && self.tucks.iter().rev().filter(|&&(_, by_nudge)| !by_nudge).nth(2).is_some_and(|&(at, _)| now < at + FLURRY);
        if self.stuck >= 2 || flurry || self.tucks.len() >= TUCKS {
            self.yielded = true;
            return None;
        }
        self.nudged_at = None;
        self.tucks.push((now, nudged));
        Some(UxAct::Minimize)
    }

    fn forget_tucks(&mut self) {
        self.tucks.clear();
        self.stuck = 0;
        self.yielded = false;
        self.nudged_at = None;
    }

    /// 后台主动要求官方界面露面（例如匹配到人、轮到自己禁选）：记下时刻，窗口一旦露面立即用更短延迟收起。
    pub fn nudge(&mut self, now: Millis) {
        if self.mode == UxMode::Ours && !matches!(self.zone, Zone::HandsOff | Zone::InGame) && !self.yielded {
            self.nudged_at = Some(now);
        }
    }

    /// 关闭官方界面被后台拒绝（常见于外服）：自动改用只收起，避免窗口一直留在最前。
    pub fn kill_failed(&mut self, now: Millis) {
        if self.mode == UxMode::Ours && !self.keeping() {
            self.auto_keep = true;
            self.tries.clear();
            self.shown_since = now.saturating_sub(SETTLE);
        }
    }

    /// 这一段里收起过几次，写日志用。
    pub fn tucked(&self) -> usize {
        self.tucks.len()
    }

    fn busy_at(&self) -> Millis {
        if let Some(at) = self.nudged_at {
            return self.shown_since.max(at) + FAST;
        }
        match self.tucks.last() {
            // 收起后又重新露面；一直没收下去则多等一会儿
            Some(&(at, _)) if self.shown_since > at => self.shown_since + AGAIN,
            Some(&(at, _)) => at + STUBBORN,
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
        self.auto_keep = false;
        self.tries.clear();
        self.forget_tucks();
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
            Zone::Calm if self.keeping() && !self.seen.on_screen() => return None,
            Zone::Calm => self.calm_at(),
            Zone::InGame if self.keeping() || self.in_game_killed => return None,
            Zone::InGame => self.in_game_at(),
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
    fn tucks_away_every_time_the_backend_shows_it() {
        let mut g = ours();
        // 进选人、轮到我禁、轮到我选，各弹一次
        for t in [0, 30_000, 60_000] {
            let acts = watch(&mut g, SHOWN, Zone::Busy(1), t, t + 1_000);
            assert!(acts.len() == 1 && acts[0].1 == UxAct::Minimize, "{acts:?}");
            assert!(watch(&mut g, HIDDEN, Zone::Busy(1), t + 1_000, t + 30_000).is_empty());
        }
        assert!(!g.yielded && g.may_steal_focus());
        // 选人末尾再出来，一下都不碰
        assert!(watch(&mut g, SHOWN, Zone::HandsOff, 90_000, 200_000).is_empty());
    }

    #[test]
    fn stops_when_it_keeps_popping_back() {
        let mut g = ours();
        let mut acts = 0;
        for t in (0..60_000).step_by(1_500) {
            acts += watch(&mut g, SHOWN, Zone::Busy(1), t, t + 1_000).len();
            watch(&mut g, HIDDEN, Zone::Busy(1), t + 1_000, t + 1_500);
        }
        assert_eq!(acts, 3, "短时间里无故自发弹回三次就不抢了");
        assert!(g.yielded && !g.may_steal_focus());
        // 下一段（例如就位确认之后的选人）重新开始
        assert_eq!(watch(&mut g, SHOWN, Zone::Busy(2), 100_000, 101_000), [(100_300, UxAct::Minimize)]);
        // 隔得再久，一段里也有上限
        let mut acts = 1;
        for t in (120_000..900_000).step_by(20_000) {
            watch(&mut g, HIDDEN, Zone::Busy(2), t, t + 1_000);
            acts += watch(&mut g, SHOWN, Zone::Busy(2), t + 1_000, t + 2_000).len();
        }
        assert_eq!(acts, TUCKS);
    }

    #[test]
    fn fast_bp_turns_with_nudges_do_not_falsely_yield() {
        let mut g = ours();
        // 模拟快节奏 BP：进选人、禁用、轮到我禁、轮到我选、交换请求、最后调整，每 2 秒弹一次共 8 次
        for i in 0..8 {
            let base = 1_000 + i * 2_000;
            assert_eq!(g.observe(HIDDEN, Zone::Busy(1), base), None);
            g.nudge(base);
            assert_eq!(g.observe(SHOWN, Zone::Busy(1), base + 50), None);
            assert_eq!(g.observe(SHOWN, Zone::Busy(1), base + 130), Some(UxAct::Minimize), "第 {i} 轮应及时收起");
        }
        assert!(!g.yielded, "正常 BP 轮次频繁触发绝不能误判 yielded 放弃压制");
        assert_eq!(g.tucked(), 8);
    }

    #[test]
    fn yields_when_minimize_has_no_effect() {
        let mut g = ours();
        assert_eq!(watch(&mut g, SHOWN, Zone::Busy(1), 0, 60_000).len(), 2);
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

    #[test]
    fn ux_request_nudge_minimizes_promptly() {
        let mut g = ours();
        assert_eq!(g.observe(HIDDEN, Zone::Busy(1), 1_000), None);
        g.nudge(1_000);
        // 窗口尚未实际弹出前不空发收起
        assert_eq!(g.observe(HIDDEN, Zone::Busy(1), 1_200), None);
        // 窗口 300ms 后弹出，立刻按 FAST (80ms) 延迟收起，不白耗次数也不触发 stuck
        assert_eq!(g.observe(SHOWN, Zone::Busy(1), 1_300), None);
        assert_eq!(g.observe(SHOWN, Zone::Busy(1), 1_379), None);
        assert_eq!(g.observe(SHOWN, Zone::Busy(1), 1_380), Some(UxAct::Minimize));
        assert_eq!(g.tucked(), 1);
        assert!(!g.yielded);
    }

    #[test]
    fn failed_kill_falls_back_to_minimize() {
        let mut g = ours();
        assert_eq!(watch(&mut g, SHOWN, Zone::Calm, 1_000, 5_000), [(4_000, UxAct::Kill)]);
        g.kill_failed(4_100);
        assert_eq!(g.observe(SHOWN, Zone::Calm, 4_100), Some(UxAct::Minimize));
        assert_eq!(g.mode, UxMode::Ours);
    }

    #[test]
    fn in_game_kills_once_after_settle_and_never_retries_or_gives_up() {
        let mut g = ours();
        // 8 秒稳定期内不动手，避免与游戏启动过程抢资源
        assert!(watch(&mut g, HIDDEN, Zone::InGame, 1_000, 8_900).is_empty());
        assert_eq!(watch(&mut g, HIDDEN, Zone::InGame, 8_900, 12_000), [(9_000, UxAct::Kill)]);
        // 若进程在局中再次出现，不再重复杀也不触发 GaveUp
        assert!(watch(&mut g, GONE, Zone::InGame, 12_000, 15_000).is_empty());
        assert!(watch(&mut g, SHOWN, Zone::InGame, 15_000, 120_000).is_empty());
        assert_eq!(g.mode, UxMode::Ours);
        // 回到大厅后如果官方界面又拉起，依然能正常关掉
        assert_eq!(watch(&mut g, SHOWN, Zone::Calm, 120_000, 125_000), [(123_000, UxAct::Kill)]);
    }

    #[test]
    fn in_game_respects_keep_mode() {
        let mut g = UxGuard { keep: true, ..ours() };
        assert!(watch(&mut g, SHOWN, Zone::InGame, 0, 60_000).is_empty());
        assert_eq!(g.next_check(60_000), None);
    }
}
