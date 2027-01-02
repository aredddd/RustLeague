//! 选人时的英雄格子。单独成一个视图：选人期间后台每秒推送好几次，和格子有关的内容没变就不重画它。
//! 它必须和选人页并排放在外壳里：上层视图重画时，里面的缓存一律失效。

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use flow::{Board, Intent, Stage};
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, IntoElement, MouseButton, Render, UniformListScrollHandle, Window,
    div, prelude::*, px, relative, uniform_list,
};
use insights::Lane;

use crate::{
    champ::Fit,
    icons::{Icon, icon, named},
    input::{InputEvent, TextInput},
    search::{self, Entry},
    store::Store,
    theme::*,
    widgets::*,
};

const COLUMNS: usize = 6;
/// 格子里“随机”那一格的编号
const RANDOM: i64 = 0;

pub struct Grid {
    store: Entity<Store>,
    search: Entity<TextInput>,
    /// 上次筛选用的文字
    query: String,
    /// 按拼音排好的全部英雄
    index: Vec<Entry>,
    lane: Option<Lane>,
    /// 持久化到 favorites.json 的常用英雄收藏
    favorites: BTreeSet<i64>,
    /// 是否只看收藏的常用英雄（可与分路筛选叠加）
    only_favorites: bool,
    scroll: UniformListScrollHandle,
    /// 上次画的时候，和格子有关的全部内容
    seen: Vec<i64>,
}

impl Grid {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("搜英雄", cx));
        cx.observe(&store, |this: &mut Self, store, cx| {
            let model = &store.read(cx).model;
            if this.index.is_empty() && !model.champions.is_empty() {
                this.index = search::index(model.champions.values());
            }
            if model.board.is_none() && (this.lane.is_some() || this.only_favorites || !this.query.is_empty()) {
                this.lane = None;
                this.only_favorites = false;
                this.search.update(cx, |s, cx| s.set_text("", cx));
            }
            let now = this.print(cx);
            if now != this.seen {
                this.seen = now;
                cx.notify();
            }
        })
        .detach();
        // 直接看输入框里的字，输入法还没上屏的拼音也算
        cx.observe(&search, |this, search, cx| {
            let now = search::clean(search.read(cx).text());
            if now != this.query {
                this.query = now;
                this.to_top();
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&search, |this, _, event, cx| {
            if *event == InputEvent::Submit && !this.query.is_empty() {
                let first = this.candidates(cx).into_iter().find(|&id| this.store.read(cx).model.can_pick(id));
                if let Some(id) = first {
                    this.store.update(cx, |s, cx| s.act(Intent::Hover(id), cx));
                }
            }
        })
        .detach();
        let favorites = load_favorites();
        Self {
            store,
            search,
            query: String::new(),
            index: vec![],
            lane: None,
            favorites,
            only_favorites: false,
            scroll: UniformListScrollHandle::new(),
            seen: vec![],
        }
    }

    fn toggle_favorite(&mut self, id: i64, cx: &mut Context<Self>) {
        if id <= 0 {
            return;
        }
        if !self.favorites.remove(&id) {
            self.favorites.insert(id);
        }
        save_favorites(&self.favorites);
        cx.notify();
    }

    pub fn search_focus(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }

    fn to_top(&self) {
        self.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
    }

    /// 格子画出来的样子由这些决定：每个英雄能不能点、被谁占着，选中了谁，图到了多少。
    fn print(&self, cx: &Context<Self>) -> Vec<i64> {
        let store = self.store.read(cx);
        let model = &store.model;
        let Some(board) = &model.board else { return vec![] };
        let mut out = vec![
            store.icons_epoch(),
            model.selected().unwrap_or(0),
            (board.stage == Stage::MyBan) as i64,
            board.banning() as i64,
            board.hover_target.is_some() as i64,
            model.lanes.len() as i64,
            self.only_favorites as i64,
            self.favorites.len() as i64,
        ];
        out.extend(self.index.iter().map(|e| {
            let id = e.id;
            let banned = board.ally_bans.contains(&id) || board.enemy_bans.contains(&id);
            let flags = [model.can_pick(id), board.taken(id), banned, board.wanted_by_ally(id), model.offered(id)];
            flags.iter().fold(id, |n, &f| n * 2 + f as i64)
        }));
        out
    }

    fn banning(&self, cx: &App) -> bool {
        self.store.read(cx).model.board.as_ref().is_some_and(Board::banning)
    }

    fn candidates(&self, cx: &App) -> Vec<i64> {
        let model = &self.store.read(cx).model;
        let here = |id: i64| {
            self.lane.is_none_or(|l| model.lanes.get(&id).is_some_and(|all| all.iter().any(|x| Lane::parse(x) == Some(l))))
        };
        self.index
            .iter()
            .filter(|e| {
                model.offered(e.id)
                    && (!self.only_favorites || self.favorites.contains(&e.id))
                    && here(e.id)
                    && e.matches(&self.query)
            })
            .map(|e| e.id)
            .collect()
    }

    /// 和官方一样：从眼前这些能选的里随便挑一个点上，锁不锁由用户自己决定。
    fn random(&self, cx: &mut App) {
        let model = &self.store.read(cx).model;
        let now = model.selected();
        let list: Vec<i64> = self.candidates(cx).into_iter().filter(|&id| model.can_pick(id) && Some(id) != now).collect();
        let seed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize / 100);
        if let Some(&id) = list.get(seed % list.len().max(1)) {
            self.store.update(cx, |s, cx| s.act(Intent::Hover(id), cx));
        }
    }

    fn header(&self, fit: Fit, focused: bool, cx: &mut Context<Self>) -> gpui::Div {
        let known = !self.store.read(cx).model.lanes.is_empty();
        let side = fit.p(44.).max(px(40.));
        let fav_on = self.only_favorites;
        let fav_btn = named(
            row()
                .id("lane-favorites")
                .h(side)
                .px(fit.p(10.))
                .gap(fit.p(4.))
                .justify_center()
                .rounded(fit.p(8.))
                .cursor_pointer()
                .when(fav_on, |d| d.bg(ink3()))
                .hover(|s| s.bg(ink2()))
                .text_size(fit.p(13.5))
                .text_color(if fav_on { gold_hi() } else { fog() })
                .child("★")
                .child("常用")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.only_favorites = !this.only_favorites;
                    this.to_top();
                    cx.notify();
                })),
            "常用英雄",
        );
        let lanes = row().gap(fit.p(6.)).child(fav_btn).when(known, |d| {
            d.children(Lane::ALL.map(|which| {
                let on = self.lane == Some(which);
                let button = row()
                    .id(("lane", which as u64))
                    .size(side)
                    .justify_center()
                    .rounded(fit.p(8.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(ink3()))
                    .hover(|s| s.bg(ink2()))
                    .child(lane(which.key(), fit.p(22.), if on { gold() } else { fog() }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.lane = (this.lane != Some(which)).then_some(which);
                        this.to_top();
                        cx.notify();
                    }));
                named(button, which.label())
            }))
        });
        let search = row()
            .w(fit.p(240.))
            .h(side)
            .px(fit.p(14.))
            .rounded(fit.p(8.))
            .bg(alpha(ink0(), 0.8))
            .border_1()
            .border_color(if focused && !self.query.is_empty() { gold() } else { ink3() })
            .text_size(fit.p(15.))
            .child(self.search.clone());
        row().h(side).flex_none().justify_between().child(lanes).child(search)
    }

    fn cell(&self, id: i64, fit: Fit, cx: &Context<Self>) -> AnyElement {
        let side = fit.p(84.);
        let base = col().id(("champion", id as u64)).group("cell").items_center().gap(fit.p(3.));
        let name = |text: gpui::SharedString, color| {
            div().max_w_full().truncate().text_size(fit.p(15.)).line_height(fit.p(20.)).text_color(color).child(text)
        };
        let frame = |ring: gpui::Hsla| div().relative().rounded(fit.p(12.)).border(px(3.)).border_color(ring);
        if id == RANDOM {
            let this = cx.entity();
            return base
                .cursor_pointer()
                .child(frame(alpha(gold(), 0.)).group_hover("cell", |s| s.border_color(snow())).child(
                    row().size(side).justify_center().rounded(fit.p(9.)).bg(ink2()).child(icon(Icon::Random, side * 0.5, fog())),
                ))
                .child(name("随机".into(), fog()))
                .on_click(move |_, _, cx| this.update(cx, |this, cx| this.random(cx)))
                .into_any_element();
        }
        let store = self.store.read(cx);
        let model = &store.model;
        let board = model.board.as_ref();
        let selected = model.selected() == Some(id);
        let taken = board.is_some_and(|b| b.taken(id));
        let banned = board.is_some_and(|b| b.ally_bans.contains(&id) || b.enemy_bans.contains(&id));
        let wanted = board.is_some_and(|b| b.wanted_by_ally(id)) && !taken;
        let can = model.can_pick(id);
        let ring = if board.is_some_and(|b| b.stage == Stage::MyBan) { foe() } else { gold() };
        let fav = self.favorites.contains(&id);
        let click = self.store.clone();
        let this_fav = cx.entity();
        let this_right = cx.entity();
        base.when(can, |d| d.cursor_pointer().on_click(move |_, _, cx| click.update(cx, |s, cx| s.act(Intent::Hover(id), cx))))
            .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                cx.stop_propagation();
                this_right.update(cx, |this, cx| this.toggle_favorite(id, cx));
            })
            .child(
                frame(alpha(ring, if selected { 1. } else { 0. }))
                    .when(can && !selected, |d| d.group_hover("cell", |s| s.border_color(snow())))
                    .child(face(store, id, side, fit.p(9.)).when(!can, |d| d.opacity(0.25)))
                    .when(banned, |d| d.child(strike(side)))
                    .child(
                        div()
                            .id(("fav-star", id as u64))
                            .absolute()
                            .top(fit.p(2.))
                            .right(fit.p(3.))
                            .px(fit.p(3.))
                            .rounded(px(4.))
                            .bg(alpha(ink0(), if fav { 0.72 } else { 0.55 }))
                            .text_size(fit.p(12.))
                            .line_height(fit.p(15.))
                            .text_color(if fav { gold_hi() } else { mist() })
                            .when(!fav, |d| d.invisible().group_hover("cell", |s| s.visible()))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                                cx.stop_propagation();
                                this_fav.update(cx, |this, cx| this.toggle_favorite(id, cx));
                            })
                            .child("★"),
                    )
                    .when(wanted, |d| {
                        d.child(flat(
                            div()
                                .absolute()
                                .bottom(fit.p(4.))
                                .right(fit.p(4.))
                                .px(fit.p(5.))
                                .rounded(px(4.))
                                .bg(ally())
                                .text_size(fit.p(12.))
                                .text_color(ink0())
                                .child("队友"),
                        ))
                    }),
            )
            .child(name(
                model.champion_name(id).to_string().into(),
                match () {
                    _ if selected => snow_hi(),
                    _ if can => fog(),
                    _ => mist(),
                },
            ))
            .into_any_element()
    }
}

impl Render for Grid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fit = Fit::new(window);
        let focused = self.search.focus_handle(cx).is_focused(window);
        let header = self.header(fit, focused, cx);
        let mut list = self.candidates(cx);
        let target = self.store.read(cx).model.board.as_ref().is_some_and(|b| b.hover_target.is_some());
        if self.query.is_empty() && list.len() > 1 && target && !self.banning(cx) {
            list.insert(0, RANDOM);
        }
        let body: AnyElement = if list.is_empty() {
            let loading = !self.index.iter().any(|e| self.store.read(cx).model.offered(e.id));
            col()
                .flex_1()
                .items_center()
                .justify_center()
                .when(!loading, |d| d.child(bold("没有符合条件的英雄", fit.p(20.)).text_color(fog())))
                .into_any_element()
        } else {
            let (this, rows) = (cx.entity(), list.len().div_ceil(COLUMNS));
            uniform_list("champions", rows, move |range, _, cx| {
                this.update(cx, |this, cx| {
                    range
                        .map(|r| {
                            row().w_full().h(fit.p(120.)).items_start().children((0..COLUMNS).map(|c| {
                                div()
                                    .w(relative(1. / COLUMNS as f32))
                                    .px(px(2.))
                                    .children(list.get(r * COLUMNS + c).map(|&id| this.cell(id, fit, cx)))
                            }))
                        })
                        .collect()
                })
            })
            .track_scroll(&self.scroll)
            .flex_1()
            .into_any_element()
        };
        col().size_full().gap(fit.p(10.)).child(header).child(body)
    }
}

fn favorites_file() -> PathBuf {
    crate::diag::path().with_file_name(crate::diag::FAVORITES)
}

fn load_favorites() -> BTreeSet<i64> {
    if cfg!(test) || cfg!(feature = "shots") {
        return BTreeSet::new();
    }
    load_favorites_from(&favorites_file())
}

fn save_favorites(set: &BTreeSet<i64>) {
    if cfg!(test) || cfg!(feature = "shots") {
        return;
    }
    save_favorites_to(&favorites_file(), set);
}

fn load_favorites_from(path: &Path) -> BTreeSet<i64> {
    std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<BTreeSet<i64>>(&bytes).ok()).unwrap_or_default()
}

fn save_favorites_to(path: &Path, set: &BTreeSet<i64>) {
    if let Ok(text) = serde_json::to_string(set) {
        let _ = std::fs::write(path, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorites_round_trip_to_json_file() {
        let file = std::env::temp_dir().join(format!("rustleague-fav-{}.json", std::process::id()));
        let mut set = BTreeSet::new();
        set.insert(157);
        set.insert(64);
        save_favorites_to(&file, &set);
        let loaded = load_favorites_from(&file);
        assert_eq!(loaded, set);
        let _ = std::fs::remove_file(&file);
    }
}
