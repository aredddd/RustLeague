//! 从状态机里取出数据层关心的部分。会话每秒都在变，这里只留变了才需要重算的字段。

use flow::{Form, Model, Phase, Stage};

use crate::lane::Lane;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Input {
    pub phase: Phase,
    pub mode: Mode,
    pub draft: Option<Draft>,
    pub me: String,
    /// 同一房间里的人，必定是一队
    pub lobby: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Other,
    Rift,
    Aram,
    Kiwi,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Draft {
    pub allies: Vec<Member>,
    pub enemies: Vec<Member>,
    pub banned: Vec<i64>,
    /// 正轮到我禁用或选择，别的请求要让路
    pub my_turn: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Member {
    pub cell: i64,
    pub me: bool,
    pub lane: Option<Lane>,
    pub champion: i64,
    pub locked: bool,
    /// 名字被隐藏时为空。不尝试还原隐藏的身份。
    pub puuid: String,
    pub name: String,
    pub tag: String,
}

/// 有的字段在没有身份时填全零。
pub(crate) fn real_puuid(puuid: &str) -> bool {
    puuid.bytes().any(|b| b != b'0' && b != b'-') && puuid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn mode(queue: i64, name: &str) -> Mode {
    match (name, queue) {
        ("KIWI", _) | ("", 2400) => Mode::Kiwi,
        ("ARAM", _) | ("", 450) => Mode::Aram,
        ("CLASSIC" | "SWIFTPLAY", _) | ("", 400 | 420 | 430 | 440 | 480 | 490 | 700) => Mode::Rift,
        // 不认识的模式不冒充已知模式
        _ => Mode::Other,
    }
}

impl Input {
    pub fn read(model: &Model) -> Self {
        let lobby = model.lobby.as_ref();
        let config = lobby.map(|l| &l.game_config);
        let session = model.session.as_ref();
        let queue = session.map(|s| s.queue_id).filter(|&q| q > 0).or(config.map(|c| c.queue_id)).unwrap_or(0);
        let name = config.filter(|c| c.queue_id == queue || queue == 0).map_or("", |c| &c.game_mode);
        let mut mode = mode(queue, name);
        if mode == Mode::Other && queue == 0 && model.board.as_ref().is_some_and(|b| b.form == Form::Grid) {
            mode = Mode::Rift;
        }
        let draft = session.zip(model.board.as_ref()).map(|(s, board)| {
            let team = |seats: &[flow::Seat], members: &[lcu::types::TeamMember]| {
                seats
                    .iter()
                    .zip(members)
                    .map(|(seat, m)| {
                        let open = m.name_visibility_type != "HIDDEN" && real_puuid(&m.puuid);
                        let text = |t: &str| if open { t.to_string() } else { String::new() };
                        Member {
                            cell: seat.cell,
                            me: seat.me,
                            lane: Lane::parse(&seat.position),
                            champion: seat.champion,
                            locked: seat.locked,
                            puuid: text(&m.puuid),
                            name: text(&m.game_name),
                            tag: text(&m.tag_line),
                        }
                    })
                    .collect()
            };
            Draft {
                allies: team(&board.allies, &s.my_team),
                enemies: team(&board.enemies, &s.their_team),
                banned: board.ally_bans.iter().chain(&board.enemy_bans).copied().filter(|&c| c > 0).collect(),
                my_turn: matches!(board.stage, Stage::MyBan | Stage::MyPick),
            }
        });
        Self {
            phase: model.phase,
            mode,
            draft,
            me: model.me.as_ref().map(|m| m.puuid.clone()).unwrap_or_default(),
            lobby: lobby.into_iter().flat_map(|l| &l.members).map(|m| m.puuid.clone()).filter(|p| real_puuid(p)).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lcu::types::{ChampSelectSession, TeamMember};

    #[test]
    fn hidden_players_stay_hidden() {
        let member = |hidden: bool| TeamMember {
            puuid: "aa-1".into(),
            game_name: "某人".into(),
            name_visibility_type: if hidden { "HIDDEN" } else { "VISIBLE" }.into(),
            ..Default::default()
        };
        let session = ChampSelectSession { my_team: vec![member(true), member(false)], ..Default::default() };
        let mut model = Model::default();
        (model.board, model.session) = (Some(flow::Board::build(&session)), Some(session));
        let draft = Input::read(&model).draft.unwrap();
        assert_eq!((draft.allies[0].puuid.as_str(), draft.allies[0].name.as_str()), ("", ""));
        assert_eq!(draft.allies[1].puuid, "aa-1");
        assert!(!real_puuid("00000000-0000-0000-0000-000000000000") && !real_puuid("a/../b"));
    }

    #[test]
    fn unknown_modes_never_pose_as_known_ones() {
        assert_eq!(mode(2400, "KIWI"), Mode::Kiwi);
        assert_eq!(mode(2400, ""), Mode::Kiwi);
        assert_eq!(mode(9999, "KIWI_JADE"), Mode::Other);
        assert_eq!(mode(450, "ARAM"), Mode::Aram);
        assert_eq!(mode(1700, "CHERRY"), Mode::Other);
    }
}
