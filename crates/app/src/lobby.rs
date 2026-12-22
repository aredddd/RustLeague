//! 大厅：选模式、组队、选位置、排队。

use flow::{Intent, OpKey, Phase};
use gpui::{
    AnyElement, Context, Div, Entity, IntoElement, Render, Stateful, Window, div, linear_color_stop, linear_gradient, prelude::*,
    px, relative,
};
use lcu::types::{Lobby, LobbyMember, Queue};

use crate::{
    art,
    store::{Look, Store},
    text,
    theme::*,
    ticker::Ticker,
    widgets::*,
};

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
                    loud(text::clock(seconds), px(64.)).text_color(snow_hi()).into_any_element()
                })
            })
        });
        let penalty = cx.new(|cx| {
            Ticker::new(store.clone(), cx, |s| {
                let (why, left) = s.model.penalty(s.now()).filter(|p| p.1 > 0)?;
                Some(
                    row()
                        .gap(px(14.))
                        .child(bold(text::clock(left), px(34.)).text_color(warn()))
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
        let store = self.store.read(cx);
        let model = &store.model;
        let busy = model.ops.busy(OpKey::CreateLobby);
        let mut queues: Vec<_> =
            model.queues.iter().filter(|q| q.is_visible && !q.is_custom && q.queue_availability == "Available").collect();
        queues.sort_by_key(|q| (FAVOURITES.iter().position(|&f| f == q.id).unwrap_or(99), q.id));
        let open = |intent: Intent| if busy { None } else { Some(self.act(intent)) };
        let (ranked, rest): (Vec<_>, Vec<_>) = queues.into_iter().partition(|q| q.is_ranked);
        // 模式多的时候每行最多五张
        let per = rest.len().clamp(1, 5);
        let empty = ranked.is_empty() && rest.is_empty();
        col()
            .id("modes")
            .size_full()
            .overflow_y_scroll()
            .px(EDGE)
            .pt(px(18.))
            .pb(px(24.))
            .gap(px(14.))
            .when(empty, |d| {
                d.child(
                    col().flex_1().justify_center().items_center().gap(px(8.)).child(bold("现在没有开放的模式", px(22.))).child(
                        note(if model.queues.is_empty() {
                            "正在向客户端读取…"
                        } else {
                            "可能在维护，稍后再看看"
                        }),
                    ),
                )
            })
            .when(!ranked.is_empty(), |d| {
                d.child(div().flex().flex_grow(1.).flex_basis(px(300.)).min_h(px(250.)).gap(px(14.)).children(ranked.iter().map(
                    |q| {
                        let kind = if q.id == 440 { "RANKED_FLEX_SR" } else { "RANKED_SOLO_5x5" };
                        self.ranked_poster(store, q, kind, open(Intent::CreateQueue(q.id)))
                    },
                )))
            })
            .children(rest.chunks(per).map(|line| {
                div()
                    .flex()
                    .flex_grow(1.)
                    .flex_basis(px(220.))
                    .min_h(px(170.))
                    .gap(px(14.))
                    .children(line.iter().map(|q| {
                        poster(
                            store,
                            format!("q{}", q.id),
                            &art::mode(q.id, &q.game_mode, q.map_id),
                            open(Intent::CreateQueue(q.id)),
                        )
                        .children(art::emblem(q.id, &q.game_mode, q.map_id).and_then(|p| {
                            match store.thumb(&p) {
                                Look::Ready(i) => Some(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .pb(px(58.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(gpui::img(i).size(px(104.))),
                                ),
                                _ => None,
                            }
                        }))
                        .child(
                            col()
                                .absolute()
                                .left(px(18.))
                                .right(px(18.))
                                .bottom(px(14.))
                                .gap(px(1.))
                                .child(bold(title(q), px(21.)).truncate().text_color(snow_hi()))
                                .child(note(text::pitch(q.id)).truncate()),
                        )
                    }))
                    // 最后一行不满时补空位，海报宽度保持一致
                    .children((line.len()..per).map(|_| div().flex_1()))
            }))
            .child(
                row()
                    .flex_none()
                    .h(px(56.))
                    .px(px(18.))
                    .gap(px(10.))
                    .rounded(RADIUS)
                    .bg(glass())
                    .child(bold("自定义房间", px(15.)))
                    .child(note("一个人也能进选人，适合先熟悉界面").flex_1())
                    .child(button("draft", "征召", Tone::Outline, open(Intent::CreateCustom { draft: true })))
                    .child(button("blind", "盲选", Tone::Outline, open(Intent::CreateCustom { draft: false }))),
            )
            .into_any_element()
    }

    fn ranked_poster(&self, store: &Store, q: &Queue, kind: &str, click: Option<Click>) -> Stateful<Div> {
        let rank = store.model.ranked.queues.iter().find(|r| r.queue_type == kind);
        let tier = rank.map_or("", |r| r.tier.as_str());
        let games = rank.map_or(0, |r| r.wins + r.losses);
        poster(store, format!("q{}", q.id), &art::mode(q.id, &q.game_mode, q.map_id), click).child(
            row()
                .absolute()
                .left(px(20.))
                .right(px(20.))
                .bottom(px(16.))
                .items_end()
                .gap(px(14.))
                .child(crest(store, tier, px(84.)))
                .child(
                    col().flex_1().min_w_0().child(loud(title(q), px(42.)).text_color(snow_hi())).child(
                        match rank.filter(|r| !matches!(r.tier.as_str(), "" | "NONE")) {
                            Some(r) => row()
                                .gap(px(10.))
                                .child(bold(text::rank(&r.tier, &r.division), px(15.)).text_color(tier_color(&r.tier)))
                                .child(bold(format!("{} 胜点", r.league_points), px(15.))),
                            None => row().child(note("还没有段位，打几局就会定级")),
                        },
                    ),
                )
                .when(games > 0, |d| {
                    let r = rank.expect("有场次就有段位数据");
                    d.child(
                        col()
                            .items_end()
                            .child(bold(format!("{}%", r.wins * 100 / games), px(22.)))
                            .child(note(format!("{} 胜 {} 负", r.wins, r.losses))),
                    )
                }),
        )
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
        let places = [&m.first_position_preference, &m.second_position_preference]
            .into_iter()
            .filter(|p| !text::position(p).is_empty())
            .cloned()
            .collect::<Vec<_>>();
        let kick = lobby.local_member.is_leader && !me && !m.is_bot;
        let id = m.summoner_id;
        // 头像铺满上半张牌，往下化进底色；自己那张底边是金的
        let face = match store.profile_icon(m.summoner_icon_id) {
            Look::Ready(i) => Some(cover(i).rounded_t(RADIUS)),
            _ => None,
        };
        let tint = if me { gold() } else { ally() };
        slot()
            .id(("member", id as u64))
            .group("member")
            .bg(ink1())
            .shadow_lg()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(176.))
                    .rounded_t(RADIUS)
                    .overflow_hidden()
                    .bg(ink2())
                    .when(face.is_none(), |d| d.flex().justify_center().pt(px(24.)).child(stone(&name, px(110.), fog())))
                    .children(face)
                    .child(fade_up(ink1(), 0., 0.6)),
            )
            .child(div().absolute().left_0().right_0().bottom_0().h(px(3.)).rounded_b(RADIUS).bg(tint))
            .child(
                col()
                    .absolute()
                    .left(px(14.))
                    .right(px(14.))
                    .bottom(px(16.))
                    .gap(px(1.))
                    .child(bold(name, px(18.)).truncate().text_color(snow_hi()))
                    .child(note(format!("{} 级{}", m.summoner_level, if m.is_leader { "，房主" } else { "" })))
                    .when(lobby.game_config.show_position_selector, |d| {
                        d.child(row().h(px(26.)).pt(px(6.)).gap(px(10.)).map(|d| match places.is_empty() {
                            true => d.child(note("还没选位置").text_color(warn())),
                            false => d.children(places.iter().map(|p| {
                                row()
                                    .gap(px(5.))
                                    .child(lane(p, px(18.), if me { gold() } else { snow() }))
                                    .child(note(text::position(p)))
                            })),
                        }))
                    }),
            )
            .when(kick, |d| {
                d.child(
                    div().absolute().top(px(6.)).right(px(6.)).invisible().group_hover("member", |s| s.visible()).child(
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
            row().gap(px(4.)).child(note(label).w(px(34.)).flex_none()).children(POSITIONS.map(|p| {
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
                    .h(px(38.))
                    .px(px(11.))
                    .gap(px(7.))
                    .rounded(RADIUS_S)
                    .text_size(px(13.))
                    .child(lane(p, px(18.), if on { gold() } else { fog() }))
                    .child(text::position(p))
                    .map(|d| if on { d.bg(ink3()).text_color(snow_hi()) } else { d.text_color(fog()) })
                    .when(!locked, |d| {
                        d.cursor_pointer()
                            .when(!on, |d| d.hover(|s| s.bg(ink2()).text_color(snow())))
                            .on_click(self.act(Intent::Positions(a, b)))
                    })
            }))
        };
        col()
            .flex_none()
            .gap(px(4.))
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
        let queue = model.queues.iter().find(|q| q.id == config.queue_id);
        let name = match () {
            _ if config.is_custom => "自定义房间".to_string(),
            _ => queue.map_or(text::queue(config.queue_id).to_string(), title),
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
        let leader = lobby.local_member.is_leader;
        let kind = match config.queue_id {
            420 => "RANKED_SOLO_5x5",
            440 => "RANKED_FLEX_SR",
            _ => "",
        };
        let rank = model.ranked.queues.iter().find(|r| r.queue_type == kind);

        let start = {
            let ready =
                leader && !punished && !model.ops.busy(OpKey::StartSearch) && (config.is_custom || lobby.can_start_activity);
            let intent = if config.is_custom { Intent::StartCustom } else { Intent::StartSearch };
            let label = if config.is_custom { "进入选人" } else { "开始匹配" };
            hero_button("start", label, Tone::Gold, ready.then(|| self.act(intent))).w(px(300.)).h(px(84.)).text_size(px(38.))
        };
        // 按钮左边只说一句：为什么不能开始，或者现在该做什么
        let hint = match () {
            _ if !leader => ("等房主开始", fog()),
            _ if blocked.is_some() => (blocked.unwrap_or_default(), warn()),
            _ if config.is_custom => ("人不齐也能进选人", fog()),
            _ if members.len() < max => ("现在就能开始，也可以先从右边邀请好友", fog()),
            _ => ("人齐了", fog()),
        };
        let deck = row().flex_none().min_h(px(116.)).px(EDGE).py(px(16.)).gap(px(24.)).bg(glass()).map(|d| {
            if searching {
                let estimate = model.search.as_ref().map_or(0, |s| s.estimated_queue_time as u64);
                d.child(self.timer.clone())
                    .child(
                        col()
                            .flex_1()
                            .gap(px(2.))
                            .child(bold("正在找对手", px(18.)))
                            .child(note(format!("预计 {}，找到后会弹到最前面，由你点接受", text::clock(estimate)))),
                    )
                    .child(
                        hero_button(
                            "cancel",
                            "取消匹配",
                            Tone::Outline,
                            (!model.ops.busy(OpKey::CancelSearch)).then(|| self.act(Intent::CancelSearch)),
                        )
                        .w(px(300.))
                        .h(px(84.)),
                    )
            } else {
                d.when(config.show_position_selector, |d| d.child(self.positions(lobby, searching)))
                    .child(div().flex_1().min_w_0().flex().justify_end().text_right().map(|d| {
                        if punished { d.child(self.penalty.clone()) } else { d.child(div().text_color(hint.1).child(hint.0)) }
                    }))
                    .child(start)
            }
        });
        col()
            .size_full()
            .child(
                row()
                    .items_start()
                    .px(EDGE)
                    .pt(px(26.))
                    .gap(px(18.))
                    .when(!kind.is_empty(), |d| d.child(crest(store, rank.map_or("", |r| &r.tier), px(92.))))
                    .child(
                        col().flex_1().min_w_0().child(loud(name, px(68.)).truncate().text_color(snow_hi())).child(
                            match rank.filter(|r| !matches!(r.tier.as_str(), "" | "NONE")) {
                                Some(r) => row()
                                    .gap(px(12.))
                                    .child(bold(text::rank(&r.tier, &r.division), px(17.)).text_color(tier_color(&r.tier)))
                                    .child(bold(format!("{} 胜点", r.league_points), px(17.)))
                                    .child(note(format!("{} 胜 {} 负", r.wins, r.losses))),
                                None if config.is_custom => row().child(note("召唤师峡谷")),
                                None => row().child(note(text::pitch(config.queue_id))),
                            },
                        ),
                    )
                    .child(
                        button("leave", "换模式", Tone::Outline, (!searching).then(|| self.act(Intent::LeaveLobby))).bg(glass()),
                    ),
            )
            .child(div().flex_1())
            .when(!waiting.is_empty(), |d| {
                d.child(note(format!("已邀请，等待回应：{}", waiting.join("、"))).px(EDGE).pb(px(10.)).text_color(warn()))
            })
            .child(
                div()
                    .flex()
                    .px(EDGE)
                    .pb(px(20.))
                    .gap(px(12.))
                    .children(members.iter().take(5).map(|m| self.member(lobby, m, cx)))
                    .children((members.len()..max).map(|_| {
                        slot()
                            .justify_center()
                            .bg(alpha(ink0(), 0.45))
                            .border_1()
                            .border_dashed()
                            .border_color(alpha(fog(), 0.3))
                            .child(bold("+", px(34.)).text_color(alpha(fog(), 0.6)))
                            .child(note("从右边邀请好友"))
                    })),
            )
            .child(deck)
            .into_any_element()
    }
}

/// 房间里的一个位置，竖着的一张牌。
fn slot() -> Div {
    col().relative().w(px(192.)).min_w_0().flex_shrink(1.).h(px(262.)).gap(px(2.)).items_center().rounded(RADIUS)
}

/// 模式海报：真实画面铺满，悬停时提亮并描金边。
fn poster(store: &Store, id: String, paths: &[String], click: Option<Click>) -> Stateful<Div> {
    let look = store.poster(paths);
    let missing = matches!(look, Look::Missing);
    div()
        .id(gpui::SharedString::from(id))
        .group("poster")
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .rounded(RADIUS)
        .overflow_hidden()
        .bg(linear_gradient(160., linear_color_stop(ink3(), 0.), linear_color_stop(ink1(), 0.8)))
        .when_some(if let Look::Ready(i) = look { Some(i) } else { None }, |d, i| {
            // 这张是横幅拼图，右边三分之一是黑边，只取左边
            let wide = paths[0].ends_with("tutorial-modal-landscape.png");
            d.child(cover(i).rounded(RADIUS).when(wide, |d| d.w(relative(1.6))))
        })
        // 一张图都取不到时，用放大的峡谷示意图垫底
        .when(missing, |d| {
            d.child(div().absolute().inset_0().pb(px(60.)).flex().items_center().justify_center().child(lane(
                "FILL",
                px(120.),
                gpui::Rgba { a: 0.16, ..fog() },
            )))
        })
        .child(fade_up(ink0(), 0., 0.5))
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(RADIUS)
                .border_1()
                .border_color(alpha(fog(), 0.22))
                .group_hover("poster", |s| s.border_2().border_color(gold()).bg(alpha(snow_hi(), 0.06))),
        )
        .map(|d| match click {
            Some(f) => d.cursor_pointer().active(|s| s.opacity(0.85)).on_click(f),
            None => d.opacity(0.6),
        })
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
