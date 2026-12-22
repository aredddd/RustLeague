//! 选人界面。左边己方与聊天，中间选择，右边敌方与我的配置，顶部倒计时与禁用。

use std::time::Duration;

use flow::{
    Form, Intent, OpKey, OpState, Stage,
    champ::{Acting, Seat, Swap, SwapState},
};
use gpui::{
    Animation, AnimationExt, AnyElement, Context, Div, Entity, Focusable, IntoElement, Pixels, Render, Rgba, SharedString,
    UniformListScrollHandle, Window, div, prelude::*, px, relative, uniform_list,
};

use crate::{
    chat::ChatBox,
    input::{InputEvent, TextInput},
    runes::RuneEditor,
    store::Store,
    text,
    theme::*,
    widgets::*,
};

/// 双方座位等高对齐，一眼能对上楼层。
const SEAT_MIN: f32 = 78.;
const SEAT_MAX: f32 = 118.;
/// 左下聊天与右下配置等高，两列底边对齐。
const FOOT: f32 = 150.;
/// 顶部一条的高度，倒计时叠在它正中。
pub const HEAD: Pixels = px(96.);

const ROLES: [(&str, &str); 7] = [
    ("", "全部"),
    ("fighter", "战士"),
    ("tank", "坦克"),
    ("assassin", "刺客"),
    ("mage", "法师"),
    ("marksman", "射手"),
    ("support", "辅助"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Picker {
    Spell(usize),
    Page,
}

pub struct ChampSelect {
    store: Entity<Store>,
    search: Entity<TextInput>,
    chat: Entity<ChatBox>,
    pub runes: Option<Entity<RuneEditor>>,
    role: &'static str,
    show_all: bool,
    picker: Option<Picker>,
    confirm_quit: bool,
    scroll: UniformListScrollHandle,
}

impl ChampSelect {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("搜英雄：名字、称号或拼音首字母", cx));
        cx.observe(&store, |this, store, cx| {
            // 离开选人后清掉这一局的临时状态
            if store.read(cx).model.board.is_none() {
                this.picker = None;
                this.confirm_quit = false;
                this.runes = None;
                this.role = "";
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&search, |this, _, event, cx| {
            if *event == InputEvent::Changed {
                this.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
            }
            cx.notify();
        })
        .detach();
        let chat = cx.new(|cx| ChatBox::room(store.clone(), cx));
        Self {
            store,
            search,
            chat,
            runes: None,
            role: "",
            show_all: false,
            picker: None,
            confirm_quit: false,
            scroll: UniformListScrollHandle::new(),
        }
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }

    /// 打开符文编辑（快捷入口与截图工具共用）。
    pub fn open_runes(&mut self, page: i64, cx: &mut Context<Self>) {
        self.picker = None;
        let store = self.store.clone();
        let editor = cx.new(|cx| RuneEditor::new(store, page, cx));
        cx.subscribe(&editor, |this, _, _: &crate::runes::Closed, cx| {
            this.runes = None;
            cx.notify();
        })
        .detach();
        self.runes = Some(editor);
        cx.notify();
    }

    // ------------------------------------------------------------ 顶部

    fn header(&self, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let board = store.model.board.as_ref().expect("只在选人时渲染");
        let bans = |ids: &[i64], ally: bool| {
            let slots = board.ban_slots.clamp(0, 5);
            let line = row().gap(px(6.)).children((0..slots).map(|i| {
                let id = ids.get(i).copied();
                div()
                    .relative()
                    .child(champion(store, id.unwrap_or(0), px(38.)).when(id.is_some(), |d| d.opacity(0.45)))
                    .when(id.is_some(), |d| {
                        d.child(div().absolute().left(px(4.)).right(px(4.)).top(px(18.)).h(px(2.)).bg(cinnabar()))
                    })
            }));
            col().gap(px(6.)).when(!ally, |d| d.items_end()).child(note(if ally { "己方禁用" } else { "敌方禁用" })).child(line)
        };
        row()
            .h(HEAD)
            .flex_none()
            .px(PAD)
            .justify_between()
            // 大乱斗没有禁用环节，不留空标题
            .when(board.ban_slots > 0, |d| {
                d.child(bans(&board.ally_bans, true).w(px(300.))).child(bans(&board.enemy_bans, false).w(px(300.)))
            })
    }

    // ------------------------------------------------------------ 座位

    fn ally(&self, seat: &Seat, height: f32, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let banning = seat.acting == Some(Acting::Ban);
        let picking = seat.acting == Some(Acting::Pick);
        let bg = if picking || seat.me { ink2() } else { ink1() };
        let image = (seat.champion > 0).then(|| store.champion_tile(seat.champion, seat.skin)).flatten();
        let name = match store.model.champion_name(seat.champion) {
            // 己方同时禁用时，别人的预选比“正在禁用”更有用，所以只有自己这一行换成禁用状态
            _ if banning && seat.me && seat.ban_hover > 0 => format!("禁用 {}", store.model.champion_name(seat.ban_hover)),
            _ if banning && seat.me => "选一个禁用".into(),
            "" if picking => "正在选择".into(),
            "" => "未选择".into(),
            n => n.to_string(),
        };
        let player = if seat.name.is_empty() { format!("{} 楼队友", seat.floor) } else { seat.name.clone() };
        let position = text::position(&seat.position);
        div()
            .relative()
            .flex_none()
            .h(px(height))
            .rounded(RADIUS)
            .bg(bg)
            .overflow_hidden()
            .children(image.map(|a| art(a, bg, px(180.), true, if seat.intent { 0.6 } else { 0. })))
            .when(picking, |d| d.border_1().border_color(paper()))
            .when(banning && seat.me, |d| d.border_1().border_color(cinnabar()))
            .when(seat.me, |d| {
                d.child(div().absolute().left_0().top(px(10.)).bottom(px(10.)).w(px(3.)).rounded_full().bg(paper()))
            })
            .child(
                row()
                    .relative()
                    .size_full()
                    .pl(px(16.))
                    .pr(px(10.))
                    .gap(px(12.))
                    .child(
                        col()
                            .w(px(30.))
                            .items_center()
                            .child(display(seat.floor.to_string(), px(26.)).text_color(if seat.me { paper() } else { mist() }))
                            .child(note(position)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(display(name, px(19.)).truncate().text_color(match () {
                                _ if banning && seat.me => cinnabar_hi(),
                                _ if seat.locked || picking => paper(),
                                _ => fog(),
                            }))
                            .child(
                                row()
                                    .gap(px(6.))
                                    .text_size(size::TINY)
                                    .text_color(fog())
                                    .child(div().truncate().child(player))
                                    .when(seat.intent, |d| {
                                        d.child(div().flex_none().text_color(mist()).child(if picking {
                                            "未锁定"
                                        } else {
                                            "预选"
                                        }))
                                    })
                                    .when(banning && !seat.me, |d| {
                                        let text = if seat.ban_hover > 0 {
                                            format!("想禁{}", store.model.champion_name(seat.ban_hover))
                                        } else {
                                            "禁用中".into()
                                        };
                                        d.child(div().flex_none().text_color(cinnabar_hi()).child(text))
                                    })
                                    .when(seat.autofilled, |d| d.child(div().flex_none().text_color(ochre()).child("补位"))),
                            )
                            .when(!seat.swaps.is_empty(), |d| {
                                d.child(row().gap(px(4.)).pt(px(1.)).children(seat.swaps.iter().map(|s| self.swap(s, cx))))
                            }),
                    )
                    .child(col().gap(px(4.)).children(seat.spells.iter().filter(|&&s| s > 0).map(|&s| spell(store, s, px(22.))))),
            )
    }

    fn swap(&self, swap: &Swap, cx: &Context<Self>) -> AnyElement {
        let busy = self.store.read(cx).model.ops.busy(OpKey::Swap(swap.id));
        let kind = swap.kind.label();
        let small = |id: SharedString, label: String, color: Rgba, verb: &'static str| {
            row()
                .id(id)
                .h(px(20.))
                .px(px(6.))
                .rounded(px(4.))
                .bg(alpha(ink0(), 0.72))
                .text_size(px(11.))
                .text_color(color)
                .whitespace_nowrap()
                .when(busy, |d| d.opacity(0.5))
                .cursor_pointer()
                .hover(|s| s.bg(ink3()))
                .child(label)
                .on_click(self.act(Intent::Swap { kind: swap.kind, id: swap.id, verb }))
        };
        let id = |v: &str| SharedString::from(format!("swap-{}-{v}", swap.id));
        match swap.state {
            SwapState::Available => small(id("r"), kind.into(), fog(), "request").into_any_element(),
            SwapState::Sent => small(id("c"), format!("等待回应 · 取消{kind}"), ochre(), "cancel").into_any_element(),
            SwapState::Received => row()
                .gap(px(4.))
                .child(small(id("a"), format!("同意{kind}"), celadon(), "accept"))
                .child(small(id("d"), "拒绝".into(), cinnabar_hi(), "decline"))
                .into_any_element(),
            SwapState::Busy => note("对方正在交换").into_any_element(),
        }
    }

    fn enemy(&self, seat: &Seat, height: f32, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let image = (seat.champion > 0).then(|| store.champion_tile(seat.champion, seat.skin)).flatten();
        let picking = seat.acting == Some(Acting::Pick);
        let label = match store.model.champion_name(seat.champion) {
            "" if seat.acting == Some(Acting::Ban) => "正在禁用",
            "" if picking => "正在选择",
            "" => "未亮出",
            n => n,
        };
        div()
            .relative()
            .flex_none()
            .h(px(height))
            .rounded(RADIUS)
            .bg(ink1())
            .overflow_hidden()
            .children(image.map(|a| art(a, ink1(), px(160.), false, 0.)))
            .when(picking, |d| d.border_1().border_color(alpha(cinnabar(), 0.7)))
            .child(
                row()
                    .relative()
                    .size_full()
                    .px(px(14.))
                    .justify_end()
                    .gap(px(10.))
                    .child(display(label.to_string(), px(17.)).text_color(if seat.locked { paper() } else { mist() }))
                    .child(display(seat.floor.to_string(), px(20.)).text_color(mist())),
            )
    }

    // ------------------------------------------------------------ 中间：选英雄

    fn candidates(&self, cx: &Context<Self>) -> Vec<i64> {
        let model = &self.store.read(cx).model;
        let query = self.search.read(cx).text().trim().to_lowercase();
        let board = model.board.as_ref();
        let banning = board.and_then(|b| b.my_action.as_ref()).is_some_and(|a| a.kind == "ban");
        let pool = if banning { &model.bannable } else { &model.pickable };
        let mut list: Vec<_> = model
            .champions
            .values()
            .filter(|c| c.id > 0 && (self.show_all || pool.contains(&c.id)))
            .filter(|c| self.role.is_empty() || c.roles.iter().any(|r| r == self.role))
            .filter(|c| query.is_empty() || crate::search::matches(c, &query))
            .collect();
        list.sort_by(|a, b| a.alias.cmp(&b.alias));
        list.into_iter().map(|c| c.id).collect()
    }

    fn picker_panel(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let list = self.candidates(cx);
        let roles = row().gap(px(2.)).children(ROLES.map(|(key, label)| {
            chip(
                label,
                label,
                self.role == key,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.role = key;
                    this.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
                    cx.notify();
                })),
            )
        }));
        let focused = self.search.focus_handle(cx).is_focused(window);
        let search = row()
            .h(px(34.))
            .flex_1()
            .min_w(px(150.))
            .px(px(12.))
            .rounded(RADIUS_S)
            .bg(ink2())
            .border_1()
            .border_color(if focused { mist() } else { ink2() })
            .text_size(size::BODY)
            .child(self.search.clone());
        let toggle = chip(
            "show-all",
            "含未拥有",
            self.show_all,
            Box::new(cx.listener(|this, _, _, cx| {
                this.show_all = !this.show_all;
                cx.notify();
            })),
        );

        // 列数随窗口宽度变化：两侧固定宽度，剩下的给格子
        let width = f32::from(window.viewport_size().width) - 300. - 276. - 4. * 20. - 24.;
        let columns = (width / 84.).floor().max(4.) as usize;
        let rows = list.len().div_ceil(columns);
        let grid: AnyElement = if list.is_empty() {
            col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .child(display("没有符合条件的英雄", px(20.)).text_color(fog()))
                .child(note("换个关键词，或者打开“含未拥有”"))
                .into_any_element()
        } else {
            let (this, scroll) = (cx.entity(), self.scroll.clone());
            uniform_list("champions", rows, move |range, _, cx| {
                this.update(cx, |this, cx| {
                    range
                        .map(|r| {
                            row().w_full().pb(px(8.)).children((0..columns).map(|c| {
                                div().flex_1().min_w_0().children(list.get(r * columns + c).map(|&id| this.cell(id, cx)))
                            }))
                        })
                        .collect()
                })
            })
            .track_scroll(&scroll)
            .flex_1()
            .into_any_element()
        };
        col().size_full().gap(GAP).child(row().gap(GAP).child(search).child(roles).child(toggle)).child(grid).into_any_element()
    }

    fn cell(&self, id: i64, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let board = model.board.as_ref();
        let selected = model.selected() == Some(id);
        let taken = board.is_some_and(|b| b.taken(id));
        let banned = board.is_some_and(|b| b.ally_bans.contains(&id) || b.enemy_bans.contains(&id));
        let wanted = board.is_some_and(|b| b.wanted_by_ally(id)) && !taken;
        let can = model.can_pick(id);
        let banning = board.is_some_and(|b| b.stage == Stage::MyBan);
        let ring = if banning { cinnabar() } else { paper() };
        col()
            .id(("champion", id as u64))
            .group("cell")
            .items_center()
            .gap(px(5.))
            .when(can, |d| d.cursor_pointer().on_click(self.act(Intent::Hover(id))))
            .child(
                div()
                    .relative()
                    .p(px(3.))
                    .rounded(px(9.))
                    .border_2()
                    .border_color(if selected { alpha(ring, 1.) } else { alpha(ring, 0.) })
                    .when(can && !selected, |d| d.group_hover("cell", |s| s.border_color(mist())))
                    .child(champion(store, id, px(58.)).when(!can, |d| d.opacity(0.22)))
                    .when(banned, |d| d.child(div().absolute().left(px(8.)).right(px(8.)).top(px(32.)).h(px(2.)).bg(cinnabar())))
                    .when(wanted, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom(px(3.))
                                .right(px(3.))
                                .px(px(4.))
                                .rounded(px(3.))
                                .bg(celadon())
                                .text_size(px(10.))
                                .text_color(ink0())
                                .child("队友"),
                        )
                    }),
            )
            .child(
                div()
                    .max_w(px(80.))
                    .truncate()
                    .text_size(px(11.))
                    .text_color(if selected {
                        paper()
                    } else if can {
                        fog()
                    } else {
                        mist()
                    })
                    .child(model.champion_name(id).to_string()),
            )
    }

    // ------------------------------------------------------------ 中间：大乱斗的卡片与备战席

    /// 发到手的几张英雄卡片。点一下高亮，提交在底部操作条。
    fn cards_panel(&self, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let waiting = model.cards.is_empty();
        let faces: Vec<AnyElement> = if waiting {
            (0..3).map(|_| div().flex_1().h_full().rounded(RADIUS).bg(ink1()).into_any_element()).collect()
        } else {
            model
                .cards
                .iter()
                .map(|&id| {
                    let on = model.selected() == Some(id);
                    let can = model.can_pick(id);
                    let title = model.champions.get(&id).map(|c| c.description.clone()).unwrap_or_default();
                    div()
                        .id(("card", id as u64))
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .rounded(RADIUS)
                        .overflow_hidden()
                        .bg(ink1())
                        .border_2()
                        .border_color(if on { paper() } else { ink3() })
                        .children(store.champion_tile(id, 0).map(|i| cover(i).rounded(RADIUS)))
                        .child(fade_up(ink0(), 0.05, 0.5))
                        .child(
                            col()
                                .absolute()
                                .left(px(18.))
                                .right(px(18.))
                                .bottom(px(16.))
                                .gap(px(2.))
                                .child(note(title).truncate())
                                .child(display(model.champion_name(id).to_string(), px(28.)).truncate().text_color(paper_hi())),
                        )
                        .when(on, |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(12.))
                                    .right(px(12.))
                                    .px(px(10.))
                                    .py(px(3.))
                                    .rounded(RADIUS_S)
                                    .bg(paper())
                                    .text_size(px(12.))
                                    .text_color(ink0())
                                    .child("已点中"),
                            )
                        })
                        .when(can, |d| {
                            d.cursor_pointer()
                                .when(!on, |d| d.hover(|s| s.border_color(mist())))
                                .on_click(self.act(Intent::Hover(id)))
                        })
                        .into_any_element()
                })
                .collect()
        };
        col()
            .size_full()
            .gap(GAP)
            .child(
                row()
                    .items_end()
                    .justify_between()
                    .child(display(if waiting { "正在读取发给你的英雄…" } else { "从这几张里选一个" }, px(24.)))
                    .child(note("没选的会放进备战席，之后还能换")),
            )
            .child(div().flex().flex_1().min_h_0().max_h(px(460.)).gap(GAP).children(faces))
            .into_any_element()
    }

    /// 备战席一排。不能换的压暗，并说明为什么。
    fn bench(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let store = self.store.read(cx);
        let model = &store.model;
        let (session, board) = (model.session.as_ref()?, model.board.as_ref()?);
        if !session.bench_enabled {
            return None;
        }
        let busy = model.bench_busy();
        let chosen = board.my_action.is_none() && board.me().is_some_and(|m| m.champion > 0);
        let hint = match () {
            _ if busy => "正在换…",
            _ if session.bench_champions.is_empty() => "还空着，大家没选的英雄会放到这里",
            _ if !chosen => "先选定自己的英雄，才能来换",
            _ if board.form == Form::Cards && board.stage != Stage::Finalizing => "现在只能换自己那几张，全员选定后都能换",
            _ => "点头像直接换",
        };
        let rerolls = model.rerolls();
        Some(
            panel()
                .flex()
                .items_center()
                .flex_none()
                .min_h(px(68.))
                .px(px(14.))
                .py(px(10.))
                .gap(px(14.))
                .child(display("备战席", px(17.)).flex_none())
                .child(row().flex_wrap().flex_1().min_w_0().gap(px(8.)).children(session.bench_champions.iter().map(|b| {
                    let id = b.champion_id;
                    let open = model.bench_open(id) && !busy;
                    champion(store, id, px(46.))
                        .id(("bench", id as u64))
                        .when(!open, |d| d.opacity(0.35))
                        .when(open, |d| d.cursor_pointer().hover(|s| s.opacity(0.75)).on_click(self.act(Intent::Bench(id))))
                })))
                .child(note(hint).flex_none())
                .when(rerolls > 0, |d| {
                    let ready = chosen && !model.ops.busy(OpKey::Reroll);
                    d.child(button(
                        "reroll",
                        format!("重随（剩 {rerolls} 次）"),
                        Tone::Outline,
                        ready.then(|| self.act(Intent::Reroll)),
                    ))
                })
                .into_any_element(),
        )
    }

    /// 这里选不了时的退路：说清原因，一键切回官方界面。
    fn way_out(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let store = self.store.read(cx);
        let why = store.model.trouble(store.now())?;
        let opening = store.model.ops.busy(OpKey::LaunchUx) || store.model.ops.busy(OpKey::ShowUx);
        Some(
            row()
                .flex_none()
                .gap(px(18.))
                .p(px(18.))
                .rounded(RADIUS)
                .border_1()
                .border_color(ochre())
                .bg(alpha(ochre(), 0.1))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(4.))
                        .child(display("请到官方界面里选", px(24.)).text_color(ochre()))
                        .child(note(format!("{why}。倒计时还在走，切过去选完再回来就行"))),
                )
                .child(hero_button(
                    "way-out",
                    if opening { "正在打开…" } else { "切回官方界面" },
                    Tone::Paper,
                    (!opening).then(|| self.act(Intent::HandBack)),
                ))
                .into_any_element(),
        )
    }

    /// 锁定后：中间换成大图与皮肤选择。
    fn skin_panel(&self, me: &Seat, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let skins = &store.model.skins;
        let current = skins.iter().find(|s| s.id == me.skin || s.child_skins.iter().any(|c| c.id == me.skin)).or(skins.first());
        let splash = current.and_then(|s| store.picture(&s.splash_path));
        let title = current.map_or(store.model.champion_name(me.champion).to_string(), |s| s.name.clone());
        col()
            .size_full()
            .gap(GAP)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .rounded(RADIUS)
                    .overflow_hidden()
                    .bg(ink1())
                    .children(splash.map(|s| cover(s).rounded(RADIUS)))
                    .child(fade_up(ink0(), 0.0, 0.45))
                    .child(
                        col()
                            .absolute()
                            .left(px(28.))
                            .bottom(px(22.))
                            .gap(px(4.))
                            .child(display(title, px(38.)).text_color(paper_hi()))
                            .child(note(match text::position(&me.position) {
                                "" => "已选定".to_string(),
                                p => format!("{p} · 已锁定"),
                            })),
                    ),
            )
            .child(row().id("skins").gap(px(8.)).flex_none().overflow_x_scroll().children(skins.iter().map(|s| {
                let on = current.is_some_and(|c| c.id == s.id);
                let usable = s.unlocked && !s.disabled;
                col()
                    .id(("skin", s.id as u64))
                    .flex_none()
                    .w(px(104.))
                    .gap(px(5.))
                    .child(
                        div().p(px(3.)).rounded(px(9.)).border_2().border_color(alpha(paper(), if on { 1. } else { 0. })).child(
                            pic(store.thumb(&s.tile_path), &s.name, px(94.), px(6.)).h(px(62.)).when(!usable, |d| d.opacity(0.3)),
                        ),
                    )
                    .child(
                        div()
                            .px(px(4.))
                            .truncate()
                            .text_size(px(11.))
                            .text_color(if on { paper() } else { fog() })
                            .child(if usable { s.name.clone() } else { "未拥有".into() }),
                    )
                    .when(usable && !on, |d| d.cursor_pointer().hover(|s| s.opacity(0.8)).on_click(self.act(Intent::Skin(s.id))))
            })))
            .into_any_element()
    }

    // ------------------------------------------------------------ 底部操作条

    fn action_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let board = model.board.as_ref().expect("只在选人时渲染");
        let selected = model.selected().unwrap_or(0);
        let name = model.champion_name(selected).to_string();
        let banning = board.stage == Stage::MyBan;
        let locked = board.me().is_some_and(|m| m.locked) && board.my_action.is_none();
        let state = board.my_action.as_ref().and_then(|a| model.ops.state(OpKey::CompleteAction(a.id)));

        let (title, hint, tint): (String, SharedString, Rgba) = match board.stage {
            _ if locked && board.form != Form::Grid => {
                ("已选定".into(), "还能和备战席交换，也可以调整皮肤和技能".into(), paper())
            }
            _ if locked => ("已锁定".into(), "可以继续调整皮肤、符文和召唤师技能".into(), paper()),
            Stage::Planning if selected > 0 => (name.clone(), "已亮给队友，之后仍可更换".into(), paper()),
            Stage::Planning => ("亮出你想玩的英雄".into(), "队友会看到，不会锁定".into(), paper()),
            Stage::MyBan if board.wanted_by_ally(selected) => (name.clone(), "注意：有队友想玩这个英雄".into(), ochre()),
            Stage::MyBan if selected > 0 => (name.clone(), "确认后本局双方都不能使用".into(), paper()),
            Stage::MyBan => ("选一个英雄禁用".into(), "轮到你了".into(), paper()),
            Stage::MyPick if selected > 0 && board.taken(selected) => {
                (name.clone(), "已被禁用或选走，请换一个".into(), cinnabar_hi())
            }
            Stage::MyPick if board.form == Form::Cards && selected > 0 => {
                (name.clone(), "点右边按钮确定，没选的会进备战席".into(), paper())
            }
            Stage::MyPick if board.form == Form::Cards => ("先点一张卡片".into(), "点了只是高亮，确定后才提交".into(), paper()),
            Stage::MyPick if selected > 0 => (name.clone(), "确认后不能反悔".into(), paper()),
            Stage::MyPick => ("选择你的英雄".into(), "轮到你了".into(), paper()),
            _ if selected > 0 => (name.clone(), "预选中，还没轮到你".into(), paper()),
            _ => ("还没轮到你".into(), "可以先预选".into(), fog()),
        };
        let tone = if banning { Tone::Danger } else { Tone::Paper };
        let verb = match board.form {
            _ if banning => "禁用",
            Form::Cards => "选定",
            _ => "锁定",
        };
        let action = match state {
            Some(OpState::InFlight { .. }) => hero_button("lock", format!("正在{verb}…"), tone, None),
            Some(OpState::Checking { .. }) => hero_button("lock", "正在核对…", tone, None),
            _ => hero_button("lock", verb, tone, model.lock_target().map(|_| self.act(Intent::Lock))),
        };
        let quit = if self.confirm_quit {
            row()
                .gap(px(8.))
                .child(note("退出会受到排队惩罚").text_color(ochre()))
                .child(button("quit-yes", "确定退出", Tone::Danger, Some(self.act(Intent::Dodge))))
                .child(button(
                    "quit-no",
                    "留下",
                    Tone::Outline,
                    Some(Box::new(cx.listener(|this, _, _, cx| {
                        this.confirm_quit = false;
                        cx.notify();
                    }))),
                ))
        } else {
            row().child(button(
                "quit",
                "退出选人",
                Tone::Quiet,
                Some(Box::new(cx.listener(|this, _, _, cx| {
                    this.confirm_quit = true;
                    cx.notify();
                }))),
            ))
        };
        panel()
            .flex()
            .items_center()
            .flex_none()
            .h(px(84.))
            .px(px(14.))
            .gap(px(14.))
            .child(champion(store, selected.max(if locked { board.me().map_or(0, |m| m.champion) } else { 0 }), px(56.)))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(display(title, px(24.)).truncate())
                    .child(note(hint).text_color(tint).truncate()),
            )
            .child(quit)
            .when(!locked, |d| d.child(action))
    }

    // ------------------------------------------------------------ 右下：我的配置

    fn loadout(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let spells = model.board.as_ref().and_then(|b| b.me()).map_or([0, 0], |m| m.spells);
        let page = model.current_page();
        let open = self.picker;
        let toggle = |which: Picker, cx: &Context<Self>| -> Click {
            Box::new(cx.listener(move |this, _, _, cx| {
                this.picker = (this.picker != Some(which)).then_some(which);
                cx.notify();
            }))
        };
        let mode = model.game_mode();
        // 海克斯大乱斗的技能沿用大乱斗那一套；清单里没有单列时按大乱斗显示
        let known = model.spells.values().any(|s| s.game_modes.iter().any(|m| m == mode));
        let mode = if known { mode } else { "ARAM" };
        let popup = open.map(|which| {
            let body = match which {
                Picker::Spell(slot) => {
                    let mut list: Vec<_> =
                        model.spells.values().filter(|s| !s.name.is_empty() && s.game_modes.iter().any(|m| m == mode)).collect();
                    list.sort_by_key(|s| s.id);
                    row().flex_wrap().gap(px(8.)).children(list.into_iter().map(|s| {
                        let on = spells[slot] == s.id;
                        let pick = self.act(Intent::Spell { slot, id: s.id });
                        col()
                            .id(("spell", s.id as u64))
                            .w(px(50.))
                            .items_center()
                            .gap(px(3.))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.8))
                            .child(spell(store, s.id, px(42.)).when(on, |d| d.border_2().border_color(paper())))
                            .child(div().text_size(px(11.)).text_color(if on { paper() } else { fog() }).child(s.name.clone()))
                            .on_click(cx.listener(move |this, e, w, cx| {
                                this.picker = None;
                                pick(e, w, cx);
                            }))
                    }))
                }
                Picker::Page => col().gap(px(2.)).children(model.pages.iter().map(|p| {
                    let pick = self.act(Intent::SelectPage(p.id));
                    row()
                        .id(("page", p.id as u64))
                        .h(px(36.))
                        .px(px(8.))
                        .gap(px(8.))
                        .rounded(RADIUS_S)
                        .cursor_pointer()
                        .hover(|s| s.bg(ink3()))
                        .when(p.current, |d| d.bg(ink3()))
                        .child(perk(store, p.selected_perk_ids.first().copied().unwrap_or(0), px(24.)))
                        .child(div().flex_1().truncate().text_size(px(13.)).child(p.name.clone()))
                        .on_click(cx.listener(move |this, e, w, cx| {
                            this.picker = None;
                            pick(e, w, cx);
                        }))
                })),
            };
            // 向上弹出，盖在敌方栏上
            enter(
                "popup",
                div()
                    .absolute()
                    .right_0()
                    .w(px(276.))
                    .child(body.p(px(12.)).rounded(RADIUS).bg(ink2()).border_1().border_color(ink3()).shadow_lg().occlude()),
            )
        });
        let page_id = page.map_or(0, |p| p.id);
        let editable = page.is_some_and(|p| p.is_editable);
        div()
            .relative()
            .flex_none()
            .children(popup.map(|p| {
                div().absolute().right_0().bottom(relative(1.)).pb(px(8.)).child(
                    div().relative().h(px(0.)).w(px(276.)).child(div().absolute().bottom_0().right_0().w(px(276.)).child(p)),
                )
            }))
            .child(
                panel().h(px(FOOT)).p(px(14.)).child(
                    col()
                        .size_full()
                        .justify_between()
                        .child(note("我的配置"))
                        .child(row().gap(px(8.)).children((0..2).map(|slot| {
                            row()
                                .id(("slot", slot as u64))
                                .flex_1()
                                .gap(px(8.))
                                .p(px(5.))
                                .rounded(RADIUS_S)
                                .bg(if open == Some(Picker::Spell(slot)) { ink3() } else { ink2() })
                                .cursor_pointer()
                                .hover(|s| s.bg(ink3()))
                                .child(spell(store, spells[slot], px(34.)))
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .child(model.spells.get(&spells[slot]).map_or("选择".into(), |s| s.name.clone())),
                                )
                                .on_click(toggle(Picker::Spell(slot), cx))
                        })))
                        .child(
                            row()
                                .gap(px(6.))
                                .child(
                                    row()
                                        .id("page")
                                        .flex_1()
                                        .min_w_0()
                                        .h(px(44.))
                                        .px(px(6.))
                                        .gap(px(8.))
                                        .rounded(RADIUS_S)
                                        .bg(if open == Some(Picker::Page) { ink3() } else { ink2() })
                                        .cursor_pointer()
                                        .hover(|s| s.bg(ink3()))
                                        .child(perk(
                                            store,
                                            page.and_then(|p| p.selected_perk_ids.first().copied()).unwrap_or(0),
                                            px(30.),
                                        ))
                                        .child(
                                            div()
                                                .flex_1()
                                                .truncate()
                                                .text_size(px(13.))
                                                .child(page.map_or("没有符文页".into(), |p| p.name.clone())),
                                        )
                                        .on_click(toggle(Picker::Page, cx)),
                                )
                                .child(
                                    button(
                                        "edit-page",
                                        if editable { "编辑" } else { "新建" },
                                        Tone::Outline,
                                        Some(Box::new(cx.listener(move |this, _, _, cx| {
                                            this.open_runes(if editable { page_id } else { 0 }, cx)
                                        }))),
                                    )
                                    .h(px(44.))
                                    .px(px(12.)),
                                ),
                        ),
                ),
            )
    }
}

impl Render for ChampSelect {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(board) = self.store.read(cx).model.board.clone() else { return div() };
        let locked = board.me().filter(|m| m.locked && board.my_action.is_none()).cloned();
        // 双方座位同高：窗口矮时先保证座位，够高以后多出来的都给聊天。
        let rows = board.allies.len().max(board.enemies.len()).max(1) as f32;
        let room = f32::from(window.viewport_size().height) - f32::from(TOP_BAR) - f32::from(HEAD) - 36. - FOOT;
        let seat = (room / rows - 8.).clamp(SEAT_MIN, SEAT_MAX);
        let centre = match &locked {
            Some(me) => self.skin_panel(me, cx),
            None if board.form == Form::Grid => self.picker_panel(window, cx),
            None => self.cards_panel(cx),
        };
        let (bench, way_out) = (self.bench(cx), self.way_out(cx));
        col()
            .size_full()
            .relative()
            .child(self.header(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .px(PAD)
                    .pt(px(16.))
                    .pb(PAD)
                    .gap(PAD)
                    .child(
                        col()
                            .w(px(300.))
                            .flex_none()
                            .gap(px(8.))
                            .child(col().gap(px(8.)).children(board.allies.iter().map(|s| self.ally(s, seat, cx))))
                            .child(panel().flex_1().min_h_0().p(px(12.)).child(self.chat.clone())),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(GAP)
                            .children(way_out)
                            .children(bench)
                            .child(div().flex_1().min_h_0().child(centre))
                            .child(self.action_bar(cx)),
                    )
                    .child(
                        col()
                            .w(px(276.))
                            .flex_none()
                            .gap(px(8.))
                            .justify_between()
                            .child(col().gap(px(8.)).children(board.enemies.iter().map(|s| self.enemy(s, seat, cx))))
                            .child(self.loadout(cx)),
                    ),
            )
            .children(self.runes.clone())
    }
}

/// 倒计时单独成一个视图：它在动的时候，其余界面不重绘。
pub struct Countdown {
    store: Entity<Store>,
}

impl Countdown {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self { store }
    }
}

impl Render for Countdown {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let Some(board) = &model.board else { return div().into_any_element() };
        let picking = |act| board.allies.iter().chain(&board.enemies).filter(move |s| s.acting == Some(act));
        let title: SharedString = match board.stage {
            Stage::Planning => "预选英雄".into(),
            Stage::MyBan => "轮到你禁用".into(),
            Stage::WaitBan => "禁用进行中".into(),
            Stage::MyPick if board.form == Form::Cards => "选一张英雄卡片".into(),
            Stage::MyPick => "轮到你选择".into(),
            Stage::WaitPick if board.form != Form::Grid => "等待队友选定".into(),
            Stage::WaitPick => {
                let ally: Vec<String> = board.allies.iter().filter(|s| s.acting.is_some()).map(|s| s.floor.to_string()).collect();
                match () {
                    _ if !ally.is_empty() => format!("等待 {} 楼选择", ally.join("、")).into(),
                    _ if picking(Acting::Pick).next().is_some() => "对方正在选择".into(),
                    _ => "双方禁用已公布".into(),
                }
            }
            Stage::Finalizing => "最后调整".into(),
            Stage::Starting => "即将进入游戏".into(),
        };
        let mine = matches!(board.stage, Stage::MyBan | Stage::MyPick);
        let tone = match board.stage {
            Stage::MyBan => cinnabar(),
            _ if mine => paper(),
            _ => fog(),
        };
        let (now, deadline, total) = (store.now(), model.deadline, model.phase_total.max(1));
        let left = deadline.map_or(0, |d| d.saturating_sub(now));
        let face = move |left: f32| {
            let seconds = (left / 1000.).ceil() as u64;
            let urgent = mine && seconds <= 5;
            let number = display(if deadline.is_some() { seconds.to_string() } else { "—".into() }, px(46.))
                .line_height(px(46.))
                .text_color(if urgent { cinnabar_hi() } else { paper_hi() });
            col()
                .items_center()
                .gap(px(6.))
                .w(px(420.))
                .child(row().items_center().gap(px(14.)).child(display(title.clone(), px(24.)).text_color(tone)).child(number))
                .child(
                    // 从两端向中间收
                    row().w_full().h(px(3.)).justify_center().rounded_full().bg(ink2()).child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(if urgent { cinnabar() } else { tone })
                            .w(relative((left / total as f32).clamp(0., 1.))),
                    ),
                )
        };
        if left == 0 {
            return face(0.).into_any_element();
        }
        // 数字每秒变一次，条每秒只动十几个像素，15 帧足够顺滑；到点后动画结束，不再重绘。
        let id = SharedString::from(format!("clock-{}", deadline.unwrap_or(0)));
        div()
            .with_animation(id, Animation::new(Duration::from_millis(left)).with_max_fps(15.), move |d, t| {
                d.child(face(left as f32 * (1. - t)))
            })
            .into_any_element()
    }
}
