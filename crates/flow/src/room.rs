//! 换模式时的过渡。离开和建房都要等后台一两秒，界面先走一步，真数据到了再填进去。

use lcu::types::{GameConfig, Lobby, LobbyMember, Queue};

use crate::{
    Millis,
    model::{Effects, Intent, Model, Phase},
    ops::{OpKey, OpState},
};

/// 判断一个队列是否属于云顶之弈（兼容任意新赛季排位/匹配/双人/回归队列，绝不硬编码遗漏）。
pub fn is_tft_queue(q: &Queue) -> bool {
    q.map_id == 22
        || q.game_mode.eq_ignore_ascii_case("TFT")
        || q.game_mode.to_ascii_uppercase().starts_with("TFT")
        || q.game_select_mode_group.eq_ignore_ascii_case("kTeamfightTactics")
        || matches!(q.id, 1090 | 1100 | 1130 | 1160 | 1220)
        || q.name.contains("云顶")
        || q.short_name.contains("云顶")
        || q.name.to_ascii_lowercase().contains("teamfight tactics")
}

/// 判断当前房间配置是否属于云顶之弈。
pub fn is_tft_config(config: &GameConfig) -> bool {
    config.map_id == 22
        || config.game_mode.eq_ignore_ascii_case("TFT")
        || config.game_mode.to_ascii_uppercase().starts_with("TFT")
}

/// 过滤云顶内部测试/教学/单人空房/自定义/装扮查看器队列（即便部分测试服误标可见也不得混入）。
fn is_tft_internal_queue(q: &Queue) -> bool {
    if matches!(
        q.id,
        1091..=1095
            | 1101..=1102
            | 1110..=1112
            | 1121..=1122
            | 1131..=1135
            | 1141..=1143
            | 1151..=1152
            | 1161..=1162
            | 1171..=1175
            | 1181..=1185
            | 1191..=1195
            | 1211..=1212
            | 1231..=1235
            | 3000
            | 3010
            | 3020
            | 6001..=6005
            | 6015
            | 6023
            | 6025
            | 6031..=6035
            | 6061..=6062
            | 6064..=6067
            | 6101..=6105
            | 6111..=6115
            | 6121..=6125
            | 7011
    ) {
        return true;
    }
    let combined = format!("{} {} {}", q.name, q.short_name, q.description).to_ascii_lowercase();
    [
        "1v0",
        "2v0",
        "3v0",
        "4v0",
        "1v1",
        "1v7",
        "simulation",
        "testing",
        "tutorial",
        "bots",
        "教学",
        "新手教程",
        "模拟战",
        "自动测试",
        "电脑",
        "单人",
        "个性化内容查看器",
    ]
    .iter()
    .any(|kw| combined.contains(kw))
}

/// 判断 `/lol-game-queues/v1/queues` 返回的队列是否应展示在大厅模式目录中：
/// - 对照官方 16.x `rcp-fe-lol-parties` 与 `rcp-fe-lol-tft` 行为，常规模式与云顶之弈均严格要求
///   `is_visible && !is_custom && queue_availability == "Available"`（官方 `rcp-fe-lol-tft` 亦将
///   `!isVisible` 视为禁用队列；放行 `is_visible == false` 会把大量已下线/旧赛季/内部测试队列暴露出来导致建房被拒）；
/// - 额外过滤 `Alpha` / `Custom` / `kTraining` 分类以及云顶内部测试/人机/查看器队列；
/// - 仍通过 [`is_tft_queue`] 动态识别任意新赛季可见云顶队列（无需硬编码 `queueId`）。
pub fn is_lobby_selectable_queue(q: &Queue) -> bool {
    if !q.is_visible
        || q.is_custom
        || q.queue_availability != "Available"
        || q.category.eq_ignore_ascii_case("Alpha")
        || q.category.eq_ignore_ascii_case("Custom")
        || q.game_select_category.eq_ignore_ascii_case("kTraining")
    {
        return false;
    }
    if is_tft_queue(q) {
        return !q.category.eq_ignore_ascii_case("VersusAi")
            && !q.game_select_category.eq_ignore_ascii_case("kVersusAI")
            && !is_tft_internal_queue(q);
    }
    true
}

/// 后台答应了却迟迟不推新房间时，等这么久就回到真实状态。
const GIVE_UP: Millis = 8_000;

/// 大厅这一刻该画什么。
pub enum Hall {
    Modes,
    /// 刚点了模式，房间还没建好：先按已知信息画出来，里面的东西都不能操作
    Entering(Box<Lobby>),
    Party,
}

#[derive(Default)]
pub(crate) struct Switch {
    /// 正在离开的那个房间
    leaving: Option<String>,
    /// 点了哪个模式，请求发出去没有
    joining: Option<(Intent, bool)>,
    /// 建房遇到房间状态冲突后是否已执行过一次“先退旧房再重试”
    pub(crate) remake_retried: bool,
    until: Millis,
}

impl Model {
    pub fn hall(&self) -> Hall {
        match (&self.switch.joining, &self.lobby) {
            (Some((intent, _)), _) => Hall::Entering(Box::new(self.sketch(intent))),
            (None, Some(l)) if self.switch.leaving.as_ref() != Some(&l.party_id) => Hall::Party,
            _ => Hall::Modes,
        }
    }

    pub(crate) fn leave_room(&mut self, now: Millis) {
        if self.connected && self.ops.busy(OpKey::LeaveLobby) {
            self.switch.leaving = self.lobby.as_ref().map(|l| l.party_id.clone());
            self.switch.until = now + GIVE_UP;
        }
    }

    /// 离开旧房被后台以 404 / LOBBY_NOT_FOUND 拒绝时，说明后台本就无旧房；清掉本地状态以免阻塞建房。
    pub(crate) fn clear_missing_lobby(&mut self) {
        self.lobby = None;
        self.switch.leaving = None;
    }

    /// 建房遇到旧房/跨模式状态冲突时，排入一次“先 DELETE /lol-lobby/v2/lobby 再重试”恢复。
    pub(crate) fn retry_create_after_leave(&mut self, intent: Intent, now: Millis, fx: &mut Effects) {
        self.ops.forget(|k| k == OpKey::CreateLobby);
        if !self.ops.busy(OpKey::LeaveLobby) {
            self.request(OpKey::LeaveLobby, lcu::Method::Delete, crate::model::uri::LOBBY, None, now, fx);
            self.leave_room(now);
        }
        self.switch.joining = Some((intent, false));
        self.switch.remake_retried = true;
        self.switch.until = now + GIVE_UP;
    }

    fn is_tft_intent(&self, intent: &Intent) -> bool {
        match *intent {
            Intent::CreateQueue(id) => self
                .queues
                .iter()
                .find(|q| q.id == id)
                .map_or_else(|| matches!(id, 1090 | 1100 | 1130 | 1160 | 1220), is_tft_queue),
            _ => false,
        }
    }

    /// 对照官方 16.x `rcp-fe-lol-parties`（`shouldRemakeParty`）：
    /// 当前已在旧房间时，以下场景必须先 `DELETE /lol-lobby/v2/lobby` 再建新房，否则后台会直接拒收：
    /// 1) 进入或离开训练模式/自定义房间；
    /// 2) 跨英雄联盟与云顶之弈建房（TFT Bridge 与常规房间不可直接复用同一 party）；
    /// 3) 当前成员不是旧房房主。
    fn needs_leave_before_create(&self, intent: &Intent) -> bool {
        let Some(lobby) = &self.lobby else { return false };
        let target_custom = matches!(intent, Intent::CreatePractice | Intent::CreateCustom { .. } | Intent::CreateCustomAram);
        let current_custom = lobby.game_config.is_custom;
        let cross_tft = is_tft_config(&lobby.game_config) != self.is_tft_intent(intent);
        let not_leader = !lobby.local_member.is_leader;
        target_custom || current_custom || cross_tft || not_leader
    }

    /// 点了一个模式。上一次离开或建房还没答复就先记着：
    /// 后到的“离开”会把新房间也关掉，没答复的建房会挡住这一次。
    /// 若当前处于结算流程或需要拆掉旧房间（自定义、跨云顶/峡谷、非房主），先安全清理前置状态再建新房。
    pub(crate) fn enter_room(&mut self, intent: Intent, now: Millis, fx: &mut Effects) {
        if self.switch.joining.is_some() {
            return;
        }
        self.switch.remake_retried = false;
        let in_postgame = matches!(self.phase, Phase::WaitingForStats | Phase::PreEndOfGame | Phase::EndOfGame);
        if in_postgame {
            if !self.ops.busy(OpKey::ExitPostgame) {
                self.exit_postgame(now, fx);
            }
            if self.ops.busy(OpKey::ExitPostgame) {
                self.switch.joining = Some((intent, false));
                self.switch.until = now + GIVE_UP;
            }
            return;
        }
        if self.needs_leave_before_create(&intent) && !self.ops.busy(OpKey::LeaveLobby) {
            self.request(OpKey::LeaveLobby, lcu::Method::Delete, crate::model::uri::LOBBY, None, now, fx);
            self.leave_room(now);
        }
        let wait = self.ops.busy(OpKey::LeaveLobby) || self.ops.busy(OpKey::CreateLobby);
        if !wait {
            self.create_room(&intent, false, now, fx);
        }
        if wait || self.ops.busy(OpKey::CreateLobby) {
            self.switch.joining = Some((intent, !wait));
            self.switch.until = now + GIVE_UP;
        }
    }

    /// 有新消息或到点时看一眼：该发的发，已经落定的收起来。
    pub(crate) fn settle_room(&mut self, now: Millis, fx: &mut Effects) {
        if self.switch.leaving.is_none() && self.switch.joining.is_none() {
            return;
        }
        // 断线，或者已经被带进排队、选人，过渡没有意义了
        let allowed_phase =
            matches!(self.phase, Phase::None | Phase::Lobby | Phase::WaitingForStats | Phase::PreEndOfGame | Phase::EndOfGame);
        if !self.connected || !allowed_phase {
            self.switch = Switch::default();
            return;
        }
        let failed = |m: &Self, key| matches!(m.ops.state(key), Some(OpState::Failed(_)));
        let leaving = self.ops.busy(OpKey::LeaveLobby);
        let exiting_postgame = self.ops.busy(OpKey::ExitPostgame) || self.exiting_postgame;
        let in_postgame = matches!(self.phase, Phase::WaitingForStats | Phase::PreEndOfGame | Phase::EndOfGame);
        if let Some((intent, false)) = &self.switch.joining {
            if failed(self, OpKey::LeaveLobby) || failed(self, OpKey::ExitPostgame) {
                self.switch = Switch::default();
                return;
            }
            if !leaving && !exiting_postgame && !in_postgame && !self.ops.busy(OpKey::CreateLobby) {
                let intent = intent.clone();
                let retried = self.switch.remake_retried;
                self.create_room(&intent, retried, now, fx);
                self.switch.joining = Some((intent, true));
                self.switch.until = now + GIVE_UP;
            }
        }
        let party = self.lobby.as_ref().map(|l| l.party_id.as_str());
        let left = self.switch.leaving.as_deref().is_none_or(|old| party != Some(old));
        if left || failed(self, OpKey::LeaveLobby) {
            self.switch.leaving = None;
        }
        let creating = self.ops.busy(OpKey::CreateLobby);
        let late = now >= self.switch.until && !leaving && !exiting_postgame && !creating;
        if let Some((intent, true)) = &self.switch.joining {
            let here = self.lobby.as_ref().is_some_and(|l| match intent {
                Intent::CreateQueue(id) => l.game_config.queue_id == *id,
                Intent::CreatePractice => l.game_config.is_custom && l.game_config.game_mode == "PRACTICETOOL",
                Intent::CreateCustomAram => l.game_config.is_custom && l.game_config.map_id == 12,
                _ => l.game_config.is_custom,
            });
            if (here && (left || !creating)) || failed(self, OpKey::CreateLobby) || late {
                self.switch = Switch::default();
            }
        } else if late {
            self.switch.leaving = None;
        }
    }

    pub(crate) fn room_wake(&self, now: Millis) -> Option<Millis> {
        let waiting = self.switch.leaving.is_some() || self.switch.joining.is_some();
        waiting.then_some(self.switch.until).filter(|&t| t > now)
    }

    /// 还没建好的房间长什么样：模式和自己都是已知的。
    fn sketch(&self, intent: &Intent) -> Lobby {
        let me = self.me.clone().unwrap_or_default();
        let member = LobbyMember {
            summoner_id: me.summoner_id,
            summoner_name: me.name().to_string(),
            summoner_level: me.summoner_level,
            summoner_icon_id: me.profile_icon_id,
            is_leader: true,
            ..Default::default()
        };
        let mut lobby = Lobby { local_member: member.clone(), members: vec![member.clone()], ..Default::default() };
        let config = &mut lobby.game_config;
        match intent {
            Intent::CreateQueue(id) => {
                config.queue_id = *id;
                if let Some(q) = self.queues.iter().find(|q| q.id == *id) {
                    config.game_mode = q.game_mode.clone();
                    config.map_id = q.map_id;
                    config.max_lobby_size = q.maximum_participant_list_size;
                    config.show_position_selector = q.show_position_selector;
                }
            }
            Intent::CreatePractice => {
                config.queue_id = 3140;
                config.is_custom = true;
                config.game_mode = "PRACTICETOOL".into();
                config.map_id = 11;
                config.custom_team100 = vec![member];
            }
            Intent::CreateCustomAram => {
                config.is_custom = true;
                config.game_mode = "ARAM".into();
                config.map_id = 12;
                config.custom_team100 = vec![member];
            }
            _ => {
                config.is_custom = true;
                config.game_mode = "CLASSIC".into();
                config.map_id = 11;
                config.custom_team100 = vec![member];
            }
        }
        lobby
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(id: i64, mode: &str, map: i64, group: &str, name: &str, visible: bool, avail: &str) -> Queue {
        Queue {
            id,
            name: name.into(),
            short_name: name.into(),
            description: name.into(),
            category: "PvP".into(),
            game_mode: mode.into(),
            map_id: map,
            is_ranked: name.contains("排位") || name.contains("Ranked"),
            is_visible: visible,
            is_custom: false,
            queue_availability: avail.into(),
            game_select_mode_group: group.into(),
            ..Default::default()
        }
    }

    #[test]
    fn tft_queues_require_visible_available_and_filter_internal_entries() {
        // 新赛季 S19 排位（未知新 queueId，例如 6210）在官方标为可见且可用时必须动态识别并展示
        let s19_ranked = queue(6210, "TFT", 22, "kTeamfightTactics", "云顶之弈 S19 排位赛", true, "Available");
        assert!(is_tft_queue(&s19_ranked));
        assert!(is_lobby_selectable_queue(&s19_ranked));

        // 即使 mapId 不是 22、gameMode 带后缀，只要可见可用且 mode group 是 kTeamfightTactics 也应归入云顶
        let s19_variant = queue(6299, "TFT_S19", 35, "kTeamfightTactics", "云顶之弈 S19 回归排位", true, "Available");
        assert!(is_tft_queue(&s19_variant));
        assert!(is_lobby_selectable_queue(&s19_variant));

        // 严格对齐官方 16.x（rcp-fe-lol-parties & rcp-fe-lol-tft）：isVisible == false 的云顶队列不得展示
        // （国服/现网存在大量 isVisible=false 但 queueAvailability=Available 的已下线/旧赛季/内部队列）
        for (id, name) in [
            (6210, "云顶之弈 S19 排位赛"),
            (1101, "单人 (排位赛)"),
            (1102, "1v1 (排位赛)"),
            (1120, "云顶之弈(常规狂暴模式)"),
            (1150, "云顶之弈 (棱彩音乐盛典 双人作战)"),
            (2200, "云顶之弈 (棱彩音乐盛典 匹配)"),
            (6010, "赛季队列1"),
            (7011, "《云顶之弈》个性化内容查看器"),
        ] {
            let hidden_tft = queue(id, "TFT", 22, "kTeamfightTactics", name, false, "Available");
            assert!(!is_lobby_selectable_queue(&hidden_tft), "隐藏云顶队列 {id} ({name}) 不得展示");
        }

        // 即便测试服误把内部队列标为 isVisible=true，也要过滤掉 1v0 / 1v1 / 1v7 / 模拟战 / 教程 / 查看器 / 自定义
        for (id, name) in [
            (1101, "单人 (排位赛)"),
            (1102, "1v1 (排位赛)"),
            (1111, "云顶之弈模拟战"),
            (6105, "1v7 Bots"),
            (3000, "云顶之弈 常规 自定义"),
            (7011, "《云顶之弈》个性化内容查看器"),
        ] {
            let internal = queue(id, "TFT", 22, "kTeamfightTactics", name, true, "Available");
            assert!(!is_lobby_selectable_queue(&internal), "内部云顶队列 {id} ({name}) 不得展示");
        }

        // 未开放、自定义、教学队列不展示在常规模式目录
        let disabled = queue(1100, "TFT", 22, "kTeamfightTactics", "云顶排位", true, "PlatformDisabled");
        assert!(!is_lobby_selectable_queue(&disabled));
        let mut custom = queue(3000, "TFT", 22, "kAlternativeLeagueGameModes", "TFT Custom", true, "Available");
        custom.is_custom = true;
        assert!(!is_lobby_selectable_queue(&custom));
        let mut training = queue(2000, "TUTORIAL_MODULE_1", 11, "kSummonersRift", "新手教程", true, "Available");
        training.game_select_category = "kTraining".into();
        assert!(!is_lobby_selectable_queue(&training));

        // 普通非云顶隐藏队列仍保持隐藏
        let hidden_sr = queue(9999, "CLASSIC", 11, "kSummonersRift", "内部测试峡谷", false, "Available");
        assert!(!is_tft_queue(&hidden_sr));
        assert!(!is_lobby_selectable_queue(&hidden_sr));
    }
}
