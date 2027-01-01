//! 大厅：选模式、组队、选位置、排队。

use std::{
    collections::BTreeSet,
    sync::{Mutex, OnceLock},
    time::Duration,
};

use flow::{Hall, Intent, OpKey, Phase, TftSlot};
use gpui::{
    Animation, AnimationExt, AnyElement, Context, Div, Entity, IntoElement, Render, Stateful, Styled, Window, div,
    ease_out_quint, linear_color_stop, linear_gradient, prelude::*, px, relative,
};
use lcu::types::{Lobby, LobbyMember, Queue};

use crate::{
    art,
    icons::{Icon, icon, named},
    insight::{Insight, Switch},
    store::{Look, Store},
    text,
    theme::*,
    ticker::Ticker,
    widgets::*,
};

/// 常玩的排前面，其余按编号。
const FAVOURITES: [i64; 11] = [420, 440, 400, 450, 2400, 480, 1100, 1090, 1160, 1130, 1700];
const POSITIONS: [&str; 6] = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY", "FILL"];
/// 自定义 / 训练模式添加电脑时轮换使用的常见英雄编号
const BOT_CHAMPIONS: [i64; 10] = [1, 22, 86, 18, 99, 11, 54, 12, 17, 21];

pub struct LobbyView {
    store: Entity<Store>,
    insight: Entity<Insight>,
    /// 两个开关上次画出来的样子
    switches: [bool; 2],
    /// 用户在大厅手动隐藏的模式编号
    hidden: BTreeSet<i64>,
    /// 是否展开已隐藏模式列表
    show_hidden: bool,
    /// 云顶之弈房间正在切换的装扮分类
    tft_picker: Option<TftSlot>,
    timer: Entity<Ticker>,
    penalty: Entity<Ticker>,
}

impl LobbyView {
    pub fn new(store: Entity<Store>, insight: Entity<Insight>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this: &mut Self, store, cx| {
            let model = &store.read(cx).model;
            let in_tft = model.lobby.as_ref().is_some_and(|l| l.game_config.game_mode == "TFT");
            if !in_tft || model.phase == Phase::Matchmaking {
                this.tft_picker = None;
            }
            cx.notify();
        })
        .detach();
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
        let hidden = load_hidden();
        Self { store, insight, switches: known, hidden, show_hidden: false, tft_picker: None, timer, penalty }
    }

    /// 展开云顶之弈装扮选择抽屉（截图与测试共用）。
    pub fn open_tft_picker(&mut self, slot: TftSlot, cx: &mut Context<Self>) {
        self.tft_picker = Some(slot);
        cx.notify();
    }

    fn hide_mode(&mut self, queue_id: i64, cx: &mut Context<Self>) {
        if self.hidden.insert(queue_id) {
            save_hidden(&self.hidden);
            cx.notify();
        }
    }

    fn unhide_mode(&mut self, queue_id: i64, cx: &mut Context<Self>) {
        if self.hidden.remove(&queue_id) {
            if self.hidden.is_empty() {
                self.show_hidden = false;
            }
            save_hidden(&self.hidden);
            cx.notify();
        }
    }

    fn restore_all_modes(&mut self, cx: &mut Context<Self>) {
        self.hidden.clear();
        self.show_hidden = false;
        save_hidden(&self.hidden);
        cx.notify();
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
        let mut all_queues: Vec<_> =
            model.queues.iter().filter(|q| q.is_visible && !q.is_custom && q.queue_availability == "Available").collect();
        all_queues.sort_by_key(|q| (FAVOURITES.iter().position(|&f| f == q.id).unwrap_or(99), q.id));
        let hidden_queues: Vec<_> = all_queues.iter().copied().filter(|q| self.hidden.contains(&q.id)).collect();
        let queues: Vec<_> = all_queues.iter().copied().filter(|q| !self.hidden.contains(&q.id)).collect();
        let open = |intent: Intent| Some(self.act(intent));
        let (ranked, rest): (Vec<_>, Vec<_>) = queues.into_iter().partition(|q| q.is_ranked);
        // 模式多的时候每行最多五张
        let per = rest.len().clamp(1, 5);
        let empty = ranked.is_empty() && rest.is_empty();
        let can_hide = all_queues.len().saturating_sub(hidden_queues.len()) > 1;
        let hide_btn = |id: i64| {
            let click = cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                crate::sound::play(crate::sound::Sound::Click);
                this.hide_mode(id, cx);
            });
            let btn = row()
                .id(("hide-mode", id as u64))
                .size(px(28.))
                .justify_center()
                .rounded(RADIUS_S)
                .bg(alpha(ink0(), 0.72))
                .border_1()
                .border_color(alpha(snow(), 0.14))
                .cursor_pointer()
                .hover(|s| s.bg(ink2()).border_color(fog()))
                .child(icon(Icon::Hide, px(14.), fog()))
                .on_click(click);
            div()
                .absolute()
                .top(px(10.))
                .right(px(10.))
                .invisible()
                .group_hover("poster", |s| s.visible())
                .child(named(btn, "隐藏模式"))
        };
        col()
            .id("modes")
            .size_full()
            .overflow_y_scroll()
            .px(EDGE)
            .pt(px(18.))
            .pb(px(24.))
            .gap(px(14.))
            .when(empty, |d| {
                let restore = (!hidden_queues.is_empty()).then(|| {
                    button(
                        "restore-empty",
                        "恢复全部模式",
                        Tone::Gold,
                        Some(Box::new(cx.listener(|this, _, _, cx| this.restore_all_modes(cx)))),
                    )
                });
                d.child(
                    col()
                        .flex_1()
                        .justify_center()
                        .items_center()
                        .gap(px(14.))
                        .child(bold(
                            if model.queues.is_empty() {
                                "正在读取模式…"
                            } else if !hidden_queues.is_empty() {
                                "模式已全部隐藏"
                            } else {
                                "现在没有开放的模式"
                            },
                            px(22.),
                        ))
                        .children(restore),
                )
            })
            .when(!ranked.is_empty(), |d| {
                d.child(div().flex().flex_grow(1.).flex_basis(px(280.)).min_h(px(230.)).gap(px(14.)).children(
                    ranked.iter().enumerate().map(|(i, q)| {
                        let kind = text::rank_queue(q.id);
                        let card = self
                            .ranked_poster(store, q, kind, open(Intent::CreateQueue(q.id)))
                            .when(can_hide, |d| d.child(hide_btn(q.id)));
                        rise("ranked", i, card)
                    }),
                ))
            })
            .children(rest.chunks(per).enumerate().map(|(n, line)| {
                div()
                    .flex()
                    .flex_grow(1.)
                    .flex_basis(px(210.))
                    .min_h(px(165.))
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
                        .when(can_hide, |d| d.child(hide_btn(q.id)))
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
            .when(self.show_hidden && !hidden_queues.is_empty(), |d| {
                d.child(
                    row()
                        .flex_none()
                        .flex_wrap()
                        .px(px(16.))
                        .py(px(10.))
                        .gap(px(8.))
                        .rounded(RADIUS)
                        .bg(glass())
                        .border_1()
                        .border_color(alpha(snow(), 0.08))
                        .child(note("已隐藏").pr(px(4.)))
                        .children(hidden_queues.iter().map(|q| {
                            let id = q.id;
                            button(
                                ("unhide", id as u64),
                                format!("+ {}", title(q)),
                                Tone::Outline,
                                Some(Box::new(cx.listener(move |this, _, _, cx| this.unhide_mode(id, cx)))),
                            )
                            .h(px(30.))
                            .px(px(12.))
                            .text_size(px(13.))
                        }))
                        .child(div().flex_1())
                        .child(
                            button(
                                "unhide-all",
                                "全部显示",
                                Tone::Quiet,
                                Some(Box::new(cx.listener(|this, _, _, cx| this.restore_all_modes(cx)))),
                            )
                            .h(px(30.)),
                        ),
                )
            })
            .child(
                row()
                    .flex_none()
                    .h(px(56.))
                    .px(px(18.))
                    .gap(px(10.))
                    .rounded(RADIUS)
                    .bg(glass())
                    .border_1()
                    .border_color(alpha(snow(), 0.08))
                    .child(self.toggles())
                    .when(!hidden_queues.is_empty(), |d| {
                        let label = format!("已隐藏 {}", hidden_queues.len());
                        let click = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                            this.show_hidden = !this.show_hidden;
                            cx.notify();
                        });
                        d.child(chip("toggle-hidden", label, self.show_hidden, Box::new(click)).h(px(32.)))
                    })
                    .child(div().flex_1())
                    .child(button("practice", "训练模式", Tone::Gold, open(Intent::CreatePractice)))
                    .child(div().w(px(1.)).h(px(22.)).bg(alpha(snow(), 0.12)).mx(px(4.)))
                    .child(note("自定义").pr(px(2.)))
                    .child(button("draft", "征召", Tone::Outline, open(Intent::CreateCustom { draft: true })))
                    .child(button("blind", "盲选", Tone::Outline, open(Intent::CreateCustom { draft: false })))
                    .child(button("custom-aram", "大乱斗", Tone::Outline, open(Intent::CreateCustomAram))),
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
        let remove_bot = lobby.local_member.is_leader && m.is_bot && !m.summoner_internal_name.is_empty();
        let bot_name = m.summoner_internal_name.clone();
        let id = m.summoner_id;
        // 头像铺满上半张牌，往下化进底色；自己那张底边是金的
        let face = if m.is_bot && m.bot_champion_id > 0 {
            store.champion_icon(m.bot_champion_id).map(|i| cover(i).rounded_t(RADIUS))
        } else {
            match store.profile_icon(m.summoner_icon_id) {
                Look::Ready(i) => Some(cover(i).rounded_t(RADIUS)),
                _ => None,
            }
        };
        let label = if m.is_bot {
            match model.champion_name(m.bot_champion_id) {
                "" => name.clone(),
                c => format!("{c}（电脑）"),
            }
        } else {
            name.clone()
        };
        let tint = if me { gold() } else { ally() };
        slot()
            .id(("member", if m.is_bot { m.bot_champion_id as u64 + 10_000 } else { id as u64 }))
            .group("member")
            .bg(ink1())
            .border_1()
            .border_color(alpha(if me { gold() } else { snow() }, if me { 0.25 } else { 0.08 }))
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
                    .when(face.is_none(), |d| d.flex().justify_center().pt(px(24.)).child(stone(&label, px(110.), fog())))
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
                    .child(bold(label, px(18.)).truncate().text_color(snow_hi()))
                    .child(note(if m.is_bot {
                        "中等电脑".into()
                    } else {
                        format!("{} 级{}", m.summoner_level, if m.is_leader { "，房主" } else { "" })
                    }))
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
            .when(remove_bot, |d| {
                d.child(
                    div().absolute().top(px(6.)).right(px(6.)).invisible().group_hover("member", |s| s.visible()).child(
                        button(
                            gpui::SharedString::from(format!("rm-bot-{bot_name}")),
                            "移除",
                            Tone::Quiet,
                            Some(self.act(Intent::RemoveBot(bot_name))),
                        )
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

    fn tft_slots(&self, store: &Store, cx: &Context<Self>) -> impl IntoElement {
        let tft = &store.model.tft;
        row().flex_none().gap(px(10.)).children(TftSlot::ALL.map(|slot| {
            let open = self.tft_picker == Some(slot);
            let item = tft.equipped(slot);
            let name = item.map(|c| c.name.as_str()).filter(|n| !n.is_empty()).unwrap_or("默认");
            let stars = item.map(|c| c.level).filter(|&l| l > 0);
            let icon_look = item.map_or(Look::Missing, |c| store.thumb(&c.loadouts_icon));
            row()
                .id(("tft-slot", slot.index()))
                .w(px(186.))
                .h(px(64.))
                .px(px(10.))
                .gap(px(10.))
                .rounded(RADIUS)
                .cursor_pointer()
                .bg(if open { ink2().into() } else { alpha(ink1(), 0.86) })
                .border_1()
                .border_color(if open { gold().into() } else { alpha(snow(), 0.10) })
                .hover(|s| s.bg(ink2()).border_color(if open { gold().into() } else { alpha(snow(), 0.22) }))
                .child(pic(icon_look, name, px(44.), RADIUS_S))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(
                            row()
                                .gap(px(6.))
                                .child(note(slot.label()).text_size(px(11.)))
                                .children(stars.map(|l| div().text_size(px(11.)).text_color(gold()).child(format!("★{l}")))),
                        )
                        .child(bold(name.to_string(), px(14.)).truncate().text_color(snow_hi())),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    crate::sound::play(crate::sound::Sound::Click);
                    this.tft_picker = if this.tft_picker == Some(slot) { None } else { Some(slot) };
                    cx.notify();
                }))
        }))
    }

    fn tft_drawer(&self, store: &Store, slot: TftSlot, cx: &Context<Self>) -> impl IntoElement {
        let tft = &store.model.tft;
        let items = tft.owned_items(slot);
        let selected = tft.selected(slot);
        let busy = store.model.ops.busy(OpKey::TftCosmetic(slot));
        let loading = tft.loading(slot);
        col()
            .id("tft-drawer")
            .occlude()
            .absolute()
            .left(EDGE)
            .right(EDGE)
            .bottom(px(126.))
            .max_h(px(340.))
            .p(px(16.))
            .gap(px(12.))
            .rounded(RADIUS)
            .bg(alpha(ink0(), 0.94))
            .border_1()
            .border_color(alpha(snow(), 0.12))
            .shadow_lg()
            .child(
                row()
                    .flex_none()
                    .gap(px(8.))
                    .children(TftSlot::ALL.map(|which| {
                        let click = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                            crate::sound::play(crate::sound::Sound::Click);
                            this.tft_picker = Some(which);
                            cx.notify();
                        });
                        chip(("tft-tab", which.index()), which.label(), which == slot, Box::new(click)).h(px(34.))
                    }))
                    .child(note(format!("{}", items.len())).pl(px(4.)))
                    .child(div().flex_1())
                    .child(
                        button(
                            "tft-close",
                            "×",
                            Tone::Quiet,
                            Some(Box::new(cx.listener(|this, _, _, cx| {
                                this.tft_picker = None;
                                cx.notify();
                            }))),
                        )
                        .h(px(32.))
                        .px(px(12.)),
                    ),
            )
            .child(div().id("tft-grid").flex_1().min_h(px(110.)).overflow_y_scroll().child(if items.is_empty() {
                row().h(px(110.)).justify_center().child(note(if loading { "正在读取…" } else { "暂无装扮" }))
            } else {
                row().flex_wrap().items_start().gap(px(10.)).children(items.into_iter().map(|item| {
                    let id = item.item_id;
                    let on = selected == Some(id);
                    let clickable = !on && !busy;
                    let image = match store.thumb(&item.loadouts_icon) {
                        Look::Ready(i) => Some(i),
                        _ => None,
                    };
                    col()
                        .id(("tft-item", id as u64))
                        .w(px(132.))
                        .p(px(6.))
                        .gap(px(6.))
                        .rounded(RADIUS_S)
                        .bg(if on { ink2() } else { ink1() })
                        .border(px(if on { 2. } else { 1. }))
                        .border_color(if on { gold().into() } else { alpha(snow(), 0.08) })
                        .when(clickable, |d| {
                            d.cursor_pointer()
                                .hover(|s| s.bg(ink2()).border_color(snow()))
                                .on_click(self.act(Intent::EquipTft { slot, item_id: id }))
                        })
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .h(px(74.))
                                .rounded(px(6.))
                                .bg(ink2())
                                .overflow_hidden()
                                .when(image.is_none(), |d| {
                                    d.flex().items_center().justify_center().child(stone(&item.name, px(36.), fog()))
                                })
                                .children(image.map(|i| cover(i).rounded(px(6.))))
                                .when(item.level > 0, |d| {
                                    d.child(
                                        div()
                                            .absolute()
                                            .right(px(5.))
                                            .bottom(px(5.))
                                            .px(px(5.))
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(alpha(ink0(), 0.82))
                                            .text_size(px(11.))
                                            .text_color(gold())
                                            .child(format!("★{}", item.level)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(if on { snow_hi() } else { snow() })
                                .child(item.name.clone()),
                        )
                }))
            }))
    }

    fn party(&self, lobby: &Lobby, entering: bool, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let config = &lobby.game_config;
        let searching = model.phase == Phase::Matchmaking;
        let punished = model.penalty(store.now()).filter(|p| p.1 > 0).is_some();
        let queue = model.queues.iter().find(|q| q.id == config.queue_id);
        let name = match () {
            _ if config.game_mode == "PRACTICETOOL" => "训练模式".to_string(),
            _ if config.is_custom && config.game_mode == "ARAM" => "自定义大乱斗".to_string(),
            _ if config.is_custom => "自定义房间".to_string(),
            _ => queue.map_or(text::queue(config.queue_id).to_string(), title),
        };
        let members: Vec<&LobbyMember> = if config.is_custom {
            config.custom_team100.iter().chain(&config.custom_team200).collect()
        } else {
            lobby.members.iter().collect()
        };
        let max = if config.is_custom { 5 } else { config.max_lobby_size.clamp(1, 8) as usize };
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
        let kind = text::rank_queue(config.queue_id);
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
                _ if config.game_mode == "PRACTICETOOL" => "开始训练",
                _ if config.is_custom => "进入选人",
                _ => "开始匹配",
            };
            hero_button("start", label, Tone::Gold, ready.then(|| self.act(intent))).w(px(300.)).h(px(84.)).text_size(px(38.))
        };
        let tft = config.game_mode == "TFT";
        let drawer = self.tft_picker.filter(|_| tft && !searching && !entering);
        let deck = row()
            .relative()
            .flex_none()
            .min_h(px(116.))
            .px(EDGE)
            .py(px(16.))
            .gap(px(24.))
            .bg(glass())
            .border_t_1()
            .border_color(alpha(snow(), 0.08))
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
                        .when(tft && !entering, |d| d.child(self.tft_slots(store, cx)))
                        .when(config.is_custom && !entering, |d| {
                            let used: Vec<i64> = members.iter().map(|m| m.bot_champion_id).collect();
                            let next_bot = BOT_CHAMPIONS.iter().copied().find(|c| !used.contains(c)).unwrap_or(1);
                            let busy_bot = model.ops.busy(OpKey::AddBot);
                            let busy_swap = model.ops.busy(OpKey::SwitchTeams);
                            let team1_full = config.custom_team100.len() >= 5;
                            let team2_full = config.custom_team200.len() >= 5;
                            d.child(
                                row()
                                    .gap(px(8.))
                                    .child(button(
                                        "switch-teams",
                                        "换边",
                                        Tone::Outline,
                                        (!busy_swap).then(|| self.act(Intent::SwitchTeams)),
                                    ))
                                    .when(leader, |d| {
                                        d.child(button(
                                            "add-bot-blue",
                                            "+ 蓝队电脑",
                                            Tone::Outline,
                                            (!busy_bot && !team1_full)
                                                .then(|| self.act(Intent::AddBot { team: 100, champion: next_bot })),
                                        ))
                                        .child(button(
                                            "add-bot-red",
                                            "+ 红队电脑",
                                            Tone::Outline,
                                            (!busy_bot && !team2_full)
                                                .then(|| self.act(Intent::AddBot { team: 200, champion: next_bot })),
                                        ))
                                    }),
                            )
                        })
                        .child(div().flex_1().min_w_0().flex().justify_end().text_right().map(|d| match blocked {
                            _ if punished => d.child(self.penalty.clone()),
                            Some(why) => d.child(div().text_color(warn()).child(why)),
                            None => d,
                        }))
                        .child(start)
                }
            });
        let roster: AnyElement = if config.is_custom {
            let team_row = |label: &'static str, tint, list: &[LobbyMember]| {
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .child(
                        row().gap(px(8.)).child(bold(label, px(15.)).text_color(tint)).child(note(format!("{} / 5", list.len()))),
                    )
                    .child(
                        col()
                            .gap(px(6.))
                            .children(list.iter().enumerate().map(|(i, m)| {
                                let me = m.summoner_id == lobby.local_member.summoner_id && !m.is_bot;
                                let known = model.summoners.get(&m.summoner_id);
                                let who = if m.is_bot {
                                    match model.champion_name(m.bot_champion_id) {
                                        "" => "电脑".into(),
                                        c => format!("{c} · 电脑"),
                                    }
                                } else {
                                    known
                                        .map(|s| s.name().to_string())
                                        .filter(|n| !n.is_empty())
                                        .unwrap_or_else(|| m.summoner_name.clone())
                                };
                                let remove_bot = leader && m.is_bot && !m.summoner_internal_name.is_empty();
                                let bot_key = m.summoner_internal_name.clone();
                                let kick = leader && !me && !m.is_bot;
                                let sid = m.summoner_id;
                                row()
                                    .id((label, i))
                                    .h(px(48.))
                                    .px(px(12.))
                                    .gap(px(10.))
                                    .rounded(RADIUS)
                                    .bg(alpha(ink1(), 0.9))
                                    .border_1()
                                    .border_color(alpha(if me { gold() } else { snow() }, if me { 0.4 } else { 0.08 }))
                                    .child(if m.is_bot && m.bot_champion_id > 0 {
                                        face(store, m.bot_champion_id, px(32.), RADIUS_S)
                                    } else {
                                        pic(store.profile_icon(m.summoner_icon_id), &who, px(32.), RADIUS_S)
                                    })
                                    .child(
                                        col()
                                            .flex_1()
                                            .min_w_0()
                                            .child(bold(who, px(14.)).truncate().text_color(if me { snow_hi() } else { snow() }))
                                            .child(note(if m.is_bot {
                                                "中等".into()
                                            } else if m.is_leader {
                                                format!("{} 级 · 房主", m.summoner_level)
                                            } else {
                                                format!("{} 级", m.summoner_level)
                                            })),
                                    )
                                    .when(remove_bot, |d| {
                                        d.child(
                                            button(
                                                gpui::SharedString::from(format!("rm-{label}-{i}")),
                                                "移除",
                                                Tone::Quiet,
                                                Some(self.act(Intent::RemoveBot(bot_key))),
                                            )
                                            .h(px(26.))
                                            .px(px(8.))
                                            .text_size(size::TINY),
                                        )
                                    })
                                    .when(kick, |d| {
                                        d.child(
                                            button(
                                                ("kick-c", sid as u64),
                                                "移出",
                                                Tone::Quiet,
                                                Some(self.act(Intent::Kick(sid))),
                                            )
                                            .h(px(26.))
                                            .px(px(8.))
                                            .text_size(size::TINY),
                                        )
                                    })
                            }))
                            .children((list.len()..5).map(|_| {
                                row()
                                    .h(px(48.))
                                    .px(px(12.))
                                    .rounded(RADIUS)
                                    .bg(alpha(ink0(), 0.35))
                                    .border_1()
                                    .border_dashed()
                                    .border_color(alpha(fog(), 0.18))
                                    .child(note("空位").text_color(mist()))
                            })),
                    )
            };
            div()
                .flex()
                .px(EDGE)
                .pb(px(20.))
                .gap(px(18.))
                .child(team_row("蓝队", ally(), &config.custom_team100))
                .child(team_row("红队", foe(), &config.custom_team200))
                .into_any_element()
        } else {
            div()
                .flex()
                .px(EDGE)
                .pb(px(20.))
                .gap(px(12.))
                .children(members.iter().take(max).enumerate().map(|(i, m)| rise("seat", i, self.member(lobby, m, entering, cx))))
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
                }))
                .into_any_element()
        };
        col()
            .relative()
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
                    .child(col().flex_1().min_w_0().child(loud(name, px(68.)).truncate().text_color(snow_hi())).child(
                        match rank.filter(|r| !matches!(r.tier.as_str(), "" | "NONE")) {
                            Some(r) => {
                                let games = r.wins + r.losses;
                                let rate = (games > 0).then(|| format!("{} 场 · {}%", games, r.wins * 100 / games));
                                row()
                                    .gap(px(12.))
                                    .child(bold(text::rank(&r.tier, &r.division), px(17.)).text_color(tier_color(&r.tier)))
                                    .child(bold(format!("{} 胜点", r.league_points), px(17.)))
                                    .when(games > 0, |d| d.child(note(format!("{} 胜 {} 负", r.wins, r.losses))))
                                    .children(rate.map(|t| bold(t, px(15.)).text_color(snow())))
                            }
                            None if !kind.is_empty() => row().child(note("未定级")),
                            None => row(),
                        },
                    ))
                    .child(self.toggles().rounded(RADIUS_S).bg(glass()).border_1().border_color(alpha(snow(), 0.08)))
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
            .child(roster)
            .child(rise("deck", 0, deck))
            .children(drawer.map(|slot| self.tft_drawer(store, slot, cx)))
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
            Some(f) => d.cursor_pointer().active(|s| s.opacity(0.85)).on_click(move |e, w, cx| {
                crate::sound::play(crate::sound::Sound::Click);
                f(e, w, cx);
            }),
            None => d.opacity(0.6),
        })
}

fn hidden_file() -> std::path::PathBuf {
    crate::diag::path().with_file_name(crate::diag::HIDDEN_MODES)
}

static HIDDEN_CACHE: OnceLock<Mutex<BTreeSet<i64>>> = OnceLock::new();

fn load_hidden() -> BTreeSet<i64> {
    if cfg!(test) || cfg!(feature = "shots") {
        return BTreeSet::new();
    }
    HIDDEN_CACHE
        .get_or_init(|| {
            let set = std::fs::read(hidden_file())
                .ok()
                .and_then(|bytes| serde_json::from_slice::<BTreeSet<i64>>(&bytes).ok())
                .unwrap_or_default();
            Mutex::new(set)
        })
        .lock()
        .unwrap()
        .clone()
}

fn save_hidden(hidden: &BTreeSet<i64>) {
    if cfg!(test) || cfg!(feature = "shots") {
        return;
    }
    if let Some(cache) = HIDDEN_CACHE.get() {
        *cache.lock().unwrap() = hidden.clone();
    }
    if let Ok(text) = serde_json::to_string(hidden) {
        let _ = std::fs::write(hidden_file(), text);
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
