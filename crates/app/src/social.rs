//! 右侧好友栏：邀请、好友列表、私聊（方案 A+ 暗金侧栏）。

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use flow::{Intent, OpKey};
use gpui::{
    AnyElement, Context, Entity, Focusable, IntoElement, Render, Rgba, SharedString, Task, Window, div, linear_color_stop,
    linear_gradient, prelude::*, px, rgb,
};
use lcu::types::{Friend, FriendGroup};

use crate::{
    chat::ChatBox,
    icons::{Icon, icon_button},
    input::TextInput,
    store::Store,
    text,
    theme::*,
    widgets::*,
};

pub const WIDTH: f32 = 264.;

pub struct Social {
    store: Entity<Store>,
    filter: Entity<TextInput>,
    pub chat: Option<(String, Entity<ChatBox>)>,
    show_offline: bool,
    collapsed_groups: HashSet<i64>,
    synced_groups: HashSet<i64>,
    /// 有好友在对局中时，每 30 秒轻刷一次时长；无人对局时不留定时器
    _clock: Option<Task<()>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PeerBadge {
    SameGame(usize),
    SameParty(usize),
}

impl PeerBadge {
    fn label(self) -> &'static str {
        match self {
            PeerBadge::SameGame(_) => "同局",
            PeerBadge::SameParty(_) => "同房",
        }
    }

    fn tint(self) -> Rgba {
        let idx = match self {
            PeerBadge::SameGame(i) | PeerBadge::SameParty(i) => i,
        };
        [ally(), gold(), emerald(), warn()][idx % 4]
    }
}

impl Social {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| TextInput::new("找好友", cx));
        cx.observe(&store, |this: &mut Self, store, cx| {
            let groups = &store.read(cx).model.friend_groups;
            for g in groups {
                if this.synced_groups.insert(g.id) && g.collapsed {
                    this.collapsed_groups.insert(g.id);
                }
            }
            this.sync_clock(cx);
            cx.notify();
        })
        .detach();
        cx.observe(&filter, |_, _, cx| cx.notify()).detach();
        Self {
            store,
            filter,
            chat: None,
            show_offline: false,
            collapsed_groups: HashSet::new(),
            synced_groups: HashSet::new(),
            _clock: None,
        }
    }

    fn has_in_game_timer(&self, cx: &Context<Self>) -> bool {
        self.store.read(cx).model.friends.iter().any(|f| {
            !matches!(f.availability.as_str(), "offline" | "mobile")
                && matches!(f.lol("gameStatus"), "inGame" | "inProgress")
                && f.game_started_ms().is_some()
        })
    }

    fn sync_clock(&mut self, cx: &mut Context<Self>) {
        if !self.has_in_game_timer(cx) {
            self._clock = None;
        } else if self._clock.is_none() {
            self._clock = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(30)).await;
                    let keep = this
                        .update(cx, |this, cx| {
                            let active = this.has_in_game_timer(cx);
                            if !active {
                                this._clock = None;
                            } else {
                                cx.notify();
                            }
                            active
                        })
                        .unwrap_or(false);
                    if !keep {
                        break;
                    }
                }
            }));
        }
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| {
            cx.stop_propagation();
            store.update(cx, |s, cx| s.act(intent.clone(), cx))
        })
    }

    pub fn open(&mut self, id: String, cx: &mut Context<Self>) {
        let chat = cx.new(|cx| ChatBox::direct(self.store.clone(), id.clone(), cx));
        self.store.update(cx, |s, cx| s.act(Intent::OpenChat(id.clone()), cx));
        self.chat = Some((id, chat));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.chat = None;
        self.store.update(cx, |s, cx| s.act(Intent::CloseChat, cx));
        cx.notify();
    }

    fn friend(&self, f: &Friend, badge: Option<PeerBadge>, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let (base_state, free) = text::presence(&f.availability, f.lol("gameStatus"));
        let offline = f.availability == "offline" || f.availability == "mobile";
        let away = f.availability == "away" || f.availability == "dnd";
        let in_match = matches!(base_state, "游戏中" | "选人中" | "排队中");
        let unread = model.unread.get(&f.id).copied().unwrap_or(0);
        let state = friend_status_line(f, base_state, Store::epoch_ms() as i64);
        let dot_color = if in_match {
            ally()
        } else if away {
            warn()
        } else {
            emerald()
        };
        let invited = model.lobby.as_ref().is_some_and(|l| {
            l.members.iter().any(|m| m.summoner_id == f.summoner_id)
                || l.invitations.iter().any(|i| i.to_summoner_id == f.summoner_id && i.state == "Pending")
        });
        let can_invite =
            free && !invited && f.summoner_id > 0 && model.lobby.as_ref().is_some_and(|l| l.local_member.allowed_invite_others);
        let (id, summoner) = (f.id.clone(), f.summoner_id);
        row()
            .id(SharedString::from(format!("friend-{id}")))
            .group("friend")
            .h(px(46.))
            .flex_none()
            .px(px(8.))
            .gap(px(10.))
            .rounded(RADIUS_S)
            .border_1()
            .border_color(alpha(gold(), 0.))
            .cursor_pointer()
            .hover(|s| s.bg(alpha(ink3(), 0.72)).border_color(alpha(gold(), 0.14)))
            .when(offline, |d| d.opacity(0.42))
            .child(
                div()
                    .relative()
                    .p(px(1.))
                    .rounded_full()
                    .border_1()
                    .border_color(alpha(gold(), 0.3))
                    .child(pic(store.profile_icon(f.icon), f.display_name(), px(30.), px(15.)))
                    .when(!offline, |d| {
                        d.child(
                            div()
                                .absolute()
                                .right(px(-1.))
                                .bottom(px(-1.))
                                .size(px(9.))
                                .rounded_full()
                                .border_2()
                                .border_color(ink1())
                                .bg(dot_color),
                        )
                    }),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        row()
                            .gap(px(5.))
                            .min_w_0()
                            .child(div().flex_1().min_w_0().truncate().text_size(px(13.)).text_color(snow_hi()).child(
                                if f.note.is_empty() {
                                    f.display_name().to_string()
                                } else {
                                    format!("{}（{}）", f.display_name(), f.note)
                                },
                            ))
                            .when_some(badge, |d, b| {
                                let tint = b.tint();
                                d.child(
                                    div()
                                        .flex_none()
                                        .px(px(5.))
                                        .py(px(1.))
                                        .rounded(px(2.))
                                        .bg(alpha(tint, 0.16))
                                        .border_1()
                                        .border_color(alpha(tint, 0.45))
                                        .text_size(px(9.5))
                                        .text_color(tint)
                                        .child(b.label()),
                                )
                            }),
                    )
                    .child(note(state).text_size(px(11.)).text_color(if in_match { ally() } else { fog() }).truncate()),
            )
            .when(unread > 0, |d| {
                d.child(
                    row()
                        .justify_center()
                        .min_w(px(18.))
                        .h(px(18.))
                        .px(px(5.))
                        .rounded_full()
                        .bg(foe())
                        .text_size(px(11.))
                        .text_color(snow_hi())
                        .child(unread.to_string()),
                )
            })
            .when(can_invite, |d| {
                let click = (!model.ops.busy(OpKey::Invite(summoner))).then(|| self.act(Intent::InviteFriend(summoner)));
                d.child(
                    div()
                        .invisible()
                        .group_hover("friend", |s| s.visible())
                        .child(hex_outline(("invite", summoner as u64), "邀请", click).h(px(22.)).px(px(8.)).text_size(px(11.))),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.open(id.clone(), cx)))
    }

    fn invites(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let model = &self.store.read(cx).model;
        let busy = model.ops.busy(OpKey::AnswerInvite);
        model
            .invites
            .iter()
            .map(|i| {
                let name = model
                    .friends
                    .iter()
                    .find(|f| f.summoner_id == i.from_summoner_id)
                    .map(|f| f.display_name().to_string())
                    .or_else(|| model.summoners.get(&i.from_summoner_id).map(|s| s.name().to_string()))
                    .unwrap_or(i.from_summoner_name.clone());
                let answer =
                    |accept: bool| (!busy).then(|| self.act(Intent::AnswerInvite { id: i.invitation_id.clone(), accept }));
                enter(
                    gpui::SharedString::from(format!("invite-{}", i.invitation_id)),
                    col()
                        .mx(px(10.))
                        .mt(px(10.))
                        .p(px(12.))
                        .gap(px(10.))
                        .rounded(RADIUS)
                        .bg(ink2())
                        .border_1()
                        .border_color(alpha(warn(), 0.55))
                        .child(
                            col()
                                .gap(px(2.))
                                .child(bold(name, px(15.)).text_color(snow_hi()).truncate())
                                .child(note(text::queue(i.game_config.queue_id))),
                        )
                        .child(
                            row()
                                .gap(px(8.))
                                .child(
                                    icon_button(
                                        gpui::SharedString::from(format!("yes-{}", i.invitation_id)),
                                        Icon::Yes,
                                        "加入",
                                        Tone::Gold,
                                        px(40.),
                                        answer(true).filter(|_| i.can_accept_invitation),
                                    )
                                    .flex_1(),
                                )
                                .child(
                                    icon_button(
                                        gpui::SharedString::from(format!("no-{}", i.invitation_id)),
                                        Icon::No,
                                        "拒绝",
                                        Tone::Outline,
                                        px(40.),
                                        answer(false),
                                    )
                                    .flex_1(),
                                ),
                        ),
                )
            })
            .collect()
    }
}

impl Render for Social {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.store.read(cx).seeking {
            self.store.update(cx, |s, _| s.seeking = false);
            let focus = self.filter.focus_handle(cx);
            window.focus(&focus, cx);
        }
        let query = self.filter.read(cx).text().trim().to_lowercase();
        let model = &self.store.read(cx).model;
        let mut friends: Vec<&Friend> = model
            .friends
            .iter()
            .filter(|f| {
                query.is_empty() || f.display_name().to_lowercase().contains(&query) || f.note.to_lowercase().contains(&query)
            })
            .collect();
        let order = |f: &Friend| match f.availability.as_str() {
            "offline" => 3,
            "mobile" => 2,
            _ if text::presence(&f.availability, f.lol("gameStatus")).1 => 0,
            _ => 1,
        };
        friends.sort_by(|a, b| order(a).cmp(&order(b)).then_with(|| a.display_name().cmp(b.display_name())));
        let badges = peer_badges(&model.friends);
        let split = friends.iter().position(|f| order(f) >= 2).unwrap_or(friends.len());
        let (online, offline) = friends.split_at(split);
        let show_offline = self.show_offline || !query.is_empty();
        let online_count = online.len();
        let grouped = group_online_friends(online, &model.friend_groups);
        let online_list: Vec<AnyElement> = if let Some(sections) = grouped {
            sections
                .into_iter()
                .map(|(gid, title, list)| {
                    let expanded = !query.is_empty() || !self.collapsed_groups.contains(&gid);
                    let count = list.len();
                    let items: Vec<_> = if expanded {
                        list.into_iter().map(|f| self.friend(f, badges.get(&f.id).copied(), cx)).collect()
                    } else {
                        vec![]
                    };
                    col()
                        .mt(px(4.))
                        .child(
                            row()
                                .id(SharedString::from(format!("friend-group-{gid}")))
                                .h(px(26.))
                                .px(px(8.))
                                .gap(px(6.))
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.85))
                                .child(note(if expanded { "▾" } else { "▸" }).text_size(px(11.)).text_color(gold()))
                                .child(bold(title, px(11.5)).text_color(fog()).flex_1().truncate())
                                .child(note(count.to_string()).text_size(px(11.)).text_color(mist()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.collapsed_groups.remove(&gid) {
                                        this.collapsed_groups.insert(gid);
                                    }
                                    cx.notify();
                                })),
                        )
                        .children(items)
                        .into_any_element()
                })
                .collect()
        } else {
            online.iter().map(|f| self.friend(f, badges.get(&f.id).copied(), cx).into_any_element()).collect()
        };
        let hidden = offline.len();
        let offline: Vec<_> = if show_offline {
            offline.iter().map(|f| self.friend(f, badges.get(&f.id).copied(), cx)).collect()
        } else {
            Vec::new()
        };
        let chat = self.chat.as_ref().map(|(id, chat)| {
            let name = model.friends.iter().find(|f| f.id == *id).map_or("好友".to_string(), |f| f.display_name().to_string());
            // 放在好友栏内部：不遮住大厅，也不会跟着列表滚走
            col()
                .h(px((f32::from(window.viewport_size().height) * 0.4).clamp(230., 390.)))
                .flex_none()
                .mx(px(8.))
                .mb(px(8.))
                .p(px(12.))
                .gap(px(8.))
                .rounded(RADIUS)
                .bg(ink0())
                .border_1()
                .border_color(brass_line())
                .child(
                    row().child(bold(name, px(15.)).text_color(snow_hi()).flex_1().truncate()).child(
                        button("close-chat", "收起", Tone::Quiet, Some(Box::new(cx.listener(|this, _, _, cx| this.close(cx)))))
                            .h(px(24.))
                            .px(px(8.))
                            .text_size(size::TINY),
                    ),
                )
                .child(div().flex_1().min_h_0().child(chat.clone()))
        });
        col()
            .w(px(WIDTH))
            .h_full()
            .flex_none()
            .bg(linear_gradient(180., linear_color_stop(ink1(), 0.), linear_color_stop(rgb(0x070b12), 1.)))
            .border_l_1()
            .border_color(brass_line())
            .children(self.invites(cx))
            .child(
                row()
                    .h(px(44.))
                    .flex_none()
                    .px(px(16.))
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(soft_line())
                    .child(diamond(px(4.), alpha(gold(), 0.9)))
                    .child(bold("好友", px(13.)).text_color(snow_hi()).flex_1())
                    .child(note(format!("{online_count} 在线")).text_color(gold())),
            )
            .child(
                div().px(px(12.)).pt(px(10.)).pb(px(6.)).flex_none().child(
                    row()
                        .h(px(30.))
                        .px(px(10.))
                        .rounded(RADIUS_S)
                        .bg(alpha(ink0(), 0.85))
                        .border_1()
                        .border_color(soft_line())
                        .text_size(px(12.))
                        .child(self.filter.clone()),
                ),
            )
            .child(col().id("friends").flex_1().min_h_0().px(px(8.)).pb(px(8.)).overflow_y_scroll().children(online_list).when(
                hidden > 0,
                |d| {
                    d.child(
                        div()
                            .id("offline")
                            .mt(px(6.))
                            .pt(px(9.))
                            .px(px(8.))
                            .pb(px(4.))
                            .border_t_1()
                            .border_color(soft_line())
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.8))
                            .child(note(format!("{} 离线 {hidden}", if show_offline { "▾" } else { "▸" })).text_color(mist()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_offline = !this.show_offline;
                                cx.notify();
                            })),
                    )
                    .children(offline)
                },
            ))
            .children(chat)
    }
}

/// 游戏中好友展示「模式 · 游戏时间」，不展示正在使用的英雄名。
fn friend_status_line(f: &Friend, base_state: &str, now_ms: i64) -> String {
    if base_state != "游戏中" {
        return base_state.to_string();
    }
    let queue_id: i64 = f.lol("queueId").parse().unwrap_or(0);
    let mode = text::friend_game_mode(f.lol("gameQueueType"), queue_id);
    match f.game_started_ms().and_then(|ts| text::elapsed_minutes(ts, now_ms)) {
        Some(dur) => format!("{mode} · {dur}"),
        None => mode.to_string(),
    }
}

/// 从好友的 `lol.partyId` 或 `lol.pty` JSON 中提取房间号。
fn friend_party_id(f: &Friend) -> Option<String> {
    let direct = f.lol("partyId").trim();
    if !direct.is_empty() && direct != "0" {
        return Some(direct.to_string());
    }
    let pty = f.lol("pty").trim();
    if pty.starts_with('{')
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(pty)
        && let Some(pid) = v.get("partyId").and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty())
    {
        return Some(pid.to_string());
    }
    None
}

/// 聚合同一场对局（`gameId`）或同一个房间（`partyId`）中的好友，仅多人同局/同房时返回徽标。
fn peer_badges(friends: &[Friend]) -> HashMap<String, PeerBadge> {
    let mut by_game: HashMap<String, Vec<String>> = HashMap::new();
    let mut by_party: HashMap<String, Vec<String>> = HashMap::new();
    for f in friends {
        if matches!(f.availability.as_str(), "offline" | "mobile") {
            continue;
        }
        let status = f.lol("gameStatus");
        let gid = f.lol("gameId").trim();
        if !gid.is_empty() && gid != "0" && matches!(status, "inGame" | "inProgress" | "championSelect") {
            by_game.entry(gid.to_string()).or_default().push(f.id.clone());
        }
        if let Some(pid) = friend_party_id(f) {
            by_party.entry(pid).or_default().push(f.id.clone());
        }
    }
    let mut out = HashMap::new();
    let mut game_keys: Vec<_> = by_game.into_iter().filter(|(_, v)| v.len() >= 2).collect();
    game_keys.sort_by(|a, b| a.0.cmp(&b.0));
    for (idx, (_, ids)) in game_keys.into_iter().enumerate() {
        for id in ids {
            out.insert(id, PeerBadge::SameGame(idx));
        }
    }
    let mut party_keys: Vec<_> = by_party.into_iter().filter(|(_, v)| v.len() >= 2).collect();
    party_keys.sort_by(|a, b| a.0.cmp(&b.0));
    for (idx, (_, ids)) in party_keys.into_iter().enumerate() {
        for id in ids {
            out.entry(id).or_insert(PeerBadge::SameParty(idx));
        }
    }
    out
}

/// 按官方 `/lol-chat/v1/friend-groups` 的优先级聚合在线好友；无分组数据时返回 `None` 优雅回退。
fn group_online_friends<'a>(online: &[&'a Friend], groups: &[FriendGroup]) -> Option<Vec<(i64, String, Vec<&'a Friend>)>> {
    if groups.is_empty() {
        return None;
    }
    let mut ordered: Vec<&FriendGroup> = groups.iter().filter(|g| !g.is_meta_group || !g.name.trim().is_empty()).collect();
    ordered.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
    let mut sections: Vec<(i64, String, Vec<&'a Friend>)> = Vec::new();
    let mut claimed: HashSet<i64> = HashSet::new();
    for g in ordered {
        if !claimed.insert(g.id) {
            continue;
        }
        let list: Vec<&'a Friend> = online.iter().copied().filter(|f| f.group_id == g.id).collect();
        if !list.is_empty() {
            sections.push((g.id, normalize_group_name(&g.name), list));
        }
    }
    let ungrouped: Vec<&'a Friend> = online.iter().copied().filter(|f| !claimed.contains(&f.group_id)).collect();
    if !ungrouped.is_empty() {
        sections.push((i64::MIN, "其他".into(), ungrouped));
    }
    (!sections.is_empty()).then_some(sections)
}

/// 清洗国服/外服 LCU 返回的内置特殊好友分组名（例如 `**Default` -> `默认分组`）。
fn normalize_group_name(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "" | "**default" | "default" | "general" => "默认分组".into(),
        "**mobile" | "mobile" => "手机在线".into(),
        "**offline" | "offline" => "离线".into(),
        _ => trimmed.strip_prefix("**").unwrap_or(trimmed).to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mk_friend(id: &str, availability: &str, group_id: i64, lol: &[(&str, &str)]) -> Friend {
        Friend {
            id: id.into(),
            name: id.into(),
            availability: availability.into(),
            group_id,
            lol: lol.iter().map(|(k, v)| ((*k).into(), json!(v))).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn in_game_status_shows_mode_and_duration_without_champion_name() {
        let now = 1_700_000_000_000i64;
        let started = (now - 15 * 60_000).to_string();
        let f = mk_friend(
            "a",
            "dnd",
            1,
            &[("gameStatus", "inGame"), ("gameQueueType", "RANKED_SOLO_5x5"), ("championId", "157"), ("timeStamp", &started)],
        );
        assert_eq!(friend_status_line(&f, "游戏中", now), "单双排 · 15 分钟");

        let tft = mk_friend("b", "dnd", 1, &[("gameStatus", "inGame"), ("gameQueueType", "RANKED_TFT"), ("timeStamp", &started)]);
        assert_eq!(friend_status_line(&tft, "游戏中", now), "云顶排位 · 15 分钟");
    }

    #[test]
    fn peer_badges_detect_same_game_and_same_party_clusters() {
        let friends = vec![
            mk_friend("f1", "dnd", 1, &[("gameStatus", "inGame"), ("gameId", "9001")]),
            mk_friend("f2", "dnd", 1, &[("gameStatus", "inGame"), ("gameId", "9001")]),
            mk_friend("f3", "chat", 1, &[("gameStatus", "hosting_RANKED_SOLO_5x5"), ("partyId", "p-7")]),
            mk_friend("f4", "chat", 0, &[("gameStatus", "outOfGame"), ("pty", r#"{"partyId":"p-7"}"#)]),
            mk_friend("f5", "dnd", 0, &[("gameStatus", "inGame"), ("gameId", "9999")]),
            mk_friend("f6", "offline", 0, &[("gameStatus", "inGame"), ("gameId", "9001")]),
        ];
        let badges = peer_badges(&friends);
        assert_eq!(badges.get("f1").map(|b| b.label()), Some("同局"));
        assert_eq!(badges.get("f2").map(|b| b.label()), Some("同局"));
        assert_eq!(badges.get("f1"), badges.get("f2"));
        assert_eq!(badges.get("f3").map(|b| b.label()), Some("同房"));
        assert_eq!(badges.get("f4").map(|b| b.label()), Some("同房"));
        assert_eq!(badges.get("f3"), badges.get("f4"));
        assert!(!badges.contains_key("f5"), "单人不标同局");
        assert!(!badges.contains_key("f6"), "离线不参与聚合");
    }

    #[test]
    fn friend_groups_follow_official_priority_and_fallback_when_empty() {
        let f1 = mk_friend("a", "chat", 1, &[]);
        let f2 = mk_friend("b", "chat", 0, &[]);
        let online = vec![&f1, &f2];
        assert!(group_online_friends(&online, &[]).is_none());

        let groups = vec![
            FriendGroup { id: 0, name: "**Default".into(), priority: 0, ..Default::default() },
            FriendGroup { id: 1, name: "人?".into(), priority: 100, ..Default::default() },
        ];
        let sections = group_online_friends(&online, &groups).unwrap();
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].1, "人?");
        assert_eq!(sections[1].1, "默认分组");
        assert_eq!(normalize_group_name("**default"), "默认分组");
        assert_eq!(normalize_group_name("General"), "默认分组");
        assert_eq!(normalize_group_name("**Mobile"), "手机在线");
    }
}
