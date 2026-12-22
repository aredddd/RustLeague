//! 大厅：选模式、组队、选位置、排队。

use flow::{Intent, OpKey, Phase};
use gpui::{AnyElement, Context, Entity, FontWeight, IntoElement, Render, Window, div, prelude::*, px};
use lcu::types::{Lobby, LobbyMember};

use crate::{store::Store, text, theme::*, ticker::Ticker, widgets::*};

/// 常玩的排前面，其余按编号。
const FAVOURITES: [i64; 7] = [420, 440, 400, 450, 2400, 480, 1700];
const POSITIONS: [&str; 6] = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY", "FILL"];

pub struct LobbyView {
    store: Entity<Store>,
    timer: Entity<Ticker>,
    penalty: Entity<Ticker>,
}

impl LobbyView {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let timer = cx.new(|cx| {
            Ticker::new(store.clone(), cx, |s| {
                (s.model.phase == Phase::Matchmaking).then(|| {
                    let seconds = s.model.queued_ms(s.now()) / 1000;
                    display(text::clock(seconds), px(52.)).text_color(paper_hi()).into_any_element()
                })
            })
        });
        let penalty = cx.new(|cx| {
            Ticker::new(store.clone(), cx, |s| {
                let (why, left) = s.model.penalty(s.now()).filter(|p| p.1 > 0)?;
                Some(
                    row()
                        .gap(px(14.))
                        .child(display(text::clock(left), px(34.)).text_color(ochre()))
                        .child(col().gap(px(2.)).child("暂时不能排队").child(note(why)))
                        .into_any_element(),
                )
            })
        });
        Self { store, timer, penalty }
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }

    fn modes(&self, cx: &Context<Self>) -> AnyElement {
        let model = &self.store.read(cx).model;
        let busy = model.ops.busy(OpKey::CreateLobby);
        let mut queues: Vec<_> =
            model.queues.iter().filter(|q| q.is_visible && !q.is_custom && q.queue_availability == "Available").collect();
        queues.sort_by_key(|q| (FAVOURITES.iter().position(|&f| f == q.id).unwrap_or(99), q.id));
        let open = |intent: Intent| if busy { None } else { Some(self.act(intent)) };
        // 排位是主角，单独放大；其余模式一行一个。
        let (ranked, rest): (Vec<_>, Vec<_>) = queues.into_iter().partition(|q| q.is_ranked);
        let entry = |id: String, title: String, sub: String, big: bool, click: Option<Click>| {
            col()
                .id(gpui::SharedString::from(id))
                .group("mode")
                .justify_end()
                .rounded(px(12.))
                .bg(ink1())
                .cursor_pointer()
                .hover(|s| s.bg(ink2()))
                .active(|s| s.opacity(0.85))
                .when(big, |d| d.flex_1().h(px(230.)).p(px(26.)).gap(px(6.)))
                .when(!big, |d| d.w(px(196.)).h(px(104.)).p(px(16.)).gap(px(3.)))
                .child(display(title, px(if big { 46. } else { 23. })).text_color(if big { paper_hi() } else { paper() }))
                .child(note(sub))
                .when_some(click, |d, f| d.on_click(f))
        };
        let size = |q: &lcu::types::Queue| {
            if q.maximum_participant_list_size <= 1 {
                "单人".to_string()
            } else {
                format!("最多 {} 人", q.maximum_participant_list_size)
            }
        };
        col()
            .id("modes")
            .size_full()
            .overflow_y_scroll()
            .p(px(36.))
            .gap(px(28.))
            .child(
                col()
                    .gap(px(4.))
                    .child(display("想玩什么", px(40.)))
                    .child(note(model.me.as_ref().map_or(String::new(), |m| format!("{}，欢迎回来", m.name())))),
            )
            .child(row().gap(px(16.)).children(ranked.into_iter().map(|q| {
                let kind = if q.id == 440 { "RANKED_FLEX_SR" } else { "RANKED_SOLO_5x5" };
                let rank = model.ranked.queues.iter().find(|r| r.queue_type == kind);
                let sub = rank.map_or(size(q), |r| format!("{} · {} 胜点", text::rank(&r.tier, &r.division), r.league_points));
                let record = rank.filter(|r| r.wins + r.losses > 0).map(|r| {
                    let games = r.wins + r.losses;
                    col()
                        .absolute()
                        .top(px(26.))
                        .left(px(26.))
                        .right(px(26.))
                        .gap(px(9.))
                        .child(
                            row()
                                .justify_between()
                                .child(note(format!("{} 胜", r.wins)).text_color(celadon()))
                                .child(note(format!("胜率 {}%", r.wins * 100 / games)))
                                .child(note(format!("{} 负", r.losses)).text_color(cinnabar())),
                        )
                        // 一条线分两段，分界处就是胜率
                        .child(
                            row()
                                .gap(px(3.))
                                .h(px(4.))
                                .child(
                                    div().h_full().rounded_full().bg(celadon()).w(gpui::relative(r.wins as f32 / games as f32)),
                                )
                                .child(div().h_full().flex_1().rounded_full().bg(cinnabar())),
                        )
                });
                entry(format!("q{}", q.id), title(q), sub, true, open(Intent::CreateQueue(q.id))).relative().children(record)
            })))
            .child(col().gap(GAP).child(note("其他模式")).child(row().flex_wrap().gap(px(12.)).children(
                rest.into_iter().map(|q| entry(format!("q{}", q.id), title(q), size(q), false, open(Intent::CreateQueue(q.id)))),
            )))
            .child(
                col().gap(GAP).child(note("自定义房间，适合先试一遍选人")).child(
                    row()
                        .gap(px(12.))
                        .child(entry(
                            "draft".into(),
                            "征召".into(),
                            "有禁用和轮流选择".into(),
                            false,
                            open(Intent::CreateCustom { draft: true }),
                        ))
                        .child(entry(
                            "blind".into(),
                            "盲选".into(),
                            "同时选，没有禁用".into(),
                            false,
                            open(Intent::CreateCustom { draft: false }),
                        )),
                ),
            )
            .into_any_element()
    }

    fn member(&self, lobby: &Lobby, m: &LobbyMember, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let me = m.summoner_id == lobby.local_member.summoner_id && !m.is_bot;
        let known = model.summoners.get(&m.summoner_id);
        let name = match known.map(|s| s.name()).filter(|n| !n.is_empty()) {
            Some(n) => n.to_string(),
            None if m.is_bot => "电脑".into(),
            None => m.summoner_name.clone(),
        };
        let wants = |p: &str| text::position(p);
        let places = [wants(&m.first_position_preference), wants(&m.second_position_preference)];
        let places = places.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" / ");
        let kick = lobby.local_member.is_leader && !me && !m.is_bot;
        let id = m.summoner_id;
        col()
            .id(("member", id as u64))
            .group("member")
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(216.))
            .p(px(16.))
            .justify_between()
            .rounded(px(12.))
            .bg(if me { ink2() } else { ink1() })
            .child(pic(store.profile_icon(m.summoner_icon_id), &name, px(64.), px(32.)))
            .child(
                col()
                    .gap(px(3.))
                    .child(display(name, px(20.)).truncate())
                    .child(note(format!("{} 级{}", m.summoner_level, if m.is_leader { " · 房主" } else { "" })))
                    .when(lobby.game_config.show_position_selector, |d| {
                        d.child(note(if places.is_empty() { "还没选位置".into() } else { places }).text_color(if me {
                            paper()
                        } else {
                            celadon()
                        }))
                    }),
            )
            .when(kick, |d| {
                d.child(
                    div().absolute().top(px(8.)).right(px(8.)).invisible().group_hover("member", |s| s.visible()).child(
                        button(("kick", id as u64), "移出", Tone::Quiet, Some(self.act(Intent::Kick(id))))
                            .h(px(26.))
                            .px(px(8.))
                            .text_size(size::TINY),
                    ),
                )
            })
    }

    fn positions(&self, lobby: &Lobby, locked: bool) -> impl IntoElement {
        let me = &lobby.local_member;
        let (first, second) = (me.first_position_preference.clone(), me.second_position_preference.clone());
        let line = |label: &'static str, slot: usize| {
            let (first, second) = (first.clone(), second.clone());
            row().gap(px(8.)).child(note(label).w(px(40.)).flex_none()).children(POSITIONS.map(|p| {
                let on = if slot == 0 { p == first } else { p == second };
                // 首选补位时次选没有意义
                let (a, b) = match slot {
                    0 if p == second => (p.to_string(), first.clone()),
                    0 => (p.to_string(), second.clone()),
                    _ if p == first => (second.clone(), p.to_string()),
                    _ => (first.clone(), p.to_string()),
                };
                row()
                    .id((label, POSITIONS.iter().position(|x| *x == p).unwrap_or(0)))
                    .flex_1()
                    .h(px(if slot == 0 { 64. } else { 48. }))
                    .justify_center()
                    .rounded(RADIUS)
                    .child(display(text::position(p), px(if slot == 0 { 22. } else { 17. })))
                    .map(|d| if on { d.bg(paper()).text_color(ink0()) } else { d.bg(ink1()).text_color(fog()) })
                    .when(!locked, |d| {
                        d.cursor_pointer()
                            .when(!on, |d| d.hover(|s| s.bg(ink2()).text_color(paper())))
                            .on_click(self.act(Intent::Positions(a, b)))
                    })
            }))
        };
        col()
            .gap(px(8.))
            .when(locked, |d| d.opacity(0.5))
            .child(line("首选", 0))
            .child(line("次选", 1).when(first == "FILL", |d| d.opacity(0.35)))
    }

    fn party(&self, lobby: &Lobby, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let config = &lobby.game_config;
        let searching = model.phase == Phase::Matchmaking;
        let punished = model.penalty(store.now()).filter(|p| p.1 > 0).is_some();
        let name = match () {
            _ if config.is_custom => "自定义房间".to_string(),
            _ => model.queues.iter().find(|q| q.id == config.queue_id).map_or(text::queue(config.queue_id).to_string(), title),
        };
        let members: Vec<&LobbyMember> = if config.is_custom {
            config.custom_team100.iter().chain(&config.custom_team200).collect()
        } else {
            lobby.members.iter().collect()
        };
        let max = if config.is_custom { 5 } else { config.max_lobby_size.clamp(1, 5) as usize };
        let waiting: Vec<String> = lobby
            .invitations
            .iter()
            .filter(|i| i.state == "Pending")
            .map(|i| {
                model
                    .friends
                    .iter()
                    .find(|f| f.summoner_id == i.to_summoner_id)
                    .map_or(i.to_summoner_name.clone(), |f| f.display_name().to_string())
            })
            .collect();
        let blocked = lobby.restrictions.first().map(|r| text::restriction(&r.restriction_code));

        let action: AnyElement = if searching {
            let estimate = model.search.as_ref().map_or(0, |s| s.estimated_queue_time as u64);
            row()
                .gap(px(22.))
                .child(self.timer.clone())
                .child(
                    col().gap(px(3.)).child(display("正在匹配", px(20.))).child(note(format!("预计 {}", text::clock(estimate)))),
                )
                .child(div().flex_1())
                .child(hero_button(
                    "cancel",
                    "取消匹配",
                    Tone::Outline,
                    (!model.ops.busy(OpKey::CancelSearch)).then(|| self.act(Intent::CancelSearch)),
                ))
                .into_any_element()
        } else {
            let leader = lobby.local_member.is_leader;
            let hint = match () {
                _ if !leader => "等房主开始",
                _ if blocked.is_some() => blocked.unwrap_or_default(),
                _ if config.is_custom => "只有你一个人也可以进选人，正好用来熟悉界面",
                _ if members.len() == 1 => "可以直接开始，也可以从右边邀请好友",
                _ => "人齐了就开始",
            };
            let ready =
                leader && !punished && !model.ops.busy(OpKey::StartSearch) && (config.is_custom || lobby.can_start_activity);
            let intent = if config.is_custom { Intent::StartCustom } else { Intent::StartSearch };
            row()
                .gap(px(22.))
                .when(punished, |d| d.child(self.penalty.clone()))
                .when(!punished, |d| d.child(div().text_color(if blocked.is_some() { ochre() } else { fog() }).child(hint)))
                .child(div().flex_1())
                .child(hero_button(
                    "start",
                    if config.is_custom { "进入选人" } else { "开始匹配" },
                    Tone::Paper,
                    ready.then(|| self.act(intent)),
                ))
                .into_any_element()
        };
        col()
            .size_full()
            .p(px(36.))
            .gap(px(26.))
            .child(
                row()
                    .items_end()
                    .gap(px(18.))
                    .child(display(name, px(46.)).text_color(paper_hi()))
                    .child(
                        note(if config.is_custom {
                            "召唤师峡谷".to_string()
                        } else {
                            format!("{} / {max} 人", members.len())
                        })
                        .pb(px(8.)),
                    )
                    .child(div().flex_1())
                    .child(button("leave", "换模式", Tone::Outline, (!searching).then(|| self.act(Intent::LeaveLobby)))),
            )
            .child(div().flex().gap(px(12.)).children(members.iter().take(5).map(|m| self.member(lobby, m, cx))).children(
                (members.len()..max).map(|_| {
                    col()
                        .flex_1()
                        .min_w_0()
                        .h(px(216.))
                        .p(px(16.))
                        .items_center()
                        .justify_center()
                        .rounded(px(12.))
                        .border_1()
                        .border_dashed()
                        .border_color(ink3())
                        .child(note("空位").text_color(mist()))
                }),
            ))
            .when(!waiting.is_empty(), |d| d.child(note(format!("已邀请，等待回应：{}", waiting.join("、"))).text_color(ochre())))
            .when(config.show_position_selector, |d| d.child(self.positions(lobby, searching)))
            .child(div().flex_1())
            .child(
                panel()
                    .rounded(px(12.))
                    .px(px(26.))
                    .h(px(104.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .font_weight(FontWeight::NORMAL)
                    .child(action),
            )
            .into_any_element()
    }
}

/// 后台给的名字各区不一，常见模式用固定叫法。
fn title(q: &lcu::types::Queue) -> String {
    match text::queue(q.id) {
        "其他模式" => {
            if q.short_name.is_empty() {
                q.name.clone()
            } else {
                q.short_name.clone()
            }
        }
        known => known.into(),
    }
}

impl Render for LobbyView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lobby = self.store.read(cx).model.lobby.clone();
        match &lobby {
            Some(l) => self.party(l, cx),
            None => self.modes(cx),
        }
    }
}
