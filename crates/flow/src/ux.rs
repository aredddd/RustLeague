//! 官方界面看管：接管后把它关掉，它自己弹回来就再关，但有次数上限，绝不无限循环。

use std::collections::VecDeque;

use crate::Millis;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UxMode {
    /// 还没接管（刚连上，等首批数据到齐）。
    Pending,
    /// 本程序接管，官方界面应当是关着的。
    Ours,
    /// 用户切回了官方界面，不去动它。
    Official,
    /// 官方界面反复弹回，已停止自动关闭，两边并存。
    GaveUp,
}

/// 看到它回来后先等一小会儿：后台可能正在启动它，立刻关容易反复。
const SETTLE: Millis = 1_500;
const WINDOW: Millis = 60_000;
const MAX_KILLS: usize = 3;
/// 发出关闭后，这么久内进程还在算正常。
const GRACE: Millis = 5_000;

#[derive(Debug)]
pub struct UxGuard {
    pub mode: UxMode,
    seen_since: Option<Millis>,
    kills: VecDeque<Millis>,
}

impl Default for UxGuard {
    fn default() -> Self {
        Self { mode: UxMode::Pending, seen_since: None, kills: VecDeque::new() }
    }
}

impl UxGuard {
    /// 每次探测和定时器都调用；返回 true 表示现在应当关掉官方界面。
    pub fn observe(&mut self, running: bool, now: Millis) -> bool {
        if !running {
            self.seen_since = None;
            return false;
        }
        let since = *self.seen_since.get_or_insert(now);
        if self.mode != UxMode::Ours || now.saturating_sub(since) < SETTLE {
            return false;
        }
        if self.kills.back().is_some_and(|last| now.saturating_sub(*last) < GRACE) {
            return false;
        }
        while self.kills.front().is_some_and(|t| now.saturating_sub(*t) > WINDOW) {
            self.kills.pop_front();
        }
        if self.kills.len() >= MAX_KILLS {
            self.mode = UxMode::GaveUp;
            return false;
        }
        self.kills.push_back(now);
        true
    }

    /// 用户明确要求接管：清掉历史，重新计数。
    pub fn take_over(&mut self) {
        self.mode = UxMode::Ours;
        self.kills.clear();
        // 用户主动要求时不必再等。
        self.seen_since = self.seen_since.map(|_| 0);
    }

    pub fn hand_back(&mut self) {
        self.mode = UxMode::Official;
    }

    /// 下一次需要重新判断的时间，供调用方设定时器。
    pub fn next_check(&self, now: Millis) -> Option<Millis> {
        let since = self.seen_since.filter(|_| self.mode == UxMode::Ours)?;
        let grace = self.kills.back().map_or(0, |t| t + GRACE);
        Some((since + SETTLE).max(grace).max(now + 50))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ours() -> UxGuard {
        let mut g = UxGuard::default();
        g.take_over();
        g
    }

    #[test]
    fn does_nothing_before_takeover() {
        let mut g = UxGuard::default();
        assert!(!g.observe(true, 0) && !g.observe(true, 60_000));
    }

    #[test]
    fn kills_once_after_settling() {
        let mut g = ours();
        assert!(!g.observe(true, 100));
        assert!(g.observe(true, 1_700));
        assert!(!g.observe(true, 2_000), "刚发过关闭，等它退出");
    }

    #[test]
    fn stops_after_repeated_rebounds() {
        let mut g = ours();
        let (mut kills, mut t) = (0, 0);
        for _ in 0..10 {
            g.observe(true, t);
            t += 6_000;
            kills += g.observe(true, t) as u32;
            g.observe(false, t + 100);
            t += 200;
        }
        assert_eq!((kills, g.mode), (3, UxMode::GaveUp));
    }

    #[test]
    fn occasional_rebounds_never_give_up() {
        let mut g = ours();
        let mut t = 0;
        for _ in 0..10 {
            g.observe(true, t);
            assert!(g.observe(true, t + 2_000));
            g.observe(false, t + 2_500);
            t += 70_000;
        }
        assert_eq!(g.mode, UxMode::Ours);
    }

    #[test]
    fn leaves_official_ui_alone_after_hand_back() {
        let mut g = ours();
        g.hand_back();
        assert!(!g.observe(true, 0) && !g.observe(true, 99_999));
        g.take_over();
        assert!(g.observe(true, 100_000), "重新接管应立即关闭");
    }
}
