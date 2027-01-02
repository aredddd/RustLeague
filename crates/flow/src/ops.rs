//! 关键操作的防重。
//!
//! 接受对局、锁定英雄这类操作只允许“用户点一次、最多发一次”：
//! - 进行中、已生效、正在核对时，再点直接忽略；
//! - 明确失败（没发出去或被拒绝）才允许用户再点；
//! - 超时或断线属于“结果未知”，先向后台核对，核对清楚之前不能重发。

use std::collections::HashMap;

use lcu::HttpError;

use crate::Millis;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OpKey {
    /// 参数是第几次就位确认。拒绝和接受共用一个键，两者只能选其一。
    ReadyCheck(u64),
    /// 选人动作编号（禁用或选择）。
    CompleteAction(i64),
    StartSearch,
    CancelSearch,
    CreateLobby,
    LeaveLobby,
    Positions,
    Swap(i64),
    Spells,
    Skin,
    SelectPage,
    SavePage,
    DeletePage,
    Invite(i64),
    AnswerInvite,
    Kick(i64),
    Promote(i64),
    Chat(u64),
    PlayAgain,
    ExitPostgame,
    Reconnect,
    Dodge,
    KillUx,
    LaunchUx,
    ShowUx,
    MinimizeUx,
    SkipHonor,
    Honor,
    AddFriend(i64),
    Report(i64),
    ClaimReward,
    Bench(i64),
    AddBot,
    RemoveBot,
    SwitchTeams,
    QuitClient,
    TftCosmetic(crate::TftSlot),
    ReplayDownload(i64),
    ReplayWatch(i64),
    VoiceMic,
    VoiceSpeaker,
}

impl OpKey {
    /// 需要“结果未知先核对”的操作。
    pub fn is_critical(self) -> bool {
        matches!(self, OpKey::ReadyCheck(_) | OpKey::CompleteAction(_))
    }

    pub fn label(self) -> &'static str {
        match self {
            OpKey::ReadyCheck(_) => "回应对局",
            OpKey::CompleteAction(_) => "锁定",
            OpKey::StartSearch => "开始匹配",
            OpKey::CancelSearch => "取消匹配",
            OpKey::CreateLobby => "创建房间",
            OpKey::LeaveLobby => "离开房间",
            OpKey::Positions => "修改位置",
            OpKey::Swap(_) => "交换",
            OpKey::Spells => "更换召唤师技能",
            OpKey::Skin => "更换皮肤",
            OpKey::SelectPage => "切换符文页",
            OpKey::SavePage => "保存符文页",
            OpKey::DeletePage => "删除符文页",
            OpKey::Invite(_) => "邀请好友",
            OpKey::AnswerInvite => "回应邀请",
            OpKey::Kick(_) => "移出队伍",
            OpKey::Promote(_) => "转移房主",
            OpKey::Chat(_) => "发送消息",
            OpKey::PlayAgain => "再来一局",
            OpKey::ExitPostgame => "回到大厅",
            OpKey::Reconnect => "重新连接游戏",
            OpKey::Dodge => "退出选人",
            OpKey::KillUx => "关闭官方界面",
            OpKey::LaunchUx => "打开官方界面",
            OpKey::ShowUx => "打开官方界面",
            OpKey::MinimizeUx => "收起官方界面",
            OpKey::SkipHonor => "跳过点赞",
            OpKey::Honor => "点赞队友",
            OpKey::AddFriend(_) => "添加好友",
            OpKey::Report(_) => "提交举报",
            OpKey::ClaimReward => "领取奖励",
            OpKey::Bench(_) => "换取英雄",
            OpKey::AddBot => "添加电脑",
            OpKey::RemoveBot => "移除电脑",
            OpKey::SwitchTeams => "更换队伍",
            OpKey::QuitClient => "退出官方客户端",
            OpKey::TftCosmetic(slot) => slot.op_label(),
            OpKey::ReplayDownload(_) => "下载回放",
            OpKey::ReplayWatch(_) => "观看回放",
            OpKey::VoiceMic => "切换麦克风",
            OpKey::VoiceSpeaker => "切换语音静音",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpState {
    InFlight {
        since: Millis,
    },
    /// 结果未知，正在核对。
    Checking {
        since: Millis,
    },
    Done,
    Failed(String),
}

#[derive(Default, Debug)]
pub struct Ops {
    states: HashMap<OpKey, OpState>,
    in_flight: HashMap<u64, OpKey>,
    next: u64,
}

impl Ops {
    /// 能发就登记并返回编号；重复点击返回 `None`。
    pub fn begin(&mut self, key: OpKey, now: Millis) -> Option<u64> {
        match self.states.get(&key) {
            Some(OpState::InFlight { .. } | OpState::Checking { .. }) => return None,
            Some(OpState::Done) if key.is_critical() => return None,
            _ => {}
        }
        self.next += 1;
        self.states.insert(key, OpState::InFlight { since: now });
        self.in_flight.insert(self.next, key);
        Some(self.next)
    }

    pub fn finish(&mut self, op: u64, result: Result<(), &HttpError>, now: Millis) -> Option<(OpKey, OpState)> {
        let key = self.in_flight.remove(&op)?;
        let state = match result {
            Ok(()) => OpState::Done,
            Err(HttpError::Unknown | HttpError::BadBody) if key.is_critical() => OpState::Checking { since: now },
            Err(error) => OpState::Failed(error.to_string()),
        };
        self.states.insert(key, state.clone());
        Some((key, state))
    }

    /// 后台说成功了，会话里却看不到：改回“结果未知”，等核对。
    pub fn doubt(&mut self, key: OpKey, now: Millis) {
        if let Some(state @ OpState::Done) = self.states.get_mut(&key) {
            *state = OpState::Checking { since: now };
        }
    }

    /// 核对完毕。
    pub fn settle(&mut self, key: OpKey, took_effect: bool) {
        if matches!(self.states.get(&key), Some(OpState::Checking { .. })) {
            let state = if took_effect { OpState::Done } else { OpState::Failed("没有生效，请再点一次".into()) };
            self.states.insert(key, state);
        }
    }

    pub fn state(&self, key: OpKey) -> Option<&OpState> {
        self.states.get(&key)
    }

    pub fn busy(&self, key: OpKey) -> bool {
        matches!(self.state(key), Some(OpState::InFlight { .. } | OpState::Checking { .. }))
    }

    pub fn checking(&self) -> impl Iterator<Item = OpKey> + '_ {
        self.states.iter().filter(|(_, s)| matches!(s, OpState::Checking { .. })).map(|(k, _)| *k)
    }

    pub fn forget(&mut self, matches: impl Fn(OpKey) -> bool) {
        self.states.retain(|k, _| !matches(*k));
        self.in_flight.retain(|_, k| !matches(*k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const LOCK: OpKey = OpKey::CompleteAction(3);

    #[test]
    fn double_click_sends_once() {
        let mut ops = Ops::default();
        assert!(ops.begin(LOCK, 0).is_some());
        assert!(ops.begin(LOCK, 1).is_none());
    }

    #[test]
    fn done_critical_op_never_resends() {
        let mut ops = Ops::default();
        let id = ops.begin(LOCK, 0).unwrap();
        ops.finish(id, Ok(()), 5);
        assert!(ops.begin(LOCK, 10).is_none());
    }

    #[test]
    fn unknown_result_blocks_until_settled() {
        let mut ops = Ops::default();
        let id = ops.begin(LOCK, 0).unwrap();
        ops.finish(id, Err(&HttpError::Unknown), 5);
        assert!(ops.begin(LOCK, 6).is_none(), "核对前不能重发");
        ops.settle(LOCK, false);
        assert!(ops.begin(LOCK, 7).is_some(), "确认没生效后用户可以再点");
    }

    #[test]
    fn settled_as_effective_stays_done() {
        let mut ops = Ops::default();
        let id = ops.begin(LOCK, 0).unwrap();
        ops.finish(id, Err(&HttpError::Unknown), 5);
        ops.settle(LOCK, true);
        assert!(ops.begin(LOCK, 7).is_none());
    }

    #[test]
    fn explicit_failure_allows_retry_by_user() {
        let mut ops = Ops::default();
        let id = ops.begin(LOCK, 0).unwrap();
        ops.finish(id, Err(&HttpError::NotSent), 5);
        assert!(ops.begin(LOCK, 6).is_some());
    }

    #[test]
    fn ordinary_op_can_repeat() {
        let mut ops = Ops::default();
        let id = ops.begin(OpKey::Spells, 0).unwrap();
        ops.finish(id, Ok(()), 1);
        assert!(ops.begin(OpKey::Spells, 2).is_some());
    }
}
