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

/// 过滤云顶内部测试/教学/单人空房队列（如 1v0、2v0、1v7 Bots、Simulation、Tutorial）。
fn is_tft_internal_queue(q: &Queue) -> bool {
    if matches!(q.id, 1110..=1112) {
        return true;
    }
    let combined = format!("{} {} {}", q.name, q.short_name, q.description).to_ascii_lowercase();
    ["1v0", "2v0", "3v0", "4v0", "1v7", "simulation", "testing", "tutorial", "bots", "教学"]
        .iter()
        .any(|kw| combined.contains(kw))
}

/// 判断 `/lol-game-queues/v1/queues` 返回的队列是否应展示在大厅模式目录中：
/// - 常规模式要求 `is_visible && !is_custom && queue_availability == "Available"`；
/// - 云顶之弈新赛季排位/匹配/双人/回归队列在国服或独立 TFT 页签下可能带有 `is_visible == false`，
///   只要其 `queue_availability == "Available"`、非自定义、非 Alpha/人机内部测试队列且具备可读名称，同样展示在“云顶之弈”分区。
pub fn is_lobby_selectable_queue(q: &Queue) -> bool {
    if q.is_custom || q.queue_availability != "Available" {
        return false;
    }
    if q.is_visible {
        return true;
    }
    is_tft_queue(q)
        && !q.category.eq_ignore_ascii_case("Alpha")
        && !q.category.eq_ignore_ascii_case("VersusAi")
        && (!q.name.trim().is_empty() || !q.short_name.trim().is_empty())
        && !is_tft_internal_queue(q)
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

    /// 点了一个模式。上一次离开或建房还没答复就先记着：
    /// 后到的“离开”会把新房间也关掉，没答复的建房会挡住这一次。
    /// 若当前已经在旧房间里且目标为训练模式/自定义，先离开旧房间再建新房，避免被后台拒收。
    pub(crate) fn enter_room(&mut self, intent: Intent, now: Millis, fx: &mut Effects) {
        if self.switch.joining.is_some() {
            return;
        }
        let custom = matches!(intent, Intent::CreatePractice | Intent::CreateCustom { .. } | Intent::CreateCustomAram);
        if custom && self.lobby.is_some() && !self.ops.busy(OpKey::LeaveLobby) {
            self.request(OpKey::LeaveLobby, lcu::Method::Delete, crate::model::uri::LOBBY, None, now, fx);
            self.leave_room(now);
        }
        let wait = self.ops.busy(OpKey::LeaveLobby) || self.ops.busy(OpKey::CreateLobby);
        if !wait {
            self.create_room(&intent, now, fx);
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
        if !self.connected || !matches!(self.phase, Phase::None | Phase::Lobby | Phase::EndOfGame) {
            self.switch = Switch::default();
            return;
        }
        let failed = |m: &Self, key| matches!(m.ops.state(key), Some(OpState::Failed(_)));
        let leaving = self.ops.busy(OpKey::LeaveLobby);
        if let Some((intent, false)) = &self.switch.joining
            && !leaving
            && !self.ops.busy(OpKey::CreateLobby)
        {
            let intent = intent.clone();
            self.create_room(&intent, now, fx);
            self.switch.joining = Some((intent, true));
            self.switch.until = now + GIVE_UP;
        }
        let party = self.lobby.as_ref().map(|l| l.party_id.as_str());
        let left = self.switch.leaving.as_deref().is_none_or(|old| party != Some(old));
        if left || failed(self, OpKey::LeaveLobby) {
            self.switch.leaving = None;
        }
        let creating = self.ops.busy(OpKey::CreateLobby);
        let late = now >= self.switch.until && !leaving && !creating;
        if let Some((intent, true)) = &self.switch.joining {
            let here = self.lobby.as_ref().is_some_and(|l| match intent {
                Intent::CreateQueue(id) => l.game_config.queue_id == *id,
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
    fn tft_queues_include_new_season_ranked_even_with_unknown_id_or_hidden_flag() {
        // 新赛季 S19 排位（未知新 queueId，例如 6210，甚至带 isVisible = false）必须被识别并展示
        let s19_ranked = queue(6210, "TFT", 22, "kTeamfightTactics", "云顶之弈 S19 排位赛", false, "Available");
        assert!(is_tft_queue(&s19_ranked));
        assert!(is_lobby_selectable_queue(&s19_ranked));

        // 即使 mapId 不是 22、gameMode 带后缀，只要 mode group 是 kTeamfightTactics 也应归入云顶
        let s19_variant = queue(6299, "TFT_S19", 35, "kTeamfightTactics", "云顶之弈 S19 回归排位", true, "Available");
        assert!(is_tft_queue(&s19_variant));
        assert!(is_lobby_selectable_queue(&s19_variant));

        // 内部测试队列（1v0 / 1v7 Bots / Simulation）且 isVisible=false 不能混进大厅
        let dev_1v0 = queue(1101, "TFT", 22, "kTeamfightTactics", "1v0 (Ranked)", false, "Available");
        assert!(!is_lobby_selectable_queue(&dev_1v0));
        let dev_bots = queue(6105, "TFT", 22, "kTeamfightTactics", "1v7 Bots", false, "Available");
        assert!(!is_lobby_selectable_queue(&dev_bots));

        // 未开放或自定义队列不展示在常规模式目录
        let disabled = queue(1100, "TFT", 22, "kTeamfightTactics", "云顶排位", true, "PlatformDisabled");
        assert!(!is_lobby_selectable_queue(&disabled));
        let mut custom = queue(3000, "TFT", 22, "kAlternativeLeagueGameModes", "TFT Custom", true, "Available");
        custom.is_custom = true;
        assert!(!is_lobby_selectable_queue(&custom));

        // 普通非云顶隐藏队列仍保持隐藏
        let hidden_sr = queue(9999, "CLASSIC", 11, "kSummonersRift", "内部测试峡谷", false, "Available");
        assert!(!is_tft_queue(&hidden_sr));
        assert!(!is_lobby_selectable_queue(&hidden_sr));
    }
}
