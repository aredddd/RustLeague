//! 选人界面。左边己方与聊天，右边敌方，中间一列选英雄；锁定后原画露出来，底下一排皮肤。
//! 尺寸都按 1440×900 的稿子写，[`Fit`] 按窗口大小统一缩放。

use std::{sync::Arc, time::Duration};

use flow::{
    Form, Intent, OpKey, OpState, Stage, UxMode,
    champ::{Acting, Board, Seat, Swap, SwapState},
};
use gpui::{
    Animation, AnimationExt, Context, Div, Entity, EventEmitter, IntoElement, PathBuilder, Pixels, Render, Rgba, SharedString,
    Window, canvas, div, fill, linear_color_stop, linear_gradient, point, prelude::*, px, relative, rgb,
};
use insights::{FEW_BASE, HallView};
use lcu::types::{CarouselSkin, ChildSkin};

use crate::{
    chat::ChatBox,
    grid::Grid,
    icons::{Icon, icon, icon_button, named},
    insight::Insight,
    runes::RuneEditor,
    store::Store,
    text,
    theme::*,
    widgets::*,
};

/// 备战席的格数，和官方一致
pub const BENCH: usize = 10;
pub const SEAT_TOP: f32 = 120.;
pub const SEAT_STEP: f32 = 100.;

/// 稿子到窗口的换算。`w`、`h` 是换算后的窗口大小，窗口比稿子更宽或更高时大于 1440、900。
#[derive(Clone, Copy)]
pub struct Fit {
    k: f32,
    pub w: f32,
    pub h: f32,
    /// 中间一列的宽度；两侧各占剩下的一半
    pub centre: f32,
}

impl Fit {
    /// 不缩放，给选人以外的页面用。
    pub const PLAIN: Self = Self { k: 1., w: 1440., h: 900., centre: 744. };

    pub fn new(window: &Window) -> Self {
        let size = window.viewport_size();
        Self::of(f32::from(size.width), f32::from(size.height))
    }

    fn of(width: f32, height: f32) -> Self {
        let k = (width / 1440.).min(height / 900.).clamp(0.8, 1.6);
        let (w, h) = (width / k, height / k);
        Self { k, w, h, centre: if w >= 1560. { 800. } else { 744. } }
    }

    pub fn p(self, v: f32) -> Pixels {
        px(v * self.k)
    }

    pub fn side(self) -> f32 {
        (self.w - self.centre) / 2.
    }

    /// 锁定按钮的上沿，中间的内容都到这里为止
    fn lock(self) -> f32 {
        self.h - 174.
    }
}

pub struct ChampSelect {
    store: Entity<Store>,
    pub grid: Entity<Grid>,
    pub cards: Entity<Cards>,
    pub chat: Entity<ChatBox>,
    pub runes: Option<Entity<RuneEditor>>,
    pub menu: Option<Entity<Menu>>,
    /// 鼠标悬停在底栏当前符文页上时展示全套符文预览浮层
    rune_hover: bool,
    /// 皮肤条是否只显示已拥有的皮肤与炫彩
    owned_skins_only: bool,
    /// 上次画的是什么；那时缺不缺图、图到了第几批
    seen: Scene,
    hungry: bool,
    icons: i64,
}

type SkinKey = (i64, bool, Vec<(i64, bool)>);

/// 选人页画了什么。后台每秒都在推会话，这些没变就不用重建整页。
/// `render` 里新读了模型的哪一项，这里就要跟着加。
#[derive(PartialEq, Default)]
struct Scene {
    board: Option<Board>,
    trouble: Option<&'static str>,
    bench: Option<Vec<(i64, bool)>>,
    selected: Option<i64>,
    lockable: bool,
    locking: Option<std::mem::Discriminant<OpState>>,
    swapping: Vec<i64>,
    opening: bool,
    official: bool,
    /// 当前符文页：编号、名称、能不能改、主系第一个符文
    page: Option<(i64, String, bool, Option<i64>)>,
    /// 当前模式是否显示符文页选择（海斗隐藏）
    has_runes: bool,
    /// 皮肤：编号、可用、炫彩/臻彩列表
    skins: Vec<SkinKey>,
    /// 英雄、技能、符文资料到了多少
    known: [usize; 3],
}

impl Scene {
    fn of(store: &Store) -> Self {
        let (model, now) = (&store.model, store.now());
        let Some(board) = &model.board else { return Self::default() };
        let session = model.session.as_ref().filter(|s| s.bench_enabled);
        let swaps = board.allies.iter().flat_map(|a| &a.swaps).map(|s| s.id);
        Self {
            trouble: model.trouble(now),
            bench: session.map(|s| s.bench_champions.iter().map(|b| (b.champion_id, model.bench_open(b.champion_id))).collect()),
            selected: model.selected(),
            lockable: model.lock_target().is_some(),
            locking: board
                .my_action
                .as_ref()
                .and_then(|a| model.ops.state(OpKey::CompleteAction(a.id)))
                .map(std::mem::discriminant),
            swapping: swaps.filter(|&id| model.ops.busy(OpKey::Swap(id))).collect(),
            opening: opening(store),
            official: matches!(model.ux.mode, UxMode::Official | UxMode::GaveUp),
            page: model.current_page().map(|p| (p.id, p.name.clone(), p.is_editable, p.selected_perk_ids.first().copied())),
            has_runes: model.has_runes(),
            skins: model
                .skins
                .iter()
                .map(|s| (s.id, s.is_usable(), s.child_skins.iter().map(|c| (c.id, c.is_usable())).collect()))
                .collect(),
            known: [model.champions.len(), model.spells.len(), model.perks.len()],
            board: Some(board.clone()),
        }
    }
}

fn act(store: &Entity<Store>, intent: Intent) -> Click {
    let store = store.clone();
    Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
}

impl ChampSelect {
    pub fn new(store: Entity<Store>, insight: Entity<Insight>, cx: &mut Context<Self>) -> Self {
        let grid = cx.new(|cx| Grid::new(store.clone(), cx));
        let cards = cx.new(|cx| Cards::new(store.clone(), insight, cx));
        cx.observe(&store, |this, store, cx| {
            // 离开选人后清掉这一局的临时状态
            if store.read(cx).model.board.is_none() {
                this.menu = None;
                this.runes = None;
                this.rune_hover = false;
            }
            let store = store.read(cx);
            let now = Scene::of(store);
            // 缺图时，来了新图才重画
            let fed = this.hungry && store.icons_epoch() != this.icons;
            if fed || now != this.seen {
                this.seen = now;
                cx.notify();
            }
        })
        .detach();
        let chat = cx.new(|cx| ChatBox::room(store.clone(), cx));
        let owned_skins_only =
            !cfg!(test) && !cfg!(feature = "shots") && crate::diag::path().with_file_name(crate::diag::OWNED_SKINS_ONLY).exists();
        Self {
            store,
            grid,
            cards,
            chat,
            runes: None,
            menu: None,
            rune_hover: false,
            owned_skins_only,
            seen: Scene::default(),
            hungry: false,
            icons: 0,
        }
    }

    fn toggle_owned_skins(&mut self, cx: &mut Context<Self>) {
        self.owned_skins_only = !self.owned_skins_only;
        if !cfg!(test) && !cfg!(feature = "shots") {
            let file = crate::diag::path().with_file_name(crate::diag::OWNED_SKINS_ONLY);
            let _ = if self.owned_skins_only { std::fs::write(file, "") } else { std::fs::remove_file(file) };
        }
        cx.notify();
    }

    fn act(&self, intent: Intent) -> Click {
        act(&self.store, intent)
    }

    /// 打开符文编辑（快捷入口与截图工具共用）。
    pub fn open_runes(&mut self, page: i64, cx: &mut Context<Self>) {
        if !self.store.read(cx).model.has_runes() {
            return;
        }
        self.menu = None;
        self.rune_hover = false;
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

    pub fn open_menu(&mut self, which: Which, cx: &mut Context<Self>) {
        if which == Which::Page && !self.store.read(cx).model.has_runes() {
            return;
        }
        self.rune_hover = false;
        let store = self.store.clone();
        let menu = cx.new(|cx| Menu::new(store, which, cx));
        cx.subscribe(&menu, |this, _, _: &MenuClosed, cx| {
            this.menu = None;
            cx.notify();
        })
        .detach();
        self.menu = Some(menu);
        cx.notify();
    }

    fn opens(&self, which: Which, cx: &Context<Self>) -> Click {
        Box::new(cx.listener(move |this, _, _, cx| this.open_menu(which, cx)))
    }

    /// 英雄格子该放在窗口的哪里；这一刻不显示格子时为空。
    /// 格子由外壳单独画：放在本视图里面的话，座位或倒计时一变它也得跟着重画。
    pub fn grid_place(&self, window: &Window, cx: &gpui::App) -> Option<gpui::Bounds<Pixels>> {
        let store = self.store.read(cx);
        let board = store.model.board.as_ref()?;
        if locked(board).is_some() || board.form != Form::Grid || store.model.trouble(store.now()).is_some() {
            return None;
        }
        let fit = Fit::new(window);
        Some(gpui::Bounds {
            origin: gpui::point(fit.p(fit.side()), fit.p(104.)),
            size: gpui::size(fit.p(fit.centre), fit.p(fit.lock() - 5. - 104.)),
        })
    }

    /// 聊天放在左下。也由外壳单独画，对话没变时不跟着重画。
    pub fn chat_place(window: &Window) -> gpui::Bounds<Pixels> {
        let fit = Fit::new(window);
        gpui::Bounds {
            origin: gpui::point(fit.p(20.), fit.p(646.)),
            size: gpui::size(fit.p(fit.side() - 40.), fit.p(fit.h - 670.)),
        }
    }

    /// 这一刻要不要摆出海斗的卡片，同样由外壳单独画。
    pub fn dealing(&self, cx: &gpui::App) -> bool {
        let store = self.store.read(cx);
        let choosing = store.model.board.as_ref().is_some_and(|b| b.form == Form::Cards && b.my_action.is_some());
        choosing && store.model.trouble(store.now()).is_none()
    }

    // ------------------------------------------------------------ 顶部

    fn bans(&self, board: &Board, fit: Fit, cx: &Context<Self>) -> Vec<Div> {
        // 大乱斗没有禁用环节
        let slots = board.ban_slots.clamp(0, 5);
        let store = self.store.read(cx);
        let line = |ids: &[i64]| {
            row().absolute().top(fit.p(36.)).gap(fit.p(12.)).children((0..slots).map(|i| {
                let id = ids.get(i).copied();
                div()
                    .relative()
                    .child(face(store, id.unwrap_or(0), fit.p(38.), fit.p(6.)).when(id.is_some(), |d| d.opacity(0.75)))
                    .when(id.is_some(), |d| d.child(strike(fit.p(38.))))
            }))
        };
        vec![line(&board.ally_bans).left(fit.p(20.)), line(&board.enemy_bans).right(fit.p(20.))]
    }

    /// 备战席一排。不能换的压暗。
    fn bench(&self, fit: Fit, cx: &Context<Self>) -> Option<Div> {
        let store = self.store.read(cx);
        let model = &store.model;
        let bench = &model.session.as_ref().filter(|s| s.bench_enabled)?.bench_champions;
        let holes = BENCH.saturating_sub(bench.len());
        let side = fit.p(62.);
        let line = row()
            .absolute()
            .top(fit.p(12.))
            .left(fit.p(fit.side() + 39.))
            .w(fit.p(fit.centre - 78.))
            .items_start()
            .justify_between()
            .child(
                div()
                    .absolute()
                    .right(relative(1.))
                    .mr(fit.p(14.))
                    .h(side)
                    .flex()
                    .items_center()
                    .whitespace_nowrap()
                    .text_size(fit.p(15.))
                    .text_color(fog())
                    .child("备战席"),
            )
            .children(bench.iter().map(|b| {
                let id = b.champion_id;
                let open = model.bench_open(id);
                col()
                    .id(("bench", id as u64))
                    .occlude()
                    .w(side)
                    .items_center()
                    .gap(fit.p(2.))
                    .child(
                        div()
                            .rounded(fit.p(8.))
                            .child(face(store, id, side, fit.p(8.)).when(!open, |d| d.opacity(0.3)))
                            .when(open, |d| d.hover(|s| s.opacity(0.8))),
                    )
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_size(fit.p(13.))
                            .line_height(fit.p(18.))
                            .text_color(if open { snow() } else { mist() })
                            .child(model.champion_name(id).to_string()),
                    )
                    .when(open, |d| d.cursor_pointer().on_click(self.act(Intent::Bench(id))))
            }))
            .children((0..holes).map(|_| div().size(side).flex_none().rounded(fit.p(8.)).bg(alpha(ink3(), 0.45))));
        Some(line)
    }

    // ------------------------------------------------------------ 座位

    fn ally(&self, nth: usize, seat: &Seat, fit: Fit, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let model = &store.model;
        let banning = seat.acting == Some(Acting::Ban);
        let picking = seat.acting == Some(Acting::Pick);
        let asked = seat.swaps.iter().find(|s| s.state == SwapState::Received);
        let sent = seat.swaps.iter().find(|s| s.state == SwapState::Sent);
        // 自己正在禁用时，这一行显示要禁的那个
        let banned = (banning && seat.me).then_some(seat.ban_hover).filter(|&c| c > 0);
        let shown = banned.unwrap_or(seat.champion);
        let player = if seat.name.is_empty() { format!("{} 楼队友", seat.floor) } else { seat.name.clone() };
        // 还没有英雄时，人名就是这一行的主角
        let (name, player) = match model.champion_name(shown) {
            "" => (player, String::new()),
            n => (n.to_string(), player),
        };
        let state = match () {
            _ if asked.is_some() => asked.map(|s| (format!("请求{}", s.kind.label()), warn())),
            _ if sent.is_some() => sent.map(|s| (format!("已请求{}", s.kind.label()), warn())),
            _ if banning && !seat.me && seat.ban_hover > 0 => {
                Some((format!("想禁{}", model.champion_name(seat.ban_hover)), foe_hi()))
            }
            _ if banning => Some(("正在禁用".into(), foe_hi())),
            _ if picking && seat.intent => Some(("未锁定".into(), gold())),
            _ if picking => Some(("正在选择".into(), gold())),
            _ if seat.intent => Some(("预选".into(), fog())),
            _ => None,
        };
        let tint = match () {
            _ if asked.is_some() => Some((warn(), 0.34)),
            _ if picking => Some((gold(), if seat.me { 0.42 } else { 0.2 })),
            _ if banning => Some((foe(), if seat.me { 0.42 } else { 0.18 })),
            _ if seat.me => Some((ink3(), 0.6)),
            _ => None,
        };
        let ring = if picking || banning { Some(if banning { foe() } else { gold() }) } else { None };
        let swaps = self.swaps(&seat.swaps, fit, cx);
        // 分路固定在人名前面，有没有交换按钮都在同一个地方
        let place = Some(text::position(&seat.position)).filter(|p| !p.is_empty()).map(|place| {
            let color = if seat.me { gold() } else { snow_hi() };
            row()
                .flex_none()
                .gap(fit.p(6.))
                .child(lane(&seat.position, fit.p(20.), color))
                .child(bold(place, fit.p(17.)).line_height(fit.p(22.)).whitespace_nowrap().text_color(color))
        });
        // 有交换按钮时，分路后面放不下人名，挪到下一行；“正在禁用”“预选”已由底色、头像表示，让给人名
        let crowded = place.is_some() && swaps.is_some() && !player.is_empty();
        let plain = asked.is_none() && sent.is_none() && (seat.ban_hover <= 0 || !banning);
        let state = if crowded && plain { Some((player.clone(), fog())) } else { state };
        let player = if crowded { String::new() } else { player };
        let border = match () {
            _ if asked.is_some() => alpha(warn(), 0.34),
            _ if picking => alpha(gold(), if seat.me { 0.36 } else { 0.24 }),
            _ if banning => alpha(foe(), if seat.me { 0.36 } else { 0.24 }),
            _ if seat.me => alpha(gold(), 0.22),
            _ => alpha(snow(), 0.07),
        };
        let glass_card = div()
            .absolute()
            .inset_0()
            .rounded_r(fit.p(10.))
            .bg(linear_gradient(90., linear_color_stop(alpha(ink1(), 0.54), 0.), linear_color_stop(alpha(ink1(), 0.22), 1.)))
            .border_t_1()
            .border_b_1()
            .border_r_1()
            .border_color(border)
            // 轮到谁，谁那一行泛色，扫一眼就知道
            .when_some(tint, |d, (c, a)| {
                d.child(div().absolute().inset_0().rounded_r(fit.p(10.)).bg(linear_gradient(
                    90.,
                    linear_color_stop(alpha(c, a), 0.),
                    linear_color_stop(alpha(c, a * 0.1), 1.),
                )))
            });
        row()
            .absolute()
            .left_0()
            .top(fit.p(SEAT_TOP + 3. + SEAT_STEP * nth as f32))
            .w(fit.p(fit.side()))
            .h(fit.p(SEAT_STEP - 6.))
            .pl(fit.p(20.))
            .pr(fit.p(14.))
            .child(glass_card)
            .when(seat.me, |d| d.child(div().absolute().left_0().top_0().bottom_0().w(fit.p(5.)).bg(gold())))
            .child(
                col()
                    .flex_none()
                    .w(fit.p(32.))
                    .gap(fit.p(6.))
                    .children(seat.spells.iter().filter(|&&s| s > 0).map(|&s| spell_face(store, s, fit.p(32.), fit.p(6.)))),
            )
            .child(portrait(store, shown, ring, seat.intent && banned.is_none(), fit).ml(fit.p(7.)))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .ml(fit.p(15.))
                    .gap(fit.p(1.))
                    .child(bold(name, fit.p(18.)).truncate().text_color(snow_hi()))
                    .when(place.is_some() || !player.is_empty(), |d| {
                        let who = div().flex_1().min_w_0().truncate().text_size(fit.p(15.)).line_height(fit.p(22.));
                        d.child(row().gap(fit.p(9.)).children(place).child(who.text_color(fog()).child(player)))
                    })
                    .children(state.map(|(text, tint)| {
                        div().truncate().text_size(fit.p(15.)).line_height(fit.p(20.)).text_color(tint).child(text)
                    })),
            )
            // 给倒计时的大数字留位置
            .when(seat.me && seat.acting.is_some(), |d| d.child(div().flex_none().w(fit.p(56.))))
            .children(swaps)
    }

    /// 和这个人能做的交换，排在行尾。有请求在途时只留和它有关的。
    fn swaps(&self, swaps: &[Swap], fit: Fit, cx: &Context<Self>) -> Option<Div> {
        let ops = &self.store.read(cx).model.ops;
        let of = |state| swaps.iter().filter(move |s| s.state == state);
        let list: Vec<(&Swap, Icon, &'static str, &'static str, Tone)> = match () {
            _ if of(SwapState::Received).next().is_some() => of(SwapState::Received)
                .take(1)
                .flat_map(|s| [(s, Icon::Yes, "同意", "accept", Tone::Warn), (s, Icon::No, "拒绝", "decline", Tone::Outline)])
                .collect(),
            _ if of(SwapState::Sent).next().is_some() => {
                of(SwapState::Sent).take(1).map(|s| (s, Icon::Undo, "取消请求", "cancel", Tone::Outline)).collect()
            }
            _ => of(SwapState::Available).map(|s| (s, Icon::swap(s.kind), s.kind.label(), "request", Tone::Outline)).collect(),
        };
        (!list.is_empty()).then(|| {
            row().flex_none().gap(fit.p(6.)).children(list.into_iter().map(|(s, which, name, verb, tone)| {
                let click = (!ops.busy(OpKey::Swap(s.id))).then(|| self.act(Intent::Swap { kind: s.kind, id: s.id, verb }));
                icon_button(SharedString::from(format!("swap-{}-{verb}", s.id)), which, name, tone, fit.p(44.), click)
            }))
        })
    }

    fn enemy(&self, nth: usize, seat: &Seat, fit: Fit, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let known = store.model.champion_name(seat.champion);
        let (label, tint) = match seat.acting {
            _ if !known.is_empty() => (known, snow_hi()),
            Some(Acting::Ban) => ("正在禁用", foe_hi()),
            Some(Acting::Pick) => ("正在选择", foe_hi()),
            None => ("", fog()),
        };
        let ring = (seat.acting == Some(Acting::Pick)).then(foe);
        let acting = seat.acting.is_some();
        let glass_card = div()
            .absolute()
            .inset_0()
            .rounded_l(fit.p(10.))
            .bg(linear_gradient(270., linear_color_stop(alpha(ink1(), 0.54), 0.), linear_color_stop(alpha(ink1(), 0.22), 1.)))
            .border_t_1()
            .border_b_1()
            .border_l_1()
            .border_color(if acting { alpha(foe(), 0.28) } else { alpha(snow(), 0.07) })
            .when(acting, |d| {
                d.child(div().absolute().inset_0().rounded_l(fit.p(10.)).bg(linear_gradient(
                    270.,
                    linear_color_stop(alpha(foe(), 0.20), 0.),
                    linear_color_stop(alpha(foe(), 0.03), 1.),
                )))
            });
        row()
            .absolute()
            .right_0()
            .top(fit.p(SEAT_TOP + 3. + SEAT_STEP * nth as f32))
            .w(fit.p(fit.side()))
            .h(fit.p(SEAT_STEP - 6.))
            .justify_end()
            .pr(fit.p(17.))
            .gap(fit.p(15.))
            .child(glass_card)
            .child(bold(label.to_string(), fit.p(if known.is_empty() { 15. } else { 18. })).text_color(tint))
            .child(portrait(store, seat.champion, ring, seat.intent, fit).when(known.is_empty(), |d| {
                d.child(centred(note(seat.floor.to_string()).text_size(fit.p(18.)).text_color(mist())))
            }))
    }

    // ------------------------------------------------------------ 中间

    /// 这里选不了时的退路：说清原因，一键切回官方界面。
    fn way_out(&self, fit: Fit, cx: &Context<Self>) -> Option<Div> {
        let store = self.store.read(cx);
        let why = store.model.trouble(store.now())?;
        let opening = opening(store);
        Some(
            row().absolute().left(fit.p(fit.side())).w(fit.p(fit.centre)).top(fit.p(fit.h / 2. - 60.)).child(
                row()
                    .w_full()
                    .gap(px(18.))
                    .p(px(20.))
                    .rounded(fit.p(10.))
                    .border_1()
                    .border_color(warn())
                    .bg(alpha(rgb(0x2b1c10), 0.92))
                    .child(bold(format!("{why}，请到官方界面选"), px(20.)).flex_1().min_w_0().text_color(warn()))
                    .child(hero_button(
                        "way-out",
                        if opening { "正在打开…" } else { "切回官方界面" },
                        Tone::Gold,
                        (!opening).then(|| self.act(Intent::HandBack)),
                    )),
            ),
        )
    }

    /// 锁定后：背景就是这张皮肤的原画，底下把皮肤和炫彩/臻彩一次排开。
    fn skins(&self, me: &Seat, fit: Fit, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let model = &store.model;
        let all_skins: &[CarouselSkin] =
            if model.skins.first().is_some_and(|s| s.champion_id == me.champion) { &model.skins } else { &[] };
        let current =
            all_skins.iter().find(|s| s.id == me.skin || s.child_skins.iter().any(|c| c.id == me.skin)).or(all_skins.first());
        let current_id = current.map(|s| s.id);
        let skins = visible_skins(all_skins, current_id, self.owned_skins_only);
        let active_child = current.and_then(|s| s.child_skins.iter().find(|c| c.id == me.skin));
        let title = active_child
            .map(|c| c.display_name().to_string())
            .filter(|n| !n.is_empty())
            .or_else(|| current.map(|s| s.name.clone()).filter(|n| !n.is_empty()))
            .unwrap_or_else(|| model.champion_name(me.champion).to_string());
        let variants = current
            .filter(|s| !s.child_skins.is_empty())
            .map(|parent| self.chromas(store, parent, me.skin, self.owned_skins_only, fit));
        let owned_toggle = (all_skins.len() > 1).then(|| {
            let on = self.owned_skins_only;
            row()
                .id("skins-owned-only")
                .occlude()
                .h(fit.p(26.))
                .px(fit.p(10.))
                .rounded_full()
                .cursor_pointer()
                .bg(if on { alpha(gold(), 0.24) } else { alpha(ink0(), 0.62) })
                .border_1()
                .border_color(if on { alpha(gold(), 0.9) } else { alpha(snow(), 0.16) })
                .hover(|s| s.border_color(gold()))
                .text_size(fit.p(12.))
                .text_color(if on { gold_hi() } else { fog() })
                .child("已拥有")
                .on_click(cx.listener(|this, _, _, cx| {
                    crate::sound::play(crate::sound::Sound::Click);
                    this.toggle_owned_skins(cx);
                }))
        });
        // 一行八张；多了就加行，三行还放不下再缩小
        let single = skins.len() == 1;
        let columns = skins.len().div_ceil(3).max(8);
        let width = (fit.centre - 8. * (columns as f32 - 1.)) / columns as f32;
        // 两三行时每行张数尽量一样，不让最后一行只剩一张
        let line = skins.len().div_ceil(skins.len().div_ceil(8).clamp(1, 3)).max(1) as f32;
        let (width, height) = if single { (164., 92.) } else { (width, width * 0.76) };
        col()
            .absolute()
            .left(fit.p(fit.side() - 4.))
            .w(fit.p(fit.centre + 8.))
            .bottom(fit.p(if skins.len() > 8 { 88. } else { 196. }))
            .items_center()
            .gap(fit.p(10.))
            .child(
                row()
                    .max_w_full()
                    .justify_center()
                    .gap(fit.p(10.))
                    .child(bold(title, fit.p(32.)).truncate().text_color(snow_hi()))
                    .children(owned_toggle),
            )
            .children(variants)
            .when(!skins.is_empty(), |d| {
                d.child(
                    div()
                        .px(fit.p(10.))
                        .py(fit.p(8.))
                        .rounded(fit.p(12.))
                        .bg(alpha(ink0(), 0.68))
                        .border_1()
                        .border_color(alpha(snow(), 0.09))
                        .shadow_md()
                        .child(row().w(fit.p(line * (width + 8.))).flex_wrap().justify_center().gap(fit.p(4.)).children(
                            skins.iter().map(|s| {
                                let on = current.is_some_and(|c| c.id == s.id);
                                let usable = s.is_usable();
                                let has_children = s.child_skins.iter().any(ChildSkin::is_usable);
                                // 若当前选的是这款皮肤的炫彩/臻彩，再点母皮肤可切回原版
                                let can_click = usable && me.skin != s.id;
                                // 小图底下只写皮肤名，后面跟着的英雄名去掉
                                let owner = model.champions.get(&me.champion).map_or("", |c| c.description.as_str());
                                let short = s.name.strip_suffix(owner).map(str::trim_end).filter(|n| !n.is_empty());
                                let image = match store.thumb(&s.tile_path) {
                                    crate::store::Look::Ready(i) => Some(i),
                                    _ => None,
                                };
                                col()
                                    .id(("skin", s.id as u64))
                                    .flex_none()
                                    .w(fit.p(width + 4.))
                                    .items_center()
                                    .gap(fit.p(2.))
                                    .child(
                                        div()
                                            .rounded(fit.p(9.))
                                            .border(px(3.))
                                            .border_color(alpha(gold(), if on { 1. } else { 0. }))
                                            .when(can_click && !on, |d| d.hover(|s| s.border_color(snow())))
                                            .child(
                                                div()
                                                    .relative()
                                                    .w(fit.p(width) - px(4.))
                                                    .h(fit.p(height) - px(4.))
                                                    .rounded(fit.p(7.))
                                                    .bg(ink2())
                                                    .overflow_hidden()
                                                    .children(image.map(|i| cover(i).rounded(fit.p(7.))))
                                                    .when(!usable, |d| d.opacity(0.35))
                                                    .when(has_children, |d| {
                                                        d.child(
                                                            div()
                                                                .absolute()
                                                                .right(fit.p(5.))
                                                                .bottom(fit.p(5.))
                                                                .size(fit.p(8.))
                                                                .rounded_full()
                                                                .bg(gold())
                                                                .border_1()
                                                                .border_color(ink0()),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .when(!single, |d| {
                                        d.child(
                                            div()
                                                .max_w_full()
                                                .truncate()
                                                .text_size(fit.p(14.))
                                                .line_height(fit.p(19.))
                                                .text_color(match () {
                                                    _ if on => snow_hi(),
                                                    _ if usable => snow(),
                                                    _ => fog(),
                                                })
                                                .child(short.unwrap_or(&s.name).to_string()),
                                        )
                                    })
                                    .when(can_click, |d| d.cursor_pointer().on_click(self.act(Intent::Skin(s.id))))
                            }),
                        )),
                )
            })
    }

    /// 当前皮肤的炫彩与臻彩选择条：原版 + 子皮肤（开启“已拥有”时隐藏未拥有子皮肤）。
    fn chromas(&self, store: &Store, parent: &CarouselSkin, selected: i64, owned_only: bool, fit: Fit) -> Div {
        let base_on = selected == parent.id || selected == 0 || !parent.child_skins.iter().any(|c| c.id == selected);
        let base_usable = parent.is_usable();
        let base = row()
            .id(("chroma-base", parent.id as u64))
            .h(fit.p(28.))
            .px(fit.p(10.))
            .justify_center()
            .rounded_full()
            .bg(if base_on { ink3() } else { ink2() })
            .border(px(2.))
            .border_color(if base_on { alpha(gold(), 1.) } else { alpha(snow(), 0.16) })
            .text_size(fit.p(12.))
            .text_color(if base_on { snow_hi() } else { fog() })
            .child("原版")
            .when(base_usable && !base_on, |d| {
                d.cursor_pointer().hover(|s| s.border_color(snow())).on_click(self.act(Intent::Skin(parent.id)))
            });
        row()
            .flex_wrap()
            .justify_center()
            .px(fit.p(12.))
            .py(fit.p(6.))
            .gap(fit.p(8.))
            .rounded(fit.p(20.))
            .bg(alpha(ink0(), 0.72))
            .border_1()
            .border_color(alpha(snow(), 0.10))
            .child(base)
            .children(parent.child_skins.iter().filter(|c| !owned_only || c.is_usable() || c.id == selected).map(|c| {
                let on = selected == c.id;
                let usable = c.is_usable();
                let preview_path = if !c.tile_path.is_empty() {
                    c.tile_path.as_str()
                } else if !c.chroma_preview_path.is_empty() {
                    c.chroma_preview_path.as_str()
                } else {
                    ""
                };
                // 臻彩通常带有独立 tilePath 或 splashPath，用小缩略图显示；常规炫彩用双色圆点
                let is_mythic = !c.tile_path.is_empty() || (!c.splash_path.is_empty() && c.splash_path != parent.splash_path);
                let face: gpui::AnyElement = if is_mythic || c.colors.is_empty() {
                    let img_opt = match store.thumb(preview_path) {
                        crate::store::Look::Ready(i) => Some(i),
                        _ => None,
                    };
                    let has_img = img_opt.is_some();
                    div()
                        .relative()
                        .w(fit.p(38.))
                        .h(fit.p(24.))
                        .rounded(fit.p(6.))
                        .bg(ink2())
                        .overflow_hidden()
                        .children(img_opt.map(|i| cover(i).rounded(fit.p(6.))))
                        .when(!has_img, |d| d.child(swatch(&c.colors, fit.p(24.))))
                        .into_any_element()
                } else {
                    swatch(&c.colors, fit.p(24.)).into_any_element()
                };
                let pill = row()
                    .id(("chroma", c.id as u64))
                    .p(px(2.))
                    .rounded(if is_mythic || c.colors.is_empty() { fit.p(8.) } else { fit.p(16.) })
                    .border(px(2.))
                    .border_color(if on { alpha(gold(), 1.) } else { alpha(snow(), 0.14) })
                    .when(!usable, |d| d.opacity(0.3))
                    .when(usable && !on, |d| {
                        d.cursor_pointer().hover(|s| s.border_color(snow())).on_click(self.act(Intent::Skin(c.id)))
                    })
                    .child(face);
                let label = if c.display_name().is_empty() { "炫彩".to_string() } else { c.display_name().to_string() };
                named(pill, label)
            }))
    }

    /// 锁定或禁用，按钮上就写着是谁。
    fn lock(&self, board: &Board, fit: Fit, cx: &Context<Self>) -> Option<Div> {
        let store = self.store.read(cx);
        let model = &store.model;
        if board.form != Form::Grid || board.stage == Stage::Planning || locked(board).is_some() {
            return None;
        }
        let selected = model.selected().unwrap_or(0);
        let banning = board.stage == Stage::MyBan;
        let verb = if banning { "禁用" } else { "锁定" };
        let state = board.my_action.as_ref().and_then(|a| model.ops.state(OpKey::CompleteAction(a.id)));
        let (label, click) = match state {
            Some(OpState::InFlight { .. }) => (format!("正在{verb}…"), None),
            Some(OpState::Checking { .. }) => ("正在核对…".into(), None),
            _ => (verb.into(), model.lock_target().map(|_| self.act(Intent::Lock))),
        };
        // 只有两件事值得写出来：选不了，和会误伤队友
        let warning = match board.stage {
            Stage::MyBan if board.wanted_by_ally(selected) => Some(("队友预选", warn())),
            Stage::MyPick if selected > 0 && board.taken(selected) => Some(("已被禁用或选走", foe_hi())),
            _ => None,
        };
        let (bg, bright, ink) = match () {
            _ if click.is_none() => (ink2(), ink2(), mist()),
            _ if banning => (foe(), foe_hi(), snow_hi()),
            _ => (gold(), gold_hi(), gold_ink()),
        };
        let name = model.champion_name(selected).to_string();
        let button = col()
            .id("lock")
            .occlude()
            .w(fit.p(240.))
            .h(fit.p(62.))
            .items_center()
            .justify_center()
            .rounded(fit.p(10.))
            .bg(bg)
            .text_color(ink)
            .child(bold(label, fit.p(24.)).line_height(fit.p(29.)))
            .when(!name.is_empty(), |d| {
                d.child(div().text_size(fit.p(15.)).line_height(fit.p(20.)).font_weight(gpui::FontWeight::MEDIUM).child(name))
            })
            .map(|d| match click {
                Some(f) => d.cursor_pointer().hover(move |s| s.bg(bright)).active(|s| s.opacity(0.85)).on_click(f),
                None => d.cursor_default(),
            });
        Some(
            row()
                .absolute()
                .left(fit.p(fit.w / 2. - 120.))
                .top(fit.p(fit.lock()))
                .gap(fit.p(16.))
                .child(button)
                .children(warning.map(|(text, tint)| bold(text, fit.p(18.)).whitespace_nowrap().text_color(tint))),
        )
    }

    // ------------------------------------------------------------ 底部

    /// 符文和召唤师技能。海斗（KIWI）不使用局外符文页，只显示召唤师技能。
    fn kit(&self, fit: Fit, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let model = &store.model;
        let spells = model.board.as_ref().and_then(|b| b.me()).map_or([0, 0], |m| m.spells);
        let has_runes = model.has_runes();
        let page = model.current_page();
        let editable = page.is_some_and(|p| p.is_editable);
        let target = page.filter(|_| editable).map_or(0, |p| p.id);
        let side = fit.p(48.);
        let pages = row()
            .id("page")
            .w(fit.p(241.))
            .h(side)
            .px(fit.p(12.))
            .gap(fit.p(10.))
            .rounded(fit.p(8.))
            .bg(ink2())
            .border_1()
            .border_color(alpha(snow(), 0.08))
            .cursor_pointer()
            .hover(|s| s.bg(ink3()))
            .child(perk(store, page.and_then(|p| p.selected_perk_ids.first().copied()).unwrap_or(0), fit.p(34.)))
            .child(bold(page.map_or("没有符文页".into(), |p| p.name.clone()), fit.p(15.)).flex_1().min_w_0().truncate())
            .child(icon(Icon::Up, fit.p(16.), fog()))
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if this.rune_hover != *over {
                    this.rune_hover = *over;
                    cx.notify();
                }
            }))
            .on_click(self.opens(Which::Page, cx));
        row()
            .absolute()
            .left(fit.p(fit.side()))
            .w(fit.p(fit.centre))
            .bottom(fit.p(20.))
            .justify_center()
            .gap(fit.p(8.))
            .when(has_runes, |d| {
                d.child(icon_button(
                    "edit-page",
                    if editable { Icon::Edit } else { Icon::Add },
                    if editable { "编辑符文" } else { "新建符文页" },
                    Tone::Outline,
                    side,
                    Some(Box::new(cx.listener(move |this, _, _, cx| this.open_runes(target, cx)))),
                ))
                .child(pages)
            })
            .children((0..2).map(|slot| {
                let button = div()
                    .id(("slot", slot as u64))
                    .rounded(fit.p(8.))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.8))
                    .child(spell_face(store, spells[slot], fit.p(50.), fit.p(8.)))
                    .on_click(self.opens(Which::Spell(slot), cx));
                named(button, model.spells.get(&spells[slot]).map_or("召唤师技能".to_string(), |s| s.name.clone()))
            }))
    }

    /// 悬停底栏当前符文页时浮现的紧凑全套预览（主系 + 副系 + 3 个属性小符文），不改动底栏尺寸与位置。
    fn rune_preview(&self, fit: Fit, cx: &Context<Self>) -> Option<Div> {
        if !self.rune_hover || self.menu.is_some() || self.runes.is_some() {
            return None;
        }
        let store = self.store.read(cx);
        let model = &store.model;
        if !model.has_runes() {
            return None;
        }
        let page = model.current_page()?;
        let draft = flow::runes::RuneDraft::from_page(page);
        let style_meta = |id: i64| model.styles.iter().find(|s| s.id == id);
        let primary = style_meta(draft.primary);
        let sub = style_meta(draft.sub);
        let perk_chip = |id: i64, size: f32, bright: bool| {
            let label = model.perks.get(&id).map_or(String::new(), |p| p.name.clone());
            row().gap(fit.p(5.)).child(perk(store, id, fit.p(size)).rounded_full()).when(!label.is_empty(), |d| {
                d.child(
                    div()
                        .max_w(fit.p(84.))
                        .truncate()
                        .text_size(fit.p(11.5))
                        .text_color(if bright { snow_hi() } else { fog() })
                        .child(label),
                )
            })
        };
        let card = col()
            .p(fit.p(12.))
            .gap(fit.p(10.))
            .rounded(RADIUS)
            .bg(alpha(ink1(), 0.96))
            .border_1()
            .border_color(brass_line_mid())
            .shadow_lg()
            .child(
                row()
                    .gap(fit.p(10.))
                    .pb(fit.p(6.))
                    .border_b_1()
                    .border_color(soft_line())
                    .children(primary.map(|s| {
                        row()
                            .gap(fit.p(5.))
                            .child(div().size(fit.p(16.)).children(store.picture(&s.icon_path).map(|i| gpui::img(i).size_full())))
                            .child(bold(s.name.clone(), fit.p(12.5)).text_color(gold_hi()))
                    }))
                    .children(sub.map(|s| {
                        row()
                            .gap(fit.p(5.))
                            .child(note("·").text_color(mist()))
                            .child(div().size(fit.p(15.)).children(store.picture(&s.icon_path).map(|i| gpui::img(i).size_full())))
                            .child(bold(s.name.clone(), fit.p(12.)).text_color(snow()))
                    }))
                    .child(div().flex_1())
                    .child(note(page.name.clone()).text_size(fit.p(11.5)).text_color(mist()).max_w(fit.p(140.)).truncate()),
            )
            .child(
                row().gap(fit.p(10.)).children(
                    draft
                        .main
                        .iter()
                        .copied()
                        .enumerate()
                        .filter(|&(_, id)| id > 0)
                        .map(|(i, id)| perk_chip(id, if i == 0 { 28. } else { 22. }, i == 0)),
                ),
            )
            .child(
                row()
                    .gap(fit.p(10.))
                    .children(draft.second.iter().copied().filter(|&id| id > 0).map(|id| perk_chip(id, 20., false)))
                    .when(draft.shards.iter().any(|&id| id > 0), |d| {
                        d.child(div().w(px(1.)).h(fit.p(16.)).bg(soft_line())).child(
                            row().gap(fit.p(6.)).children(
                                draft
                                    .shards
                                    .iter()
                                    .copied()
                                    .filter(|&id| id > 0)
                                    .map(|id| perk(store, id, fit.p(18.)).rounded_full().border_1().border_color(brass_line())),
                            ),
                        )
                    }),
            );
        Some(row().absolute().left(fit.p(fit.side())).w(fit.p(fit.centre)).bottom(fit.p(76.)).justify_center().child(card))
    }

    fn exits(&self, fit: Fit, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let model = &store.model;
        let official = matches!(model.ux.mode, UxMode::Official | UxMode::GaveUp);
        let side = fit.p(44.);
        row()
            .absolute()
            .right(fit.p(20.))
            .bottom(fit.p(24.))
            .gap(fit.p(8.))
            .child(icon_button("quit", Icon::Leave, "退出选人", Tone::Outline, side, Some(self.opens(Which::Quit, cx))))
            .when(official, |d| {
                let click = Some(self.act(Intent::TakeOver));
                d.child(icon_button("take-over", Icon::CloseOfficial, "关掉官方界面", Tone::Gold, side, click))
            })
            .child(icon_button(
                "official",
                Icon::Official,
                "切回官方界面",
                Tone::Outline,
                side,
                (!opening(store)).then(|| self.act(Intent::HandBack)),
            ))
    }
}

fn opening(store: &Store) -> bool {
    store.model.ops.busy(OpKey::LaunchUx) || store.model.ops.busy(OpKey::ShowUx)
}

fn visible_skins(skins: &[CarouselSkin], current_id: Option<i64>, owned_only: bool) -> Vec<&CarouselSkin> {
    if !owned_only {
        return skins.iter().collect();
    }
    skins.iter().filter(|s| s.is_usable() || current_id == Some(s.id)).collect()
}

fn parse_hex(hex: &str) -> Option<Rgba> {
    let raw = hex.trim().trim_start_matches('#');
    u32::from_str_radix(raw, 16).ok().filter(|_| raw.len() == 6).map(rgb)
}

/// 炫彩双色圆点：斜切两半展示主副色调。
fn swatch(colors: &[String], side: Pixels) -> Div {
    let a = colors.first().and_then(|c| parse_hex(c)).unwrap_or_else(gold);
    let b = colors.get(1).and_then(|c| parse_hex(c)).unwrap_or(a);
    div().size(side).rounded_full().overflow_hidden().child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                window.paint_quad(fill(bounds, a).corner_radii(bounds.size.width / 2.));
                let mut tri = PathBuilder::fill();
                tri.move_to(point(bounds.right(), bounds.top()));
                tri.line_to(point(bounds.right(), bounds.bottom()));
                tri.line_to(point(bounds.left(), bounds.bottom()));
                tri.close();
                if let Ok(path) = tri.build() {
                    window.paint_path(path, b);
                }
            },
        )
        .size_full(),
    )
}

/// 我已经锁定，没有别的动作要做。
pub fn locked(board: &Board) -> Option<&Seat> {
    board.me().filter(|m| m.locked && board.my_action.is_none())
}

fn centred(child: Div) -> Div {
    div().absolute().inset_0().flex().items_center().justify_center().child(child)
}

/// 圆头像；轮到这个人时外面一圈亮边，只是意向时压暗。
fn portrait(store: &Store, id: i64, ring: Option<gpui::Rgba>, dim: bool, fit: Fit) -> Div {
    div()
        .relative()
        .flex_none()
        .rounded_full()
        .border(fit.p(3.))
        .border_color(ring.map_or(alpha(gold(), 0.), |c| alpha(c, 1.)))
        .child(face(store, id, fit.p(78.), fit.p(39.)).when(id <= 0, |d| d.bg(ink3())).when(dim, |d| d.opacity(0.55)))
}

impl Render for ChampSelect {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let Some(board) = &store.model.board else { return div() };
        let fit = Fit::new(window);
        let way_out = self.way_out(fit, cx);
        let me = locked(board);
        let choosing = board.form == Form::Cards && board.my_action.is_some();
        let stuck = way_out.is_some();
        let (before, icons) = (store.waits(), store.icons_epoch());
        let page = div()
            .relative()
            .size_full()
            .children(self.bans(board, fit, cx))
            .children(self.bench(fit, cx))
            .children(board.allies.iter().enumerate().map(|(i, s)| self.ally(i, s, fit, cx)))
            .children(board.enemies.iter().enumerate().map(|(i, s)| self.enemy(i, s, fit, cx)))
            .when(choosing && !stuck, |d| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(fit.p(138.))
                        .flex()
                        .justify_center()
                        .child(bold("选择你的英雄", fit.p(32.)).text_color(gold())),
                )
            })
            .children(way_out)
            .children(me.map(|me| self.skins(me, fit, cx)))
            .when(!stuck, |d| d.children(self.lock(board, fit, cx)))
            // 选卡片时先不摆符文，免得抢眼
            .when(!choosing, |d| d.child(self.kit(fit, cx)).children(self.rune_preview(fit, cx)))
            .child(self.exits(fit, cx));
        let hungry = store.waits() != before;
        (self.hungry, self.icons) = (hungry, icons);
        page
    }
}

// ---------------------------------------------------------------- 弹出的小菜单

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Spell(usize),
    Page,
    Quit,
}

pub struct MenuClosed;

/// 从底部弹出的菜单。由外壳画在格子上面；点别处就收起。
pub struct Menu {
    store: Entity<Store>,
    which: Which,
}

impl EventEmitter<MenuClosed> for Menu {}

impl Menu {
    fn new(store: Entity<Store>, which: Which, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self { store, which }
    }

    /// 做这件事并收起菜单。
    fn choose(&self, intent: Option<Intent>, cx: &Context<Self>) -> Click {
        Box::new(cx.listener(move |this, _, _, cx| {
            if let Some(intent) = intent.clone() {
                this.store.update(cx, |s, cx| s.act(intent, cx));
            }
            cx.emit(MenuClosed);
        }))
    }

    fn spells(&self, slot: usize, fit: Fit, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let model = &store.model;
        let now = model.board.as_ref().and_then(|b| b.me()).map_or([0, 0], |m| m.spells);
        let mode = model.game_mode();
        // 海克斯大乱斗的技能沿用大乱斗那一套；清单里没有单列时按大乱斗显示
        let known = model.spells.values().any(|s| s.game_modes.iter().any(|m| m == mode));
        let mode = if known { mode } else { "ARAM" };
        let mut list: Vec<_> =
            model.spells.values().filter(|s| !s.name.is_empty() && s.game_modes.iter().any(|m| m == mode)).collect();
        list.sort_by_key(|s| s.id);
        row().w(fit.p(4. * 80.)).flex_wrap().items_start().children(list.into_iter().map(|s| {
            let on = now[slot] == s.id;
            col()
                .id(("spell", s.id as u64))
                .w(fit.p(80.))
                .py(fit.p(6.))
                .items_center()
                .gap(fit.p(3.))
                .cursor_pointer()
                .rounded(fit.p(8.))
                .hover(|s| s.bg(ink3()))
                .child(
                    div()
                        .rounded(fit.p(10.))
                        .border(px(2.))
                        .border_color(alpha(gold(), if on { 1. } else { 0. }))
                        .child(spell_face(store, s.id, fit.p(54.), fit.p(8.))),
                )
                .child(div().text_size(fit.p(14.)).text_color(if on { snow_hi() } else { fog() }).child(s.name.clone()))
                .on_click(self.choose(Some(Intent::Spell { slot, id: s.id }), cx))
        }))
    }

    fn pages(&self, fit: Fit, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let list = col().id("pages").max_h(fit.p(400.)).overflow_y_scroll().children(store.model.pages.iter().map(|p| {
            row()
                .id(("page", p.id as u64))
                .flex_none()
                .h(fit.p(46.))
                .px(fit.p(10.))
                .gap(fit.p(10.))
                .rounded(fit.p(8.))
                .cursor_pointer()
                .hover(|s| s.bg(ink3()))
                .when(p.current, |d| d.bg(ink3()))
                .child(perk(store, p.selected_perk_ids.first().copied().unwrap_or(0), fit.p(30.)))
                .child(div().flex_1().min_w_0().truncate().text_size(fit.p(15.)).child(p.name.clone()))
                .on_click(self.choose(Some(Intent::SelectPage(p.id)), cx))
        }));
        col().w(fit.p(280.)).child(list)
    }

    fn quit(&self, fit: Fit, cx: &Context<Self>) -> Div {
        col().p(fit.p(8.)).gap(fit.p(14.)).child(bold("会受排队惩罚", fit.p(18.)).text_color(warn())).child(
            row()
                .gap(fit.p(8.))
                .child(button("quit-yes", "确定退出", Tone::Danger, Some(self.choose(Some(Intent::Dodge), cx))).h(px(40.)))
                .child(button("quit-no", "取消", Tone::Outline, Some(self.choose(None, cx))).h(px(40.))),
        )
    }
}

impl Render for Menu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fit = Fit::new(window);
        let body = match self.which {
            Which::Spell(slot) => self.spells(slot, fit, cx),
            Which::Page => self.pages(fit, cx),
            Which::Quit => self.quit(fit, cx),
        };
        let place = div().absolute().bottom(fit.p(78.)).flex();
        let place = match self.which {
            Which::Quit => place.right(fit.p(20.)),
            _ => place.left_0().right_0().justify_center(),
        };
        let panel = div()
            .id("menu")
            .occlude()
            .p(fit.p(10.))
            .rounded(fit.p(10.))
            .bg(ink2())
            .border_1()
            .border_color(ink3())
            .shadow_lg()
            .child(body);
        div()
            .id("menu-outside")
            .absolute()
            .inset_0()
            .occlude()
            .on_click(self.choose(None, cx))
            .child(place.child(enter("menu", div().child(panel.on_click(|_, _, cx| cx.stop_propagation())))))
    }
}

// ---------------------------------------------------------------- 海斗的卡片

/// 发到手的几张英雄卡片。点一下就选定，只提交一次；没成会恢复可点。
/// 单独成一个视图：鼠标在卡片上来回时，座位和备战席不用跟着重画。
pub struct Cards {
    store: Entity<Store>,
    hall: Arc<HallView>,
    dealt: Dealt,
}

/// 画面由这些决定：已经点了哪张、共有几个英雄的资料，每张卡的英雄、能不能点、用的是哪张图。
type Dealt = (Option<i64>, usize, Vec<(i64, bool, Option<gpui::ImageId>)>);

impl Cards {
    fn new(store: Entity<Store>, insight: Entity<Insight>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this: &mut Self, store, cx| {
            let now = Self::dealt(store.read(cx));
            if now != this.dealt {
                this.dealt = now;
                cx.notify();
            }
        })
        .detach();
        cx.observe(&insight, |this: &mut Self, insight, cx| {
            let hall = &insight.read(cx).hall;
            if !Arc::ptr_eq(hall, &this.hall) {
                this.hall = hall.clone();
                cx.notify();
            }
        })
        .detach();
        let dealt = Self::dealt(store.read(cx));
        Self { store, hall: Arc::default(), dealt }
    }

    fn dealt(store: &Store) -> Dealt {
        let model = &store.model;
        let action = model.board.as_ref().and_then(|b| b.my_action.as_ref()).map(|a| a.id);
        let taken = action.is_some_and(|id| {
            matches!(
                model.ops.state(OpKey::CompleteAction(id)),
                Some(OpState::InFlight { .. } | OpState::Checking { .. } | OpState::Done)
            )
        });
        let chosen = model.selected().filter(|_| taken);
        let card = |&id: &i64| (id, chosen.is_none() && model.can_pick(id), store.champion_tile(id, 0).map(|i| i.id));
        (chosen, model.champions.len(), model.cards.iter().map(card).collect())
    }
}

impl Render for Cards {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fit = Fit::new(window);
        let store = self.store.read(cx);
        let model = &store.model;
        let (chosen, _, cards) = Self::dealt(store);
        let top = 225. + (fit.h - 900.) / 2.;
        // 张数按后台给的来；万一很多就缩窄，保证放得下
        let count = cards.len().max(1) as f32;
        let width = ((fit.centre - 20. * (count - 1.)) / count).min(250.);
        row().absolute().left_0().right_0().top(fit.p(top)).justify_center().gap(fit.p(20.)).children(
            cards.into_iter().enumerate().map(|(nth, (id, live, _))| {
                let on = chosen == Some(id);
                let click = live.then(|| act(&self.store, Intent::Take(id)));
                let tags = model.champions.get(&id).map(|c| c.roles.iter().map(|r| text::role(r)).collect::<Vec<_>>());
                let face = div()
                    .id(("card", id as u64))
                    .relative()
                    .w(fit.p(width))
                    .h(fit.p(375.))
                    .rounded(fit.p(14.))
                    .overflow_hidden()
                    .bg(ink2())
                    .children(store.champion_tile(id, 0).map(|i| cover(i).rounded(fit.p(14.))))
                    .child(fade_up(ink0(), 0.05, 0.42).rounded(fit.p(14.)))
                    .child(
                        col()
                            .absolute()
                            .left(fit.p(12.))
                            .right(fit.p(12.))
                            .bottom(fit.p(24.))
                            .items_center()
                            .gap(fit.p(4.))
                            .child(div().text_size(fit.p(15.)).text_color(fog()).child(tags.unwrap_or_default().join(" ")))
                            .child(bold(model.champion_name(id).to_string(), fit.p(24.)).truncate().text_color(snow_hi())),
                    )
                    // 胜率压在左上角，没有数据就空着，名字不用让位
                    .children(self.hall.rate(id).map(|sample| {
                        let small = sample.games < FEW_BASE;
                        col()
                            .absolute()
                            .left(fit.p(12.))
                            .top(fit.p(12.))
                            .px(fit.p(10.))
                            .py(fit.p(5.))
                            .rounded(fit.p(8.))
                            .bg(alpha(ink0(), 0.82))
                            .child(bold(text::percent(sample.win_rate), fit.p(22.)).text_color(if small {
                                fog()
                            } else {
                                snow_hi()
                            }))
                            .child(
                                div()
                                    .text_size(fit.p(13.))
                                    .line_height(fit.p(17.))
                                    .text_color(if small { mist() } else { fog() })
                                    .child(text::games(sample.games)),
                            )
                    }))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(fit.p(14.))
                            .border(px(4.))
                            .border_color(alpha(gold(), if on { 1. } else { 0. }))
                            .when(click.is_some(), |d| d.group_hover("card", |s| s.border_color(snow()))),
                    )
                    .group("card")
                    .when_some(click, |d, f| d.cursor_pointer().on_click(f));
                let dim = chosen.is_some() && !on;
                let face = div().child(face).with_animation(
                    ("dim", id as u64 * 2 + dim as u64),
                    Animation::new(Duration::from_millis(150)).with_max_fps(60.),
                    move |d, t| if dim { d.opacity(1. - 0.75 * t) } else { d },
                );
                // 像发牌一样依次升上来，每张只播一次
                let late = 70. * nth as f32;
                div().relative().child(face).with_animation(
                    ("deal", id as u64),
                    Animation::new(Duration::from_millis(260 + late as u64)).with_max_fps(60.),
                    move |d, t| {
                        let t = ((t * (260. + late) - late) / 260.).clamp(0., 1.);
                        let t = 1. - (1. - t).powi(4);
                        d.opacity(t).top(px((1. - t) * 40.))
                    },
                )
            }),
        )
    }
}

// ---------------------------------------------------------------- 倒计时

/// 倒计时单独成一个视图：它在动的时候，其余界面不重绘。铺满整窗，但只画顶部和自己那一行的数字。
pub struct Countdown {
    store: Entity<Store>,
    /// 上面盖着符文编辑，自己那一行的数字先不画
    pub covered: bool,
}

impl Countdown {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self { store, covered: false }
    }
}

fn stage_title(board: &Board) -> SharedString {
    let picking = |act| board.allies.iter().chain(&board.enemies).any(|s| s.acting == Some(act));
    match board.stage {
        _ if board.form != Form::Grid => "".into(),
        Stage::Planning => "预选英雄".into(),
        Stage::MyBan => "轮到你禁用".into(),
        Stage::WaitBan => "禁用进行中".into(),
        Stage::MyPick => "轮到你选择".into(),
        Stage::WaitPick => {
            let ally: Vec<String> = board.allies.iter().filter(|s| s.acting.is_some()).map(|s| s.floor.to_string()).collect();
            match () {
                _ if !ally.is_empty() => format!("等待 {} 楼选择", ally.join("、")).into(),
                _ if picking(Acting::Pick) => "对方正在选择".into(),
                _ => "双方禁用已公布".into(),
            }
        }
        Stage::Finalizing => "最后调整".into(),
        Stage::Starting => "即将进入游戏".into(),
    }
}

impl Render for Countdown {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fit = Fit::new(window);
        let store = self.store.read(cx);
        let model = &store.model;
        let Some(board) = &model.board else { return div().into_any_element() };
        let title = stage_title(board);
        let mine = matches!(board.stage, Stage::MyBan | Stage::MyPick);
        let tone = match board.stage {
            Stage::MyBan => foe_hi(),
            Stage::MyPick => gold(),
            _ => snow(),
        };
        // 左边的条是己方，右边的是对方；谁在动作谁的条在走
        let theirs = board.enemies.iter().any(|s| s.acting.is_some());
        let ours = !theirs || board.allies.iter().any(|s| s.acting.is_some());
        // 自己那一行也放一个大数字，眼睛不用来回跑
        let seat = board.allies.iter().position(|s| s.me && s.acting.is_some()).filter(|_| mine && !self.covered);
        let lane = board.me().is_some_and(|m| !text::position(&m.position).is_empty());
        let (now, deadline, total) = (store.now(), model.deadline, model.phase_total.max(1));
        let left = deadline.map_or(0, |d| d.saturating_sub(now));
        let face = move |left: f32| {
            let seconds = (left / 1000.).ceil() as u64;
            let urgent = mine && seconds <= 5;
            let text: SharedString = if deadline.is_some() { seconds.to_string() } else { "—".into() }.into();
            let color = if urgent { foe_hi() } else { tone };
            let share = (left / total as f32).clamp(0., 1.);
            // 一根条最多两个方块，直接画，不给每个方块单独建元素
            let bar = |right: bool, on: bool, color: gpui::Rgba| {
                let radius = fit.p(2.);
                canvas(
                    |_, _, _| (),
                    move |b, _, window, _| {
                        window.paint_quad(fill(b, alpha(fog(), 0.22)).corner_radii(radius));
                        if on {
                            let mut lit = b;
                            lit.size.width = b.size.width * share;
                            if !right {
                                lit.origin.x = b.right() - lit.size.width;
                            }
                            window.paint_quad(fill(lit, color).corner_radii(radius));
                        }
                    },
                )
                .w(fit.p(270.))
                .h(fit.p(4.))
            };
            let titled = !title.is_empty();
            div()
                .size_full()
                .relative()
                .child(
                    col()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(fit.p(if titled { 16. } else { 91. }))
                        .items_center()
                        .when(titled, |d| {
                            d.child(bold(title.clone(), fit.p(26.)).line_height(fit.p(34.)).text_color(if mine {
                                color
                            } else {
                                snow_hi()
                            }))
                        })
                        .child(
                            row()
                                .child(bar(false, ours, color))
                                .child(
                                    bold(text.clone(), fit.p(44.))
                                        .line_height(fit.p(50.))
                                        .w(fit.p(100.))
                                        .text_center()
                                        .text_color(color),
                                )
                                .child(bar(true, theirs, foe())),
                        ),
                )
                .children(seat.map(|nth| {
                    div()
                        .absolute()
                        .left_0()
                        .w(fit.p(fit.side() - if lane { 50. } else { 14. }))
                        .top(fit.p(SEAT_TOP + SEAT_STEP * nth as f32 + 28.))
                        .text_right()
                        .child(bold(text, fit.p(32.)).line_height(fit.p(44.)).text_color(if urgent {
                            foe_hi()
                        } else {
                            snow_hi()
                        }))
                }))
        };
        if left == 0 {
            return face(0.).into_any_element();
        }
        // 数字每秒变一次，条每秒只动十几个像素，10 帧时每步不到一像素，足够顺滑；到点后动画结束，不再重绘。
        let id = SharedString::from(format!("clock-{}", deadline.unwrap_or(0)));
        div()
            .size_full()
            .with_animation(id, Animation::new(Duration::from_millis(left)).with_max_fps(10.), move |d, t| {
                d.child(face(left as f32 * (1. - t)))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_leaves_room_on_both_sides() {
        for (w, h) in [(1240., 760.), (1440., 900.), (1920., 1080.), (2560., 1440.), (1280., 1000.)] {
            let fit = Fit::of(w, h);
            assert!(fit.h >= 899., "{w}x{h} 高度不够摆下稿子");
            assert!(fit.side() * fit.k >= 290., "{w}x{h} 两侧太窄");
            assert!(fit.lock() > SEAT_TOP + SEAT_STEP * 5.);
        }
    }

    #[test]
    fn owned_skins_filter_keeps_usable_and_currently_equipped() {
        let mk = |id: i64, owned: bool| CarouselSkin { id, champion_id: 1, unlocked: owned, ..Default::default() };
        let all = vec![mk(1000, true), mk(1001, false), mk(1002, false), mk(1003, true)];
        let full: Vec<i64> = visible_skins(&all, Some(1001), false).into_iter().map(|s| s.id).collect();
        assert_eq!(full, vec![1000, 1001, 1002, 1003]);
        let owned: Vec<i64> = visible_skins(&all, Some(1001), true).into_iter().map(|s| s.id).collect();
        assert_eq!(owned, vec![1000, 1001, 1003], "未拥有但当前已装备的皮肤应保留，其余未拥有皮肤过滤");
    }
}
