//! 选人页右下的数据面板：推荐英雄、出装符文、正在看的那个人的战绩。
//! 平时只占右列空着的那一块；点开后往上长，盖住的只有对面名单，格子、锁定键和备战席都碰不到。

use flow::{Form, Intent, OpKey, OpState, Seat, champ::Board};
use gpui::{
    AnyElement, App, Bounds, Context, Div, Entity, IntoElement, Pixels, Render, SharedString, UniformListScrollHandle, Window,
    div, point, prelude::*, px, size, uniform_list,
};
use insights::{Candidate, Choice, FEW_BASE, FEW_MATCHUP, HallMode, Lane, Pick, Rarity, RuneIssue, RuneSet, Sample, Section};

use crate::{
    champ::{Fit, locked},
    icons::{Icon, icon, named},
    insight::{Insight, Turns},
    people::{self, NoteBox, rate, waiting},
    store::Store,
    text,
    theme::*,
    widgets::*,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Picks,
    Build,
    Record,
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Picks => "推荐",
            Tab::Build => "出装",
            Tab::Record => "战绩",
        }
    }
}

pub struct Side {
    store: Entity<Store>,
    insight: Entity<Insight>,
    /// 用户自己选的页；空表示跟着进度走：没锁看推荐，锁了看出装
    tab: Option<Tab>,
    pub wide: bool,
    /// 符文页满了，等用户挑一页改写
    full: Option<Vec<(i64, String)>>,
    /// 推荐的符文客户端里没有
    outdated: bool,
    note: Entity<NoteBox>,
    scroll: UniformListScrollHandle,
    was_locked: bool,
    seen: Vec<i64>,
    /// 哪一页、在看谁、数据换过几次
    data: (Tab, Option<i64>, Turns),
    /// 上次画的时候缺图，以及那时图到了第几批
    hungry: bool,
    icons: i64,
}

impl Side {
    pub fn new(store: Entity<Store>, insight: Entity<Insight>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this: &mut Self, store, cx| {
            let store = store.read(cx);
            let done = store.model.board.as_ref().and_then(locked).is_some();
            if store.model.board.is_none() {
                (this.tab, this.wide, this.full, this.outdated) = (None, false, None, false);
            } else if done && !this.was_locked {
                // 刚锁定，出装该出来了
                this.tab = None;
            }
            this.was_locked = done;
            let now = print(store);
            // 只有自己缺图时，才在来了新图后重画
            let fed = this.hungry && store.icons_epoch() != this.icons;
            if fed || now != this.seen {
                this.seen = now;
                cx.notify();
            }
        })
        .detach();
        cx.observe(&insight, |this, insight, cx| {
            this.follow_note(cx);
            let Some(board) = &this.store.read(cx).model.board else { return };
            let now = this.current(board, &this.tabs(board, cx));
            // 只看这一页用得到的：推荐页开着时，出装换了不用重画
            let (focus, mut turns) = (insight.read(cx).focus, insight.read(cx).turns);
            if now != Tab::Build {
                turns.loadout = 0;
            }
            if now != Tab::Record {
                turns.players = 0;
            }
            if this.data != (now, focus, turns) {
                this.data = (now, focus, turns);
                cx.notify();
            }
        })
        .detach();
        let note = cx.new(|cx| NoteBox::new(insight.clone(), cx));
        Self {
            store,
            insight,
            tab: None,
            wide: false,
            full: None,
            outdated: false,
            note,
            scroll: UniformListScrollHandle::new(),
            was_locked: false,
            seen: vec![],
            data: (Tab::Picks, None, Turns::default()),
            hungry: false,
            icons: 0,
        }
    }

    pub fn show(&mut self, tab: Tab, wide: bool, cx: &mut Context<Self>) {
        (self.tab, self.wide, self.full) = (Some(tab), wide, None);
        cx.notify();
    }

    fn follow_note(&mut self, cx: &mut Context<Self>) {
        let insight = self.insight.read(cx);
        let card = insight.seat(self.store.read(cx)).and_then(|s| insight.card(s.cell)).filter(|c| !c.me);
        if let Some((puuid, name)) = card.map(|c| (c.puuid.clone(), c.name.clone())) {
            self.note.update(cx, |n, cx| n.show(&puuid, &name, cx));
        }
    }

    /// 占窗口的哪一块。
    pub fn place(&self, window: &Window) -> Bounds<Pixels> {
        let fit = Fit::new(window);
        let top = if self.wide { 108. } else { 624. };
        Bounds {
            origin: point(fit.p(fit.w - fit.side() + 6.), fit.p(top)),
            size: size(fit.p(fit.side() - 14.), fit.p(fit.h - 78. - top)),
        }
    }

    fn tabs(&self, board: &Board, cx: &App) -> Vec<Tab> {
        match self.insight.read(cx).hall.mode {
            Some(HallMode::Kiwi) => vec![Tab::Build, Tab::Record],
            Some(HallMode::Aram) => vec![Tab::Record],
            None if board.form == Form::Grid => vec![Tab::Picks, Tab::Build, Tab::Record],
            None => vec![Tab::Record],
        }
    }

    fn current(&self, board: &Board, tabs: &[Tab]) -> Tab {
        let auto = if locked(board).is_some() || tabs[0] != Tab::Picks { Tab::Build } else { Tab::Picks };
        self.tab.filter(|t| tabs.contains(t)).unwrap_or(if tabs.contains(&auto) { auto } else { tabs[0] })
    }

    fn header(&self, seat: &Seat, tabs: &[Tab], now: Tab, fit: Fit, cx: &Context<Self>) -> Div {
        let wide = self.wide;
        let more = row()
            .id("more")
            .w(fit.p(40.).max(px(40.)))
            .h(fit.p(34.))
            .justify_center()
            .rounded(fit.p(8.))
            .cursor_pointer()
            .hover(|s| s.bg(ink3()))
            .child(icon(if wide { Icon::Down } else { Icon::Up }, fit.p(16.), fog()))
            .on_click(cx.listener(|this, _, _, cx| {
                this.wide = !this.wide;
                cx.notify();
            }));
        let whose = (!seat.me).then(|| {
            let back = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                let cell = this.insight.read(cx).seat(this.store.read(cx)).map(|s| s.cell);
                if let Some(cell) = cell {
                    this.insight.update(cx, |i, cx| i.look(cell, cx));
                }
            });
            row()
                .id("whose")
                .gap(fit.p(4.))
                .px(fit.p(6.))
                .h(fit.p(28.))
                .rounded(fit.p(6.))
                .bg(alpha(ink3(), 0.8))
                .text_size(fit.p(13.))
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|s| s.bg(ink3()))
                .child(format!("{} 楼", seat.floor))
                .child(icon(Icon::No, fit.p(12.), fog()))
                .on_click(back)
        });
        row()
            .flex_none()
            .h(fit.p(36.))
            .children(tabs.iter().map(|&tab| {
                let on = tab == now;
                row()
                    .id(tab.label())
                    .h(fit.p(34.))
                    .px(fit.p(10.))
                    .cursor_pointer()
                    .text_size(fit.p(14.))
                    .text_color(if on { snow_hi() } else { fog() })
                    .hover(|s| s.text_color(snow_hi()))
                    .child(
                        div()
                            .h_full()
                            .flex()
                            .items_center()
                            .border_b_2()
                            .border_color(if on { alpha(gold(), 1.) } else { alpha(gold(), 0.) })
                            .child(tab.label()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        (this.tab, this.full) = (Some(tab), None);
                        cx.notify();
                    }))
            }))
            .child(div().flex_1())
            .children(whose)
            .child(named(more, if wide { "收起" } else { "展开" }))
    }

    // ------------------------------------------------------------ 推荐

    fn picks(&self, seat: &Seat, fit: Fit, cx: &Context<Self>) -> AnyElement {
        let draft = &self.insight.read(cx).draft;
        let picks = self.insight.read(cx).picks(seat.cell);
        let quiet = |text: String| hush(text, fit).into_any_element();
        let Some(picks) = picks else { return quiet(waiting(draft.status).unwrap_or_else(|| "没有数据".into())) };
        if picks.lane.is_none() {
            return self.choose_lane(seat.cell, fit, cx);
        }
        if picks.candidates.is_empty() {
            return quiet(waiting(draft.status).unwrap_or_else(|| "没有数据".into()));
        }
        let head = |text: &'static str| div().w(fit.p(62.)).flex_none().text_right().child(text);
        let top = row()
            .flex_none()
            .h(fit.p(18.))
            .px(fit.p(8.))
            .text_size(fit.p(12.))
            .text_color(mist())
            .child(div().flex_1().min_w_0().truncate().child(format!("国际服 {}", draft.patch)))
            .child(head("总体"))
            .child(match picks.opponent {
                Some(foe) => row().w(fit.p(66.)).flex_none().justify_end().gap(fit.p(3.)).child("对").child(face(
                    self.store.read(cx),
                    foe,
                    fit.p(16.),
                    fit.p(4.),
                )),
                None => head("对位"),
            })
            .child(head("国服").w(fit.p(54.)));
        let (list, this) = (picks.candidates.clone(), cx.entity());
        let me = seat.me;
        let body = uniform_list("candidates", list.len(), move |range, _, cx| {
            this.update(cx, |this, cx| {
                let before = this.store.read(cx).waits();
                let rows = range.map(|i| this.candidate(&list[i], me, fit, cx)).collect();
                this.hungry |= this.store.read(cx).waits() != before;
                rows
            })
        })
        .track_scroll(&self.scroll)
        .flex_1();
        col().flex_1().min_h_0().child(top).child(body).into_any_element()
    }

    /// 还不知道分路时，让用户点一下。
    fn choose_lane(&self, cell: i64, fit: Fit, cx: &Context<Self>) -> AnyElement {
        let side = fit.p(48.).max(px(40.));
        row()
            .flex_1()
            .justify_center()
            .gap(fit.p(6.))
            .children(Lane::ALL.map(|which| {
                let button = row()
                    .id(("my-lane", which as u64))
                    .size(side)
                    .justify_center()
                    .rounded(fit.p(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(ink2()))
                    .child(lane(which.key(), fit.p(26.), fog()))
                    .on_click(cx.listener(move |this, _, _, cx| this.insight.read(cx).lane(cell, Some(which))));
                named(button, which.label())
            }))
            .into_any_element()
    }

    fn candidate(&self, c: &Candidate, me: bool, fit: Fit, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let id = c.champion;
        // 禁用时点它会变成禁它，所以只在选的时候能点
        let banning = model.board.as_ref().and_then(|b| b.my_action.as_ref()).is_some_and(|a| a.kind == "ban");
        let can = me && !banning && model.can_pick(id) && model.board.as_ref().is_some_and(|b| b.hover_target.is_some());
        let on = me && !banning && model.selected() == Some(id);
        let dash = || div().w(fit.p(62.)).flex_none().text_right().text_color(alpha(mist(), 0.6)).child("—");
        let click = self.store.clone();
        row()
            .id(("candidate", id as u64))
            .h(fit.p(36.))
            .w_full()
            .px(fit.p(8.))
            .rounded(fit.p(6.))
            .when(on, |d| d.bg(ink3()))
            .when(can, |d| {
                d.cursor_pointer()
                    .when(!on, |d| d.hover(|s| s.bg(ink2())))
                    .on_click(move |_, _, cx| click.update(cx, |s, cx| s.act(Intent::Hover(id), cx)))
            })
            .child(face(store, id, fit.p(30.), fit.p(6.)))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .ml(fit.p(8.))
                    .child(
                        div()
                            .truncate()
                            .text_size(fit.p(14.))
                            .line_height(fit.p(18.))
                            .text_color(if c.small { mist() } else { snow() })
                            .child(model.champion_name(id).to_string()),
                    )
                    .when(c.wanted_by.is_some(), |d| {
                        d.child(div().text_size(fit.p(12.)).line_height(fit.p(14.)).text_color(ally()).child("队友预选"))
                    }),
            )
            .child(rate(c.base, c.base.games < FEW_BASE, fit).w(fit.p(62.)))
            .child(c.matchup.map_or_else(|| dash().w(fit.p(66.)), |m| rate(m, m.games < FEW_MATCHUP, fit).w(fit.p(66.))))
            .child(
                div()
                    .w(fit.p(54.))
                    .flex_none()
                    .text_right()
                    .text_size(fit.p(13.))
                    .text_color(mist())
                    .child(c.cn.map_or("—".to_string(), |cn| text::percent(cn.win_rate))),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------ 出装

    fn build(&self, seat: &Seat, fit: Fit, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let insight = self.insight.read(cx);
        let view = &insight.loadout;
        let quiet = |text: String| hush(text, fit).into_any_element();
        let Some(query) = view.query.filter(|q| q.champion == seat.champion && seat.champion > 0) else {
            // 没点英雄，或刚换了英雄数据还没跟上
            return quiet(if seat.champion > 0 { "正在读取".into() } else { String::new() });
        };
        if let Some(why) = waiting(view.status) {
            return quiet(why);
        }
        if let Some(pages) = &self.full {
            return self.replace(pages, view.runes.options.first().map(|r| r.what.clone()), fit, cx);
        }
        let most = (if self.wide { 3 } else { 1 }, query.versus.is_some());
        let skills = view.skills.options.first().map(|s| s.what.clone()).unwrap_or_default();
        let top = row()
            .flex_none()
            .h(fit.p(36.))
            .px(fit.p(8.))
            .gap(fit.p(8.))
            .child(lane(query.lane.key(), fit.p(18.), fog()))
            .children(query.versus.map(|foe| {
                row().gap(fit.p(6.)).child(note("对").text_size(fit.p(13.))).child(face(store, foe, fit.p(28.), fit.p(6.)))
            }))
            .children(query.versus.and(view.record).map(|r| rate(r, r.games < FEW_MATCHUP, fit)))
            .child(div().flex_1())
            .child(bold(skills, fit.p(15.)).whitespace_nowrap().text_color(snow()));
        let icons = |ids: &[i64], side: f32| {
            row().flex_1().min_w_0().gap(fit.p(4.)).children(ids.iter().map(|&id| self.item(store, id, side, fit)))
        };
        let shelf = |name: &'static str, s: &Section<Vec<i64>>| {
            self.shelf(name, s, most, fit, |c: &Choice<Vec<i64>>| icons(&c.what, 30.))
        };
        let spells = self.shelf("召唤师技能", &view.spells, most, fit, |c| {
            row().flex_1().gap(fit.p(4.)).children(c.what.iter().map(|&id| spell_face(store, id, fit.p(30.), fit.p(6.))))
        });
        let orders = self.shelf("加点", &view.skills, most, fit, |c| div().flex_1().child(bold(c.what.clone(), fit.p(14.))));
        let source = note(format!("国际服 {}", insight.draft.patch)).text_size(fit.p(12.)).text_color(mist()).px(fit.p(8.));
        col()
            .id("build")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(top)
            .child(self.runes(&view.runes, seat.me, most, fit, cx))
            .child(shelf("核心", &view.core))
            .child(shelf("鞋子", &view.boots))
            .child(shelf("出门", &view.starter))
            .when(self.wide, |d| d.child(shelf("后期", &view.late)).child(orders))
            .child(spells)
            .child(source)
            .into_any_element()
    }

    fn item(&self, store: &Store, id: i64, side: f32, fit: Fit) -> AnyElement {
        let name = store.model.items.get(&id).map_or(String::new(), |i| i.name.clone());
        let tile = item(store, id, fit.p(side)).id(("item", id as u64));
        if name.is_empty() { tile.into_any_element() } else { named(tile, name).into_any_element() }
    }

    /// 一类推荐。收起时每类只有最好的一行、不写标题；展开后写标题，列出前三种。
    fn shelf<T>(
        &self,
        name: &'static str,
        section: &Section<T>,
        (most, foe): (usize, bool),
        fit: Fit,
        draw: impl Fn(&Choice<T>) -> Div,
    ) -> Div {
        let general = section.general && foe;
        col()
            .flex_none()
            .when(self.wide && !section.options.is_empty(), |d| d.child(title(name, general.then_some("通用"), fit)))
            .children(section.options.iter().take(most).map(|c| {
                row()
                    .h(fit.p(38.))
                    .px(fit.p(8.))
                    .gap(fit.p(8.))
                    .when(!self.wide, |d| {
                        d.child(div().w(fit.p(28.)).flex_none().text_size(fit.p(12.)).text_color(mist()).child(name).truncate())
                    })
                    .child(draw(c))
                    .when(c.favored, |d| d.child(note("针对").text_size(fit.p(12.)).text_color(gold())))
                    .child(rate(c.sample, c.small, fit))
            }))
    }

    fn runes(&self, section: &Section<RuneSet>, me: bool, (most, foe): (usize, bool), fit: Fit, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let model = &store.model;
        let busy = matches!(model.ops.state(OpKey::SavePage), Some(OpState::InFlight { .. } | OpState::Checking { .. }));
        col()
            .flex_none()
            .when(self.wide && !section.options.is_empty(), |d| {
                d.child(title("符文", (section.general && foe).then_some("通用"), fit))
            })
            .children(section.options.iter().take(most).enumerate().map(|(nth, c)| {
                let set = c.what.clone();
                let on = model.current_page().is_some_and(|p| worn(&p.selected_perk_ids, &set));
                let (label, tone) = match () {
                    _ if on => ("已套用", Tone::Quiet),
                    _ if self.outdated && nth == 0 => ("用不了", Tone::Quiet),
                    _ => ("套用", Tone::Gold),
                };
                let live = me && !on && !busy && !(self.outdated && nth == 0);
                let click = live.then(|| {
                    Box::new(cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| this.wear(&set, cx))) as Click
                });
                let small = |ids: &[i64]| ids.iter().map(|&id| self.rune(store, id, 22., fit)).collect::<Vec<_>>();
                row()
                    .h(fit.p(44.))
                    .px(fit.p(8.))
                    .gap(fit.p(2.))
                    .child(self.rune(store, c.what.main[0], 34., fit))
                    .children(small(&c.what.main[1..]))
                    .child(div().w(fit.p(4.)))
                    .children(small(&c.what.second))
                    .child(div().flex_1())
                    .child(rate(c.sample, c.small, fit))
                    .when(me, |d| {
                        d.child(
                            button(("wear", nth as u64), label, tone, click)
                                .h(fit.p(38.))
                                .w(fit.p(58.))
                                .px(px(0.))
                                .ml(fit.p(6.))
                                .text_size(fit.p(14.)),
                        )
                    })
            }))
    }

    fn rune(&self, store: &Store, id: i64, side: f32, fit: Fit) -> AnyElement {
        let name = store.model.perks.get(&id).map_or(String::new(), |p| p.name.clone());
        named(perk(store, id, fit.p(side)).id(("rune", id as u64)), name).into_any_element()
    }

    /// 套用符文：只有这一次点击会发一次请求。
    pub fn wear(&mut self, set: &RuneSet, cx: &mut Context<Self>) {
        match set.apply(&self.store.read(cx).model) {
            Ok(intent) => self.store.update(cx, |s, cx| s.act(intent, cx)),
            Err(RuneIssue::Outdated) => self.outdated = true,
            Err(RuneIssue::Full(pages)) => self.full = Some(pages),
        }
        cx.notify();
    }

    /// 符文页满了：挑一页改写。
    fn replace(&self, pages: &[(i64, String)], set: Option<RuneSet>, fit: Fit, cx: &Context<Self>) -> AnyElement {
        let list = pages.iter().map(|(id, name)| {
            let (id, set) = (*id, set.clone());
            row()
                .id(("replace", id as u64))
                .flex_none()
                .h(fit.p(40.))
                .px(fit.p(10.))
                .rounded(fit.p(6.))
                .cursor_pointer()
                .hover(|s| s.bg(ink3()))
                .child(div().truncate().text_size(fit.p(14.)).child(name.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let intent = set.as_ref().map(|s| s.overwrite(&this.store.read(cx).model, id));
                    this.full = None;
                    match intent {
                        Some(Ok(intent)) => this.store.update(cx, |s, cx| s.act(intent, cx)),
                        _ => this.outdated = true,
                    }
                    cx.notify();
                }))
        });
        let cancel = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, _, cx| {
            this.full = None;
            cx.notify();
        });
        col()
            .flex_1()
            .min_h_0()
            .child(
                row()
                    .flex_none()
                    .h(fit.p(36.))
                    .px(fit.p(10.))
                    .child(bold("符文页已满，改写哪一页", fit.p(14.)).flex_1().text_color(warn()))
                    .child(button("keep-pages", "取消", Tone::Quiet, Some(Box::new(cancel))).px(fit.p(8.))),
            )
            .child(col().id("replaces").flex_1().min_h_0().overflow_y_scroll().children(list))
            .into_any_element()
    }

    // ------------------------------------------------------------ 海斗

    fn hall(&self, seat: &Seat, fit: Fit, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let hall = &self.insight.read(cx).hall;
        let quiet = |text: String| hush(text, fit).into_any_element();
        if seat.champion <= 0 {
            return quiet(String::new());
        }
        let Some(build) = hall.build.as_ref().filter(|b| b.champion == seat.champion) else {
            return quiet(waiting(hall.status).unwrap_or_else(|| "正在读取".into()));
        };
        if let Some(why) = waiting(build.status) {
            return quiet(why);
        }
        let line = |p: &Pick, inner: Div| {
            row().h(fit.p(38.)).px(fit.p(8.)).gap(fit.p(8.)).child(inner).child(rate(p.sample, p.sample.games < FEW_BASE, fit))
        };
        let items = |list: &[Pick], most: usize| -> Vec<Div> {
            let icons = |p: &Pick| row().flex_1().gap(fit.p(4.)).children(p.ids.iter().map(|&id| self.item(store, id, 30., fit)));
            list.iter().take(most).map(|p| line(p, icons(p))).collect()
        };
        let spells = build.spells.iter().take(3).map(|p| {
            let icons = p.ids.iter().map(|&id| spell_face(store, id, fit.p(30.), fit.p(6.)));
            line(p, row().flex_1().gap(fit.p(4.)).children(icons))
        });
        let augment = |a: &insights::Augment| {
            let tint = match a.rarity {
                Some(Rarity::Prismatic) => gpui::rgb(0xd9a6ff),
                Some(Rarity::Gold) => gold(),
                _ => snow(),
            };
            row()
                .h(fit.p(34.))
                .px(fit.p(8.))
                .gap(fit.p(8.))
                .child(div().w(fit.p(14.)).flex_none().text_size(fit.p(13.)).text_color(mist()).child(a.grade.clone()))
                .child(div().flex_1().min_w_0().truncate().text_size(fit.p(14.)).text_color(tint).child(if a.name.is_empty() {
                    "未知强化".to_string()
                } else {
                    a.name.clone()
                }))
                .child(rate(a.sample, a.sample.games < FEW_BASE, fit))
        };
        let of = |rarity: Rarity| build.augments.iter().filter(move |a| a.rarity == Some(rarity));
        let whole = |s: Option<Sample>| {
            row()
                .flex_none()
                .h(fit.p(20.))
                .px(fit.p(8.))
                .gap(fit.p(8.))
                .text_size(fit.p(12.))
                .text_color(mist())
                .child(format!("国服 {}", hall.patch))
                .child(div().flex_1())
                .children(s.map(|s| format!("{}，{}", text::percent(s.win_rate), text::games(s.games))))
        };
        let body = col().id("hall").flex_1().min_h_0().overflow_y_scroll().child(whole(hall.rate(seat.champion)));
        if !self.wide {
            // 三档各一个最好的强化
            let best = [Rarity::Prismatic, Rarity::Gold, Rarity::Silver].into_iter().filter_map(|r| of(r).next());
            return body.children(items(&build.core, 1)).children(best.map(augment)).into_any_element();
        }
        body.child(title("核心", None, fit))
            .children(items(&build.core, 3))
            .child(title("鞋子", None, fit))
            .children(items(&build.boots, 2))
            .child(title("棱彩强化", None, fit))
            .children(of(Rarity::Prismatic).take(6).map(augment))
            .child(title("黄金强化", None, fit))
            .children(of(Rarity::Gold).take(6).map(augment))
            .child(title("白银强化", None, fit))
            .children(of(Rarity::Silver).take(6).map(augment))
            .child(title("单件", None, fit))
            .children(items(&build.items, 6))
            .child(title("召唤师技能", None, fit))
            .children(spells)
            .into_any_element()
    }

    // ------------------------------------------------------------ 战绩

    fn record(&self, seat: &Seat, fit: Fit, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let quiet = |text: String| hush(text, fit).into_any_element();
        let Some(card) = self.insight.read(cx).card(seat.cell) else { return quiet("没有数据".into()) };
        if card.hidden {
            return quiet("隐藏身份".into());
        }
        if let Some(why) = waiting(card.status) {
            return quiet(why);
        }
        let rank = card.rank.clone().unwrap_or_default();
        let primary = rank.solo.as_ref().or(rank.flex.as_ref());
        let tier = primary.map_or("", |r| r.tier.as_str());
        let flex_extra = rank.solo.is_some().then_some(rank.flex.as_ref()).flatten();
        let used = card.on_champion.as_ref().filter(|_| card.champion > 0).map(|f| match f.recent.games {
            0 => "近期没用过".to_string(),
            n => format!("近期 {n} 场 {:.0}%", f.recent.win_rate() * 100.),
        });
        let recent = self.wide.then(|| {
            card.recent.iter().map(|g| {
                let (label, tint) = outcome(g.outcome);
                row()
                    .h(fit.p(34.))
                    .px(fit.p(8.))
                    .gap(fit.p(10.))
                    .child(face(store, g.champion, fit.p(26.), fit.p(5.)))
                    .child(bold(label, fit.p(13.)).text_color(tint))
                    .child(
                        div().flex_1().min_w_0().truncate().text_size(fit.p(13.)).text_color(fog()).child(text::queue(g.queue)),
                    )
                    .child(bold(format!("{} / {} / {}", g.kills, g.deaths, g.assists), fit.p(13.)))
            })
        });
        col()
            .id("record")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(fit.p(4.))
            .child(
                row()
                    .flex_none()
                    .h(fit.p(40.))
                    .px(fit.p(8.))
                    .gap(fit.p(8.))
                    .child(crest(store, tier, fit.p(26.)))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(bold(people::rank_detail(primary), fit.p(14.)).truncate().text_color(tier_color(tier)))
                            .child(note(people::summary(card)).text_size(fit.p(12.)).truncate()),
                    )
                    .children(used.map(|u| {
                        col()
                            .items_end()
                            .flex_none()
                            .child(face(store, card.champion, fit.p(20.), fit.p(4.)))
                            .child(note(u).text_size(fit.p(12.)))
                    })),
            )
            .children(
                flex_extra.map(|f| {
                    note(format!("灵活 {}", people::rank_detail(Some(f)))).px(fit.p(8.)).text_size(fit.p(12.)).truncate()
                }),
            )
            .child(div().flex_none().px(fit.p(8.)).child(people::favorites(store, &card.favorites, fit)))
            .when(!card.me, |d| d.child(div().flex_none().px(fit.p(8.)).child(self.note.clone())))
            .children(recent.into_iter().flatten())
            .into_any_element()
    }
}

pub fn outcome(o: insights::Outcome) -> (&'static str, gpui::Rgba) {
    match o {
        insights::Outcome::Win => ("胜利", ally()),
        insights::Outcome::Loss => ("失败", foe()),
        insights::Outcome::Remake => ("重开", mist()),
        insights::Outcome::Abort => ("中止", mist()),
    }
}

/// 数据没到、失败或没有时的占位：一行暗字，不闪不跳。
fn hush(text: impl Into<SharedString>, fit: Fit) -> Div {
    div().flex_1().flex().items_center().justify_center().child(div().text_size(fit.p(13.)).text_color(mist()).child(text.into()))
}

fn title(name: &'static str, tag: Option<&'static str>, fit: Fit) -> Div {
    row()
        .flex_none()
        .h(fit.p(26.))
        .pt(fit.p(6.))
        .px(fit.p(8.))
        .gap(fit.p(8.))
        .text_size(fit.p(12.))
        .text_color(fog())
        .child(name)
        .children(tag.map(|t| div().text_color(mist()).child(t)))
}

/// 当前符文页是不是已经和这套推荐一样。副系两个的先后不影响。
fn worn(page: &[i64], set: &RuneSet) -> bool {
    page.len() >= 6 && page[..4] == set.main && set.second.iter().all(|id| page[4..6].contains(id))
}

/// 面板用到的选人状态。会话每秒都在变，这些不变就不用重画。
fn print(store: &Store) -> Vec<i64> {
    let model = &store.model;
    let Some(board) = &model.board else { return vec![] };
    let action = board.my_action.as_ref();
    let mut out = vec![
        model.selected().unwrap_or(0),
        action.map_or(0, |a| 1 + (a.kind == "ban") as i64),
        board.hover_target.is_some() as i64,
        locked(board).is_some() as i64,
        model.pickable.len() as i64,
        model.ops.busy(OpKey::SavePage) as i64,
        (model.items.len() + model.perks.len()) as i64,
        model.trouble(store.now()).is_some() as i64,
    ];
    out.extend(board.allies.iter().flat_map(|s| [s.cell, s.champion, s.locked as i64]));
    out.extend(board.enemies.iter().map(|s| s.champion));
    out.extend(board.ally_bans.iter().chain(&board.enemy_bans));
    if let Some(page) = model.current_page() {
        out.push(page.id);
        out.extend(&page.selected_perk_ids);
    }
    out
}

impl Render for Side {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fit = Fit::new(window);
        let store = self.store.read(cx);
        let Some(board) = &store.model.board else { return div().into_any_element() };
        let Some(seat) = self.insight.read(cx).seat(store) else { return div().into_any_element() };
        let (before, icons) = (store.waits(), store.icons_epoch());
        let tabs = self.tabs(board, cx);
        let now = self.current(board, &tabs);
        let body = match now {
            Tab::Picks => self.picks(seat, fit, cx),
            Tab::Build if tabs.contains(&Tab::Picks) => self.build(seat, fit, cx),
            Tab::Build => self.hall(seat, fit, cx),
            Tab::Record => self.record(seat, fit, cx),
        };
        let head = self.header(seat, &tabs, now, fit, cx);
        // 推荐列表的行晚一步才画，缺图时由它自己补记
        (self.hungry, self.icons) = (self.store.read(cx).waits() != before, icons);
        col()
            .size_full()
            .occlude()
            .rounded(fit.p(10.))
            .when(self.wide, |d| d.bg(ink0()).border_1().border_color(ink3()))
            .child(head)
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_counts_as_worn_only_with_the_same_runes() {
        let set = RuneSet { main: [1, 2, 3, 4], second: [5, 6], ..Default::default() };
        assert!(worn(&[1, 2, 3, 4, 6, 5, 9, 9, 9], &set));
        assert!(!worn(&[1, 2, 3, 7, 5, 6, 9, 9, 9], &set));
        assert!(!worn(&[1, 2], &set));
    }
}
