//! 大厅：选模式、组队、选位置、排队。

use std::time::Duration;

use flow::{Hall, Intent, OpKey, Phase};
use gpui::{
    Animation, AnimationExt, AnyElement, Context, Div, Entity, IntoElement, Render, Stateful, Styled, Window, div,
    ease_out_quint, linear_color_stop, linear_gradient, prelude::*, px, relative,
};
use lcu::types::{Lobby, LobbyMember, Queue};

use crate::{
    art,
    insight::{Insight, Switch},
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
    insight: Entity<Insight>,
    /// 两个开关上次画出来的样子
    switches: [bool; 2],
    timer: Entity<Ticker>,
    penalty: Entity<Ticker>,
}

impl LobbyView {
    pub fn new(store: Entity<Store>, insight: Entity<Insight>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        cx.observe(&insight, |this: &mut Self, insight, cx| {
            let now = switches(insight.read(cx));
            if now != this.switches {
                this.switches = now;
                cx.notify();
            }
        })
        .detach();
        let known = switches(insight.read(cx));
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
                Some(row().gap(px(14.)).child(bold(text::clock(left), px(34.)).text_color(warn())).child(why).into_any_element())
            })
        });
        Self { store, insight, switches: known, timer, penalty }
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }

    /// 自动接受和自动再来一局。选模式和房间里都在，开没开一眼看得见。
    fn toggles(&self) -> Div {
        row().flex_none().gap(px(8.)).children(Switch::ALL.into_iter().zip(self.switches).map(|(which, on)| {
            let insight = self.insight.clone();
            row()
                .id(which.label())
                .h(px(40.))
                .px(px(12.))
                .gap(px(9.))
                .rounded(RADIUS_S)
                .cursor_pointer()
                .hover(|s| s.bg(ink2()))
                .text_size(px(14.))
                .whitespace_nowrap()
                .text_color(if on { snow_hi() } else { fog() })
                .child(
                    row()
                        .w(px(34.))
                        .h(px(18.))
                        .p(px(2.))
                        .rounded_full()
                        .bg(if on { gold() } else { ink3() })
                        .when(on, |d| d.justify_end())
                        .child(div().size(px(14.)).rounded_full().bg(if on { gold_ink() } else { fog() })),
                )
                .child(which.label())
                .on_click(move |_, _, cx| insight.update(cx, |i, cx| i.toggle(which, cx)))
        }))
    }

    fn modes(&self, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let mut queues: Vec<_> =
            model.queues.iter().filter(|q| q.is_visible && !q.is_custom && q.queue_availability == "Available").collect();
        queues.sort_by_key(|q| (FAVOURITES.iter().position(|&f| f == q.id).unwrap_or(99), q.id));
        let open = |intent: Intent| Some(self.act(intent));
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
                    col()
                        .flex_1()
                        .justify_center()
                        .items_center()
                        .child(bold(if model.queues.is_empty() { "正在读取模式…" } else { "现在没有开放的模式" }, px(22.))),
                )
            })
            .when(!ranked.is_empty(), |d| {
                d.child(div().flex().flex_grow(1.).flex_basis(px(300.)).min_h(px(250.)).gap(px(14.)).children(
                    ranked.iter().enumerate().map(|(i, q)| {
                        let kind = if q.id == 440 { "RANKED_FLEX_SR" } else { "RANKED_SOLO_5x5" };
                        rise("ranked", i, self.ranked_poster(store, q, kind, open(Intent::CreateQueue(q.id))))
                    }),
                ))
            })
            .children(rest.chunks(per).enumerate().map(|(n, line)| {
                div()
                    .flex()
                    .flex_grow(1.)
                    .flex_basis(px(220.))
                    .min_h(px(170.))
                    .gap(px(14.))
                    .children(line.iter().enumerate().map(|(i, q)| {
                        let card = poster(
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
                                .child(bold(title(q), px(24.)).truncate().text_color(snow_hi())),
                        );
                        rise("mode", 1 + n * per + i, card)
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
                    .child(self.toggles())
                    .child(div().flex_1())
                    .child(bold("自定义房间", px(15.)))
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
                            None => row().child(note("未定级")),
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

    fn member(&self, lobby: &Lobby, m: &LobbyMember, entering: bool, cx: &Context<Self>) -> Stateful<Div> {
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
                            true if entering => d,
                            true => d.child(note("未选位置").text_color(warn())),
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

    fn party(&self, lobby: &Lobby, entering: bool, cx: &Context<Self>) -> AnyElement {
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
            let ready = !entering
                && leader
                && !punished
                && !model.ops.busy(OpKey::StartSearch)
                && (config.is_custom || lobby.can_start_activity);
            let intent = if config.is_custom { Intent::StartCustom } else { Intent::StartSearch };
            let label = match () {
                _ if entering => "正在进入…",
                _ if !leader => "等待房主",
                _ if config.is_custom => "进入选人",
                _ => "开始匹配",
            };
            hero_button("start", label, Tone::Gold, ready.then(|| self.act(intent))).w(px(300.)).h(px(84.)).text_size(px(38.))
        };
        let deck = row()
            .relative()
            .flex_none()
            .min_h(px(116.))
            .px(EDGE)
            .py(px(16.))
            .gap(px(24.))
            .bg(glass())
            .when(entering, |d| d.child(glide()))
            .map(|d| {
                if searching {
                    let estimate = model.search.as_ref().map_or(0, |s| s.estimated_queue_time as u64);
                    d.child(self.timer.clone())
                        .child(
                            col()
                                .flex_1()
                                .gap(px(2.))
                                .child(bold("正在匹配", px(18.)))
                                .child(note(format!("预计 {}", text::clock(estimate)))),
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
                    d.when(config.show_position_selector, |d| d.child(self.positions(lobby, searching || entering)))
                        .child(div().flex_1().min_w_0().flex().justify_end().text_right().map(|d| match blocked {
                            _ if punished => d.child(self.penalty.clone()),
                            Some(why) => d.child(div().text_color(warn()).child(why)),
                            None => d,
                        }))
                        .child(start)
                }
            });
        col()
            .size_full()
            .child(rise(
                "title",
                0,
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
                                None if !kind.is_empty() => row().child(note("未定级")),
                                None => row(),
                            },
                        ),
                    )
                    .child(self.toggles().rounded(RADIUS_S).bg(glass()))
                    .child(
                        button("leave", "换模式", Tone::Outline, (!searching && !entering).then(|| self.act(Intent::LeaveLobby)))
                            .h(px(40.))
                            .bg(glass()),
                    ),
            ))
            .child(div().flex_1())
            .when(!waiting.is_empty(), |d| {
                d.child(note(format!("已邀请：{}", waiting.join("、"))).px(EDGE).pb(px(10.)).text_color(warn()))
            })
            .child(
                div()
                    .flex()
                    .px(EDGE)
                    .pb(px(20.))
                    .gap(px(12.))
                    .children(
                        members.iter().take(5).enumerate().map(|(i, m)| rise("seat", i, self.member(lobby, m, entering, cx))),
                    )
                    .children((members.len()..max).map(|i| {
                        // 点空位就把光标放进好友搜索框
                        let store = self.store.clone();
                        let hole = slot()
                            .id(("empty", i))
                            .cursor_pointer()
                            .hover(|s| s.bg(alpha(ink2(), 0.7)).border_color(fog()))
                            .on_click(move |_, _, cx| store.update(cx, |s, cx| s.seek_friend(cx)))
                            .justify_center()
                            .bg(alpha(ink0(), 0.45))
                            .border_1()
                            .border_dashed()
                            .border_color(alpha(fog(), 0.3))
                            .child(bold("+", px(48.)).text_color(alpha(fog(), 0.7)));
                        rise("hole", i, hole)
                    })),
            )
            .child(rise("deck", 0, deck))
            .into_any_element()
    }
}

fn switches(insight: &Insight) -> [bool; 2] {
    let mut settings = insight.auto.settings;
    Switch::ALL.map(|s| *s.of(&mut settings))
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

/// 换页时依次升上来，第 `nth` 个晚一点到。只播一次。
fn rise<E: Styled + IntoElement + 'static>(id: &'static str, nth: usize, element: E) -> impl IntoElement {
    let total = 260. + 45. * nth as f32;
    let late = 45. * nth as f32 / total;
    element.with_animation((id, nth), Animation::new(Duration::from_millis(total as u64)).with_max_fps(60.), move |e, t| {
        let t = ease_out_quint()(((t - late) / (1. - late)).clamp(0., 1.));
        e.opacity(t).top(px((1. - t) * 28.))
    })
}

/// 房间还在建：按钮上方一道来回走的金线。真房间一到就撤掉。
fn glide() -> impl IntoElement {
    div().absolute().top_0().left_0().right_0().h(px(2.)).overflow_hidden().child(
        div()
            .absolute()
            .top_0()
            .h_full()
            .w(relative(0.3))
            .bg(linear_gradient(90., linear_color_stop(alpha(gold(), 0.), 0.), linear_color_stop(gold(), 1.)))
            .with_animation("entering", Animation::new(Duration::from_millis(1_100)).repeat().with_max_fps(30.), |d, t| {
                d.left(relative(t * 1.3 - 0.3))
            }),
    )
}

impl Render for LobbyView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = &self.store.read(cx).model;
        match (model.hall(), &model.lobby) {
            (Hall::Entering(sketch), _) => self.party(&sketch, true, cx),
            (Hall::Party, Some(lobby)) => self.party(lobby, false, cx),
            _ => self.modes(cx),
        }
    }
}
