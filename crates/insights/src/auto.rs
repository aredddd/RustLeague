//! 自动接受对局与自动再来一局。两个开关默认都关。
//!
//! 这里只做判断，自己不发请求：把返回的动作交给 `Model::act`，和用户点按钮走同一条路，
//! 于是自动和手动共用一套防重发。

use flow::{Intent, Millis, Model, OpKey, OpState, Phase};

/// 就位确认大约 12 秒，延迟再长就可能来不及。
pub const ACCEPT_DELAY_MAX: Millis = 8_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoSettings {
    pub accept: bool,
    pub accept_delay: Millis,
    pub again: bool,
    /// 结算出来后留多久给用户看
    pub again_delay: Millis,
}

impl Default for AutoSettings {
    fn default() -> Self {
        Self { accept: false, accept_delay: 0, again: false, again_delay: 5_000 }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Watch {
    /// 没有等待中的事
    #[default]
    Idle,
    /// 到点就做
    Armed { due: Millis },
    /// 这一场已经做过，或用户自己处理了
    Spent,
}

#[derive(Default)]
pub struct Auto {
    pub settings: AutoSettings,
    accept: Watch,
    again: Watch,
    /// 进结算时“再来一局”的旧状态，与它不同就说明用户点过
    before: Option<OpState>,
}

impl Auto {
    pub fn new(settings: AutoSettings) -> Self {
        Self { settings, ..Self::default() }
    }

    /// 每次收到消息和每次计时都调用。最多返回一个动作，同一场不会返回第二次。
    pub fn poll(&mut self, model: &Model, now: Millis) -> Option<Intent> {
        if !model.connected {
            // 断线重连后还是同一场，“已经做过”要记住
            for watch in [&mut self.accept, &mut self.again] {
                if *watch != Watch::Spent {
                    *watch = Watch::Idle;
                }
            }
            return None;
        }
        self.poll_accept(model, now).or_else(|| self.poll_again(model, now))
    }

    /// 还有多久自动接受，给界面画倒计时。
    pub fn accept_in(&self, now: Millis) -> Option<Millis> {
        left(&self.accept, now)
    }

    pub fn again_in(&self, now: Millis) -> Option<Millis> {
        left(&self.again, now)
    }

    /// 用户在界面上取消这一次，开关不变。
    pub fn skip(&mut self) {
        for watch in [&mut self.accept, &mut self.again] {
            if matches!(watch, Watch::Armed { .. }) {
                *watch = Watch::Spent;
            }
        }
    }

    fn poll_accept(&mut self, model: &Model, now: Millis) -> Option<Intent> {
        let ready = model.ready.as_ref().filter(|r| r.state == "InProgress");
        let Some(ready) = ready else {
            // 只有明确到了别的阶段才算这一场结束；刚重连时阶段是空的，不能当真
            if !matches!(model.phase, Phase::ReadyCheck | Phase::None) || self.accept != Watch::Spent {
                self.accept = Watch::Idle;
            }
            return None;
        };
        // 在哪边点的都算：官方界面点的看后台状态，本程序点的看操作记录
        if ready.player_response != "None" || model.ops.state(model.ready_key()).is_some() {
            self.accept = Watch::Spent;
        }
        if self.accept == Watch::Spent {
            return None;
        }
        if !self.settings.accept {
            self.accept = Watch::Idle;
            return None;
        }
        let due = match self.accept {
            Watch::Armed { due } => due,
            _ => {
                // 发现得晚就少等一会儿，不能拖过时限
                let passed = (ready.timer.max(0.0) * 1000.0) as Millis;
                now + self.settings.accept_delay.min(ACCEPT_DELAY_MAX).saturating_sub(passed)
            }
        };
        self.accept = Watch::Armed { due };
        fire(&mut self.accept, now).then_some(Intent::Accept)
    }

    fn poll_again(&mut self, model: &Model, now: Millis) -> Option<Intent> {
        let state = model.ops.state(OpKey::PlayAgain);
        if model.phase != Phase::EndOfGame {
            // 同上，重连后阶段为空时不重置
            if model.phase != Phase::None || self.again != Watch::Spent {
                self.again = Watch::Idle;
            }
            self.before = state.cloned();
            return None;
        }
        if state != self.before.as_ref() {
            self.again = Watch::Spent;
        }
        if self.again == Watch::Spent {
            return None;
        }
        if !self.settings.again {
            self.again = Watch::Idle;
            return None;
        }
        if self.again == Watch::Idle {
            self.again = Watch::Armed { due: now + self.settings.again_delay };
        }
        fire(&mut self.again, now).then_some(Intent::PlayAgain)
    }
}

fn left(watch: &Watch, now: Millis) -> Option<Millis> {
    match watch {
        Watch::Armed { due } => Some(due.saturating_sub(now)),
        _ => None,
    }
}

fn fire(watch: &mut Watch, now: Millis) -> bool {
    let due = matches!(watch, Watch::Armed { due } if now >= *due);
    if due {
        *watch = Watch::Spent;
    }
    due
}

#[cfg(test)]
mod tests {
    use super::*;
    use lcu::{EngineEvent, types::ReadyCheck};

    fn ready(response: &str) -> Option<ReadyCheck> {
        Some(ReadyCheck { state: "InProgress".into(), player_response: response.into(), ..Default::default() })
    }

    fn at(phase: Phase) -> Model {
        let mut m = Model::default();
        (m.connected, m.phase) = (true, phase);
        m
    }

    fn found() -> Model {
        let mut m = at(Phase::ReadyCheck);
        m.ready = ready("None");
        m
    }

    fn accepting(delay: Millis) -> Auto {
        Auto::new(AutoSettings { accept: true, accept_delay: delay, ..Default::default() })
    }

    #[test]
    fn everything_is_off_by_default() {
        let mut auto = Auto::default();
        assert_eq!(auto.poll(&found(), 0), None);
        assert_eq!(auto.poll(&found(), 60_000), None);
        let eog = at(Phase::EndOfGame);
        assert_eq!(auto.poll(&eog, 0).or(auto.poll(&eog, 60_000)), None);
    }

    #[test]
    fn accepts_once_after_the_delay() {
        let (mut auto, m) = (accepting(3_000), found());
        assert_eq!(auto.poll(&m, 100), None);
        assert_eq!(auto.accept_in(1_100), Some(2_000));
        assert_eq!(auto.poll(&m, 3_099), None);
        assert_eq!(auto.poll(&m, 3_100), Some(Intent::Accept));
        assert_eq!(auto.poll(&m, 3_101), None, "后台还没更新时也不能再发");
    }

    #[test]
    fn manual_answer_stops_it_even_if_that_answer_failed() {
        for response in ["Accepted", "Declined"] {
            let (mut auto, mut m) = (accepting(3_000), found());
            auto.poll(&m, 0);
            m.ready = ready(response);
            auto.poll(&m, 10);
            m.ready = ready("None");
            assert_eq!(auto.poll(&m, 9_000), None);
        }
        let (mut auto, mut m) = (accepting(3_000), found());
        auto.poll(&m, 0);
        m.act(Intent::Decline, 5);
        assert_eq!(auto.poll(&m, 9_000), None, "用户点了拒绝，还没有结果");
    }

    #[test]
    fn reconnecting_in_the_same_check_does_not_send_again() {
        let (mut auto, mut m) = (accepting(0), found());
        assert_eq!(auto.poll(&m, 0), Some(Intent::Accept));
        (m.connected, m.phase, m.ready) = (false, Phase::None, None);
        auto.poll(&m, 1);
        m.connected = true;
        auto.poll(&m, 2);
        (m.phase, m.ready) = (Phase::ReadyCheck, ready("None"));
        assert_eq!(auto.poll(&m, 3), None);
    }

    #[test]
    fn next_match_is_accepted_again() {
        let (mut auto, mut m) = (accepting(0), found());
        assert_eq!(auto.poll(&m, 0), Some(Intent::Accept));
        (m.phase, m.ready) = (Phase::Matchmaking, None);
        auto.poll(&m, 1);
        assert_eq!(auto.poll(&found(), 2), Some(Intent::Accept));
    }

    #[test]
    fn late_discovery_and_huge_delay_still_make_it() {
        let mut m = found();
        m.ready.as_mut().unwrap().timer = 7.0;
        let mut auto = accepting(99_000);
        auto.poll(&m, 0);
        assert_eq!(auto.accept_in(0), Some(1_000));
    }

    #[test]
    fn turning_off_or_skipping_cancels() {
        let (mut auto, m) = (accepting(3_000), found());
        auto.poll(&m, 0);
        auto.settings.accept = false;
        assert_eq!(auto.poll(&m, 5_000), None);
        let mut auto = accepting(3_000);
        auto.poll(&m, 0);
        auto.skip();
        assert_eq!(auto.poll(&m, 5_000), None);
    }

    #[test]
    fn plays_again_once_and_not_after_the_user_did() {
        let on = AutoSettings { again: true, again_delay: 1_000, ..Default::default() };
        let mut m = at(Phase::InGame);
        let mut auto = Auto::new(on);
        auto.poll(&m, 0);
        m.phase = Phase::EndOfGame;
        assert_eq!(auto.poll(&m, 10), None);
        assert_eq!(auto.poll(&m, 1_010), Some(Intent::PlayAgain));
        m.act(Intent::PlayAgain, 1_010);
        assert_eq!(auto.poll(&m, 9_000), None);

        // 本局那次有了结果
        m.on_event(EngineEvent::Sent { op: 1, result: Ok(serde_json::Value::Null) }, 9_500, 0.0);

        // 第二局：上一局的操作记录还在，不能误当成用户点过
        m.phase = Phase::InGame;
        auto.poll(&m, 10_000);
        m.phase = Phase::EndOfGame;
        auto.poll(&m, 10_001);
        assert_eq!(auto.again_in(10_001), Some(1_000));
        m.act(Intent::PlayAgain, 10_500);
        assert_eq!(auto.poll(&m, 20_000), None);
    }
}
