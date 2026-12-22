//! 选人界面。左边己方与聊天，中间选择，右边敌方与我的配置，顶部倒计时与禁用。

use std::time::Duration;

use flow::{
    Form, Intent, OpKey, OpState, Stage,
    champ::{Acting, Seat, Swap, SwapState},
};
use gpui::{
    Animation, AnimationExt, AnyElement, Context, Div, Entity, IntoElement, Pixels, Render, SharedString, Window, div,
    linear_color_stop, linear_gradient, prelude::*, px, relative, rgb,
};

use lcu::types::CarouselSkin;

use crate::{chat::ChatBox, grid::Grid, runes::RuneEditor, store::Store, text, theme::*, widgets::*};

/// 双方座位等高对齐，一眼能对上楼层。
const SEAT_MIN: f32 = 74.;
const SEAT_MAX: f32 = 112.;
pub const LEFT: f32 = 316.;
pub const RIGHT: f32 = 248.;
/// 英雄格子占倒计时以下高度的多少
pub const GRID: f32 = 0.74;
/// 左下聊天与右下配置等高，两列底边对齐。
const FOOT: f32 = 128.;
/// 顶部一条的高度，倒计时叠在它正中。
pub const HEAD: Pixels = px(84.);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Picker {
    Spell(usize),
    Page,
}

pub struct ChampSelect {
    store: Entity<Store>,
    pub grid: Entity<Grid>,
    chat: Entity<ChatBox>,
    pub runes: Option<Entity<RuneEditor>>,
    picker: Option<Picker>,
    confirm_quit: bool,
}

impl ChampSelect {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let grid = cx.new(|cx| Grid::new(store.clone(), cx));
        cx.observe(&store, |this, store, cx| {
            // 离开选人后清掉这一局的临时状态
            if store.read(cx).model.board.is_none() {
                this.picker = None;
                this.confirm_quit = false;
                this.runes = None;
            }
            cx.notify();
        })
        .detach();
        let chat = cx.new(|cx| ChatBox::room(store.clone(), cx));
        Self { store, grid, chat, runes: None, picker: None, confirm_quit: false }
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
                    .child(champion(store, id.unwrap_or(0), px(34.)).when(id.is_some(), |d| d.opacity(0.55)))
                    .when(id.is_some(), |d| d.child(div().absolute().left(px(3.)).right(px(3.)).top(px(16.)).h(px(2.)).bg(foe())))
            }));
            col().gap(px(5.)).when(!ally, |d| d.items_end()).child(note(if ally { "己方禁用" } else { "敌方禁用" })).child(line)
        };
        row()
            .h(HEAD)
            .flex_none()
            .px(px(16.))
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
        let bg = ink1();
        let image = (seat.champion > 0).then(|| store.champion_tile(seat.champion, seat.skin)).flatten();
        let name = match store.model.champion_name(seat.champion) {
            // 己方同时禁用时，别人的预选比“正在禁用”更有用，所以只有自己这一行换成禁用状态
            _ if banning && seat.me && seat.ban_hover > 0 => format!("禁用 {}", store.model.champion_name(seat.ban_hover)),
            n => n.to_string(),
        };
        let player = if seat.name.is_empty() { format!("{} 楼队友", seat.floor) } else { seat.name.clone() };
        // 还没有英雄时，人名就是这一行的主角
        let (name, player) = if name.is_empty() { (player, String::new()) } else { (name, player) };
        let state = match () {
            _ if banning && !seat.me && seat.ban_hover > 0 => {
                Some((format!("想禁{}", store.model.champion_name(seat.ban_hover)), foe_hi()))
            }
            _ if banning && (!seat.me || seat.ban_hover == 0) => Some(("正在禁用".into(), foe_hi())),
            _ if picking && seat.intent => Some(("未锁定".into(), fog())),
            _ if picking && seat.champion == 0 => Some(("正在选择".into(), fog())),
            _ if seat.intent => Some(("预选".into(), mist())),
            _ => None,
        };
        let asked = seat.swaps.iter().find(|s| s.state == SwapState::Received);
        let position = text::position(&seat.position);
        div()
            .relative()
            .flex_none()
            .h(px(height))
            .rounded(RADIUS)
            .bg(bg)
            .overflow_hidden()
            .children(image.map(|a| wing(a, bg, px(170.), true, if seat.intent { 0.55 } else { 0. })))
            // 正在选的人整行泛金，扫一眼就知道轮到谁
            .when(picking, |d| {
                d.child(div().absolute().inset_0().bg(linear_gradient(
                    90.,
                    linear_color_stop(alpha(gold(), if seat.me { 0.42 } else { 0.24 }), 0.),
                    linear_color_stop(alpha(gold(), 0.), 0.7),
                )))
                .border_1()
                .border_color(gold())
            })
            .when(banning && seat.me, |d| d.border_1().border_color(foe()))
            // 有人等你回应：整块变橙，和金色的“轮到谁”分得开
            .when(asked.is_some(), |d| {
                d.child(div().absolute().inset_0().bg(alpha(warn(), 0.26))).border_2().border_color(warn())
            })
            .when(seat.me, |d| d.child(div().absolute().left_0().top_0().bottom_0().w(px(3.)).bg(gold())))
            .child(
                row()
                    .relative()
                    .size_full()
                    .pl(px(14.))
                    .pr(px(9.))
                    .gap(px(11.))
                    .child(col().w(px(28.)).items_center().gap(px(4.)).map(|d| {
                        match position {
                            "" => d.child(bold(seat.floor.to_string(), px(20.)).text_color(if seat.me { gold() } else { fog() })),
                            _ => d
                                .child(lane(&seat.position, px(20.), if seat.me { gold() } else { snow() }))
                                .child(note(position).text_size(px(11.)))
                                .when(seat.autofilled, |d| d.child(note("补位").text_size(px(11.)).text_color(warn()))),
                        }
                    }))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(bold(name, px(16.)).truncate().text_color(match () {
                                _ if banning && seat.me => foe_hi(),
                                _ if seat.locked || picking => snow(),
                                _ => fog(),
                            }))
                            .child(
                                row()
                                    .gap(px(6.))
                                    .text_size(size::TINY)
                                    .text_color(fog())
                                    .when(!player.is_empty(), |d| d.child(div().truncate().child(player)))
                                    .children(state.map(|(text, tint)| div().flex_none().text_color(tint).child(text))),
                            )
                            .children(asked.map(|s| {
                                bold(format!("请求{}", s.kind.label()), px(13.)).whitespace_nowrap().text_color(warn())
                            })),
                    )
                    .when(!seat.swaps.is_empty(), |d| d.child(self.swaps(&seat.swaps, height, cx)))
                    .child(col().gap(px(4.)).children(seat.spells.iter().filter(|&&s| s > 0).map(|&s| spell(store, s, px(22.))))),
            )
    }

    /// 和这个人能做的交换，竖着排在右侧，占满座位的高度。有请求在途时只留和它有关的。
    fn swaps(&self, swaps: &[Swap], seat: f32, cx: &Context<Self>) -> Div {
        let ops = &self.store.read(cx).model.ops;
        let busy = |s: &Swap| ops.busy(OpKey::Swap(s.id));
        let of = |state| swaps.iter().find(move |s| s.state == state);
        // (交换, 文字, 动作, 是不是主要的那个)
        let list: Vec<(&Swap, &'static str, &'static str, bool)> = match () {
            _ if of(SwapState::Received).is_some() => of(SwapState::Received)
                .into_iter()
                .flat_map(|s| [(s, "同意", "accept", true), (s, "拒绝", "decline", false)])
                .collect(),
            _ if of(SwapState::Sent).is_some() => {
                of(SwapState::Sent).into_iter().map(|s| (s, "取消请求", "cancel", false)).collect()
            }
            _ => {
                swaps.iter().filter(|s| s.state == SwapState::Available).map(|s| (s, s.kind.label(), "request", false)).collect()
            }
        };
        let gap = 5.;
        let count = list.len().max(1) as f32;
        let height = ((seat - 10. - gap * (count - 1.)) / count).min(44.);
        col().flex_none().w(px(80.)).gap(px(gap)).children(list.into_iter().map(|(s, label, verb, main)| {
            let on = !busy(s);
            row()
                .id(SharedString::from(format!("swap-{}-{verb}", s.id)))
                .h(px(height))
                .justify_center()
                .rounded(RADIUS_S)
                .border_1()
                .text_size(px(15.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .map(|d| match main {
                    true => d.bg(warn()).border_color(warn()).text_color(ink0()),
                    false => d.bg(alpha(ink3(), 0.94)).border_color(alpha(fog(), 0.7)).text_color(snow_hi()),
                })
                .when(verb == "cancel", |d| d.text_color(warn()).border_color(warn()))
                .child(label)
                .map(|d| match on {
                    true => d
                        .cursor_pointer()
                        .hover(|s| s.border_color(snow_hi()))
                        .active(|s| s.opacity(0.8))
                        .on_click(self.act(Intent::Swap { kind: s.kind, id: s.id, verb })),
                    false => d.opacity(0.45),
                })
        }))
    }

    fn enemy(&self, seat: &Seat, height: f32, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let image = (seat.champion > 0).then(|| store.champion_tile(seat.champion, seat.skin)).flatten();
        let picking = seat.acting == Some(Acting::Pick);
        let label = match store.model.champion_name(seat.champion) {
            "" if seat.acting == Some(Acting::Ban) => "正在禁用",
            "" if picking => "正在选择",
            n => n,
        };
        div()
            .relative()
            .flex_none()
            .h(px(height))
            .rounded(RADIUS)
            .bg(if image.is_some() { ink1().into() } else { alpha(ink0(), 0.55) })
            .overflow_hidden()
            .children(image.map(|a| wing(a, ink1(), px(150.), false, 0.)))
            .when(picking, |d| d.border_1().border_color(alpha(foe(), 0.7)))
            .child(
                row()
                    .relative()
                    .size_full()
                    .px(px(14.))
                    .justify_end()
                    .gap(px(10.))
                    .children(
                        (!label.is_empty())
                            .then(|| bold(label.to_string(), px(15.)).text_color(if seat.locked { snow() } else { mist() })),
                    )
                    .child(note(seat.floor.to_string()).text_color(mist())),
            )
    }

    // ------------------------------------------------------------ 中间：选英雄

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
                .enumerate()
                .map(|(nth, &id)| {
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
                        .border_4()
                        .border_color(if on { gold().into() } else { alpha(ink3(), 0.6) })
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
                                .child(bold(model.champion_name(id).to_string(), px(23.)).truncate().text_color(snow_hi())),
                        )
                        .when(can, |d| {
                            d.cursor_pointer()
                                .when(!on, |d| d.hover(|s| s.border_color(snow())))
                                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                                    this.store.update(cx, |s, cx| s.peek(over.then_some(id), cx))
                                }))
                                .on_click(self.act(Intent::Hover(id)))
                        })
                        // 像发牌一样依次升上来，每张只播一次
                        .with_animation(
                            ("deal", id as u64),
                            Animation::new(Duration::from_millis(300 + 90 * nth as u64)).with_max_fps(60.),
                            move |d, t| {
                                let late = 90. * nth as f32 / (300. + 90. * nth as f32);
                                let t = ((t - late) / (1. - late)).clamp(0., 1.);
                                let t = 1. - (1. - t).powi(4);
                                d.opacity(t).top(px((1. - t) * 60.))
                            },
                        )
                        .into_any_element()
                })
                .collect()
        };
        div().flex().size_full().gap(GAP).children(faces).into_any_element()
    }

    /// 备战席一排。不能换的压暗。
    fn bench(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let store = self.store.read(cx);
        let model = &store.model;
        let (session, board) = (model.session.as_ref()?, model.board.as_ref()?);
        if !session.bench_enabled {
            return None;
        }
        let busy = model.bench_busy();
        let chosen = board.my_action.is_none() && board.me().is_some_and(|m| m.champion > 0);
        let holes = 5usize.saturating_sub(session.bench_champions.len());
        let rerolls = model.rerolls();
        Some(
            panel()
                .flex()
                .items_center()
                .flex_none()
                .min_h(px(88.))
                .px(px(14.))
                .py(px(12.))
                .gap(px(14.))
                .child(bold("备战席", px(15.)).flex_none())
                .child(
                    row()
                        .flex_wrap()
                        .flex_1()
                        .min_w_0()
                        .gap(px(8.))
                        .children(session.bench_champions.iter().map(|b| {
                            let id = b.champion_id;
                            let open = model.bench_open(id) && !busy;
                            champion(store, id, px(64.))
                                .id(("bench", id as u64))
                                .when(!open, |d| d.opacity(0.35))
                                .when(open, |d| {
                                    d.cursor_pointer().hover(|s| s.opacity(0.75)).on_click(self.act(Intent::Bench(id)))
                                })
                        }))
                        .children((0..holes).map(|_| {
                            div().size(px(64.)).flex_none().rounded(px(4.)).border_1().border_color(alpha(fog(), 0.18))
                        })),
                )
                .when(rerolls > 0, |d| {
                    let ready = chosen && !model.ops.busy(OpKey::Reroll);
                    d.child(
                        button("reroll", "重随", Tone::Outline, ready.then(|| self.act(Intent::Reroll)))
                            .h(px(64.))
                            .w(px(116.))
                            .flex_col()
                            .text_size(px(18.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(note(format!("剩 {rerolls} 次"))),
                    )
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
                .border_color(warn())
                .bg(alpha(rgb(0x2b1c10), 0.92))
                .child(bold(format!("{why}，请到官方界面选"), px(20.)).flex_1().min_w_0().text_color(warn()))
                .child(hero_button(
                    "way-out",
                    if opening { "正在打开…" } else { "切回官方界面" },
                    Tone::Gold,
                    (!opening).then(|| self.act(Intent::HandBack)),
                ))
                .into_any_element(),
        )
    }

    /// 锁定后：背景就是这张皮肤的原画，底下一排换皮肤。
    fn skin_strip(&self, me: &Seat, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let skins = &store.model.skins;
        let current = current_skin(skins, me);
        div()
            .p(px(10.))
            .rounded(RADIUS)
            .bg(glass())
            .child(row().id("skins").gap(px(4.)).flex_none().overflow_x_scroll().children(skins.iter().map(|s| {
                let on = current.is_some_and(|c| c.id == s.id);
                let usable = s.unlocked && !s.disabled;
                col()
                    .id(("skin", s.id as u64))
                    .flex_none()
                    .w(px(104.))
                    .gap(px(5.))
                    .child(
                        div().p(px(2.)).rounded(px(6.)).border_2().border_color(alpha(gold(), if on { 1. } else { 0. })).child(
                            pic(store.thumb(&s.tile_path), &s.name, px(96.), RADIUS_S)
                                .h(px(62.))
                                .when(!usable, |d| d.opacity(0.3)),
                        ),
                    )
                    .child(
                        div()
                            .px(px(4.))
                            .truncate()
                            .text_size(px(11.))
                            .text_color(if on {
                                snow()
                            } else if usable {
                                fog()
                            } else {
                                mist()
                            })
                            .child(s.name.clone()),
                    )
                    .when(usable && !on, |d| d.cursor_pointer().hover(|s| s.opacity(0.8)).on_click(self.act(Intent::Skin(s.id))))
            })))
            .into_any_element()
    }

    // ------------------------------------------------------------ 选中的英雄与主操作

    /// 压在原画上的一行：左边是谁，右边是唯一的大按钮。
    fn headline(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let board = model.board.as_ref().expect("只在选人时渲染");
        let selected = model.selected().unwrap_or(0);
        let name = model.champion_name(selected).to_string();
        let banning = board.stage == Stage::MyBan;
        let locked = board.me().is_some_and(|m| m.locked) && board.my_action.is_none();
        let state = board.my_action.as_ref().and_then(|a| model.ops.state(OpKey::CompleteAction(a.id)));

        let me = board.me();
        let skin = me.and_then(|m| current_skin(&model.skins, m)).map(|s| s.name.clone());
        let skin = skin.unwrap_or_else(|| model.champion_name(me.map_or(0, |m| m.champion)).to_string());
        let title = if locked { skin } else { name };
        // 只有两件事值得写出来：选不了，和会误伤队友
        let warning = match board.stage {
            Stage::MyBan if board.wanted_by_ally(selected) => Some(("队友预选", warn())),
            Stage::MyPick if selected > 0 && board.taken(selected) => Some(("已被禁用或选走", foe_hi())),
            _ => None,
        };
        // 只是停在上面看看：名字跟着背景走，颜色压暗，和选中的分开
        let peek = store.preview.filter(|&p| p > 0 && p != selected && !locked).map(|p| model.champion_name(p).to_string());
        let (title, warning, tint) = match peek {
            Some(peek) => (peek, None, fog()),
            None => (title, warning, snow_hi()),
        };
        let tone = if banning { Tone::Danger } else { Tone::Gold };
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
                .child(note("会受排队惩罚").text_color(warn()))
                .child(button("quit-yes", "确定退出", Tone::Danger, Some(self.act(Intent::Dodge))))
                .child(button(
                    "quit-no",
                    "取消",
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
                Tone::Outline,
                Some(Box::new(cx.listener(|this, _, _, cx| {
                    this.confirm_quit = true;
                    cx.notify();
                }))),
            ))
        };
        row()
            .relative()
            .items_end()
            .gap(px(18.))
            // 原画有亮有暗，字后面垫一层只在这一行的暗部
            .child(div().absolute().left(px(-16.)).right(px(-16.)).top(px(-56.)).bottom_0().bg(linear_gradient(
                0.,
                linear_color_stop(alpha(ink0(), 0.82), 0.),
                linear_color_stop(alpha(ink0(), 0.), 1.),
            )))
            // 往下一直垫到底，面板之间的缝隙里才不会看到一道分界
            .child(div().absolute().left(px(-16.)).right(px(-16.)).top(relative(1.)).h(px(1600.)).bg(alpha(ink0(), 0.82)))
            .child(
                col()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .children(warning.map(|(text, tint)| bold(text, px(17.)).text_color(tint)))
                    .child(loud(title, px(64.)).truncate().text_color(tint)),
            )
            .child(quit)
            .when(!locked, |d| d.child(action.w(px(210.)).h(px(68.)).text_size(px(33.))))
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
                            .child(spell(store, s.id, px(42.)).when(on, |d| d.border_2().border_color(gold())))
                            .child(div().text_size(px(11.)).text_color(if on { snow() } else { fog() }).child(s.name.clone()))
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
                    .w(px(RIGHT))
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
                    div().relative().h(px(0.)).w(px(RIGHT)).child(div().absolute().bottom_0().right_0().w(px(RIGHT)).child(p)),
                )
            }))
            .child(
                panel().h(px(FOOT)).p(px(14.)).child(
                    col()
                        .size_full()
                        .justify_between()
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

fn current_skin<'a>(skins: &'a [CarouselSkin], me: &Seat) -> Option<&'a CarouselSkin> {
    skins.iter().find(|s| s.id == me.skin || s.child_skins.iter().any(|c| c.id == me.skin)).or(skins.first())
}

impl ChampSelect {
    /// 英雄格子该放在窗口的哪里（顶栏以下的区域为准）；这一刻不显示格子时为空。
    /// 格子由外壳单独画：放在本视图里面的话，座位或倒计时一变它也得跟着重画。
    pub fn grid_place(&self, window: &Window, cx: &gpui::App) -> Option<gpui::Bounds<Pixels>> {
        let board = self.store.read(cx).model.board.as_ref()?;
        let locked = board.my_action.is_none() && board.me().is_some_and(|m| m.locked);
        if locked || board.form != Form::Grid {
            return None;
        }
        let size = window.viewport_size();
        let body = f32::from(size.height) - f32::from(TOP_BAR);
        let tall = (body - f32::from(HEAD)) * GRID;
        let left = 16. + LEFT + 16.;
        Some(gpui::Bounds {
            origin: gpui::point(px(left), px(body - 16. - tall)),
            size: gpui::size(px(f32::from(size.width) - left - RIGHT - 32.), px(tall)),
        })
    }
}

impl Render for ChampSelect {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(board) = self.store.read(cx).model.board.clone() else { return div() };
        let locked = board.me().filter(|m| m.locked && board.my_action.is_none()).cloned();
        // 双方座位同高：窗口矮时先保证座位，够高以后多出来的都给聊天。
        let rows = board.allies.len().max(board.enemies.len()).max(1) as f32;
        let height = f32::from(window.viewport_size().height) - f32::from(TOP_BAR) - f32::from(HEAD);
        let seat = ((height - 24. - FOOT) / rows - 6.).clamp(SEAT_MIN, SEAT_MAX);
        // 上面留给原画，下面放格子；窗口越高画面越大
        let table = |share: f32, panel: AnyElement| div().h(px(height * share)).flex_none().child(panel).into_any_element();
        let centre = match &locked {
            Some(me) => self.skin_strip(me, cx),
            None if board.form == Form::Grid => table(GRID, div().into_any_element()),
            None => table(0.52, self.cards_panel(cx)),
        };
        let (bench, way_out) = (self.bench(cx), self.way_out(cx));
        col().size_full().relative().child(self.header(cx)).child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .px(px(16.))
                .pb(px(16.))
                .gap(px(16.))
                .child(
                    col()
                        .w(px(LEFT))
                        .flex_none()
                        .gap(px(6.))
                        .child(col().gap(px(6.)).children(board.allies.iter().map(|s| self.ally(s, seat, cx))))
                        .child(panel().flex_1().min_h_0().p(px(12.)).child(self.chat.clone())),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(GAP)
                        .children(way_out)
                        .child(div().flex_1().min_h_0().flex().flex_col().justify_end().child(self.headline(cx)))
                        .children(bench)
                        .child(centre),
                )
                .child(
                    col()
                        .w(px(RIGHT))
                        .flex_none()
                        .gap(px(6.))
                        .justify_between()
                        .child(col().gap(px(6.)).children(board.enemies.iter().map(|s| self.enemy(s, seat, cx))))
                        .child(self.loadout(cx)),
                ),
        )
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
            Stage::MyBan => foe(),
            _ if mine => gold(),
            _ => fog(),
        };
        let (now, deadline, total) = (store.now(), model.deadline, model.phase_total.max(1));
        let left = deadline.map_or(0, |d| d.saturating_sub(now));
        let face = move |left: f32| {
            let seconds = (left / 1000.).ceil() as u64;
            let urgent = mine && seconds <= 5;
            // 最后五秒每跳一秒数字放大一瞬，只有两档字号，不逐帧重排
            let beat = urgent && left > 0. && seconds as f32 * 1000. - left < 200.;
            let number =
                loud(if deadline.is_some() { seconds.to_string() } else { "—".into() }, px(if beat { 60. } else { 50. }))
                    .w(px(62.))
                    .text_center()
                    .line_height(px(50.))
                    .text_color(if urgent { foe_hi() } else { snow_hi() });
            col()
                .items_center()
                .gap(px(6.))
                .w(px(420.))
                .child(
                    row()
                        .items_center()
                        .gap(px(14.))
                        .child(bold(title.clone(), px(18.)).text_color(if mine { tone } else { snow() }))
                        .child(number),
                )
                .child(
                    // 从两端向中间收
                    row().w_full().h(px(3.)).justify_center().rounded_full().bg(alpha(fog(), 0.25)).child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(if urgent { foe() } else { tone })
                            .w(relative((left / total as f32).clamp(0., 1.))),
                    ),
                )
        };
        if left == 0 {
            return face(0.).into_any_element();
        }
        // 数字每秒变一次，条每秒只动十几个像素，10 帧时每步不到一像素，足够顺滑；到点后动画结束，不再重绘。
        let id = SharedString::from(format!("clock-{}", deadline.unwrap_or(0)));
        div()
            .with_animation(id, Animation::new(Duration::from_millis(left)).with_max_fps(10.), move |d, t| {
                d.child(face(left as f32 * (1. - t)))
            })
            .into_any_element()
    }
}
