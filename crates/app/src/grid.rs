//! 选人时的英雄格子。单独成一个视图：选人期间后台每秒推送好几次，和格子有关的内容没变就不重画它。
//! 它必须和选人页并排放在外壳里：上层视图重画时，里面的缓存一律失效。

use flow::{Intent, Stage};
use gpui::{
    AnyElement, Context, Entity, Focusable, IntoElement, Render, UniformListScrollHandle, Window, div, prelude::*, px,
    uniform_list,
};

use crate::{
    champ::{GRID, HEAD, LEFT, RIGHT},
    input::{InputEvent, TextInput},
    store::Store,
    theme::*,
    widgets::*,
};

/// 格子之间的横向步距，这是最小的一档
const CELL: f32 = 62.;

const ROLES: [(&str, &str); 7] = [
    ("", "全部"),
    ("fighter", "战士"),
    ("tank", "坦克"),
    ("assassin", "刺客"),
    ("mage", "法师"),
    ("marksman", "射手"),
    ("support", "辅助"),
];

pub struct Grid {
    store: Entity<Store>,
    search: Entity<TextInput>,
    role: &'static str,
    show_all: bool,
    scroll: UniformListScrollHandle,
    /// 上次画的时候，和格子有关的全部内容
    seen: Vec<i64>,
}

impl Grid {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("搜英雄，可用拼音", cx));
        cx.observe(&store, |this: &mut Self, store, cx| {
            if store.read(cx).model.board.is_none() {
                this.role = "";
            }
            let now = this.print(cx);
            if now != this.seen {
                this.seen = now;
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&search, |this, _, event, cx| {
            if *event == InputEvent::Changed {
                this.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
            }
            cx.notify();
        })
        .detach();
        Self { store, search, role: "", show_all: false, scroll: UniformListScrollHandle::new(), seen: vec![] }
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }

    /// 格子画出来的样子由这些决定：每个英雄能不能点、被谁占着，选中了谁，图到了多少。
    fn print(&self, cx: &Context<Self>) -> Vec<i64> {
        let store = self.store.read(cx);
        let model = &store.model;
        let Some(board) = &model.board else { return vec![] };
        let mut ids: Vec<i64> = model.champions.keys().copied().collect();
        ids.sort_unstable();
        let mut out = vec![
            store.icons_epoch(),
            model.selected().unwrap_or(0),
            (board.stage == Stage::MyBan) as i64,
            board.my_action.as_ref().is_some_and(|a| a.kind == "ban") as i64,
        ];
        out.extend(ids.into_iter().map(|id| {
            let banned = board.ally_bans.contains(&id) || board.enemy_bans.contains(&id);
            let flags = [
                model.can_pick(id),
                board.taken(id),
                banned,
                board.wanted_by_ally(id),
                model.pickable.contains(&id),
                model.bannable.contains(&id),
            ];
            flags.iter().fold(id, |n, &f| n * 2 + f as i64)
        }));
        out
    }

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

    fn panel(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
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
            .bg(alpha(ink2(), 0.8))
            .border_1()
            .border_color(if focused { gold() } else { ink3() })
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
        let width = f32::from(window.viewport_size().width) - LEFT - RIGHT - 4. * 16. - 24.;
        // 大屏上放得下就把头像放大，铺满而不是缩在上面。按全部英雄算，搜索时大小才不会跳
        let room = (f32::from(window.viewport_size().height) - f32::from(TOP_BAR) - f32::from(HEAD)) * GRID - 62.;
        let all = self.store.read(cx).model.pickable.len().max(1);
        let fits = |cell: &f32| all.div_ceil((width / cell) as usize) as f32 * (cell + 15.) <= room;
        let side = (31..52).rev().map(|n| n as f32 * 2.).find(fits).unwrap_or(CELL);
        let columns = (width / side).floor().max(4.) as usize;
        let rows = list.len().div_ceil(columns);
        let grid: AnyElement = if list.is_empty() {
            col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .child(bold("没有符合条件的英雄", px(20.)).text_color(fog()))
                .child(note("换个关键词，或者打开“含未拥有”"))
                .into_any_element()
        } else {
            let (this, scroll) = (cx.entity(), self.scroll.clone());
            uniform_list("champions", rows, move |range, _, cx| {
                this.update(cx, |this, cx| {
                    range
                        .map(|r| {
                            row().w_full().pb(px(7.)).children((0..columns).map(|c| {
                                div().flex_1().min_w_0().children(list.get(r * columns + c).map(|&id| this.cell(id, side, cx)))
                            }))
                        })
                        .collect()
                })
            })
            .track_scroll(&scroll)
            .flex_1()
            .into_any_element()
        };
        col()
            .size_full()
            .p(px(12.))
            .pb_0()
            .gap(px(10.))
            .rounded(RADIUS)
            .bg(glass())
            .child(row().gap(GAP).child(search).child(roles).child(toggle))
            .child(grid)
            .into_any_element()
    }

    fn cell(&self, id: i64, side: f32, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let board = model.board.as_ref();
        let selected = model.selected() == Some(id);
        let taken = board.is_some_and(|b| b.taken(id));
        let banned = board.is_some_and(|b| b.ally_bans.contains(&id) || b.enemy_bans.contains(&id));
        let wanted = board.is_some_and(|b| b.wanted_by_ally(id)) && !taken;
        let can = model.can_pick(id);
        let banning = board.is_some_and(|b| b.stage == Stage::MyBan);
        let ring = if banning { foe() } else { gold() };
        col()
            .id(("champion", id as u64))
            .group("cell")
            .items_center()
            .gap(px(1.))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| this.store.update(cx, |s, cx| s.peek(over.then_some(id), cx))))
            .when(can, |d| d.cursor_pointer().on_click(self.act(Intent::Hover(id))))
            .child(
                div()
                    .relative()
                    .p(px(1.))
                    .rounded(px(5.))
                    .border_2()
                    .border_color(if selected { alpha(ring, 1.) } else { alpha(ring, 0.) })
                    .when(can && !selected, |d| d.group_hover("cell", |s| s.border_color(snow())))
                    .child(champion(store, id, px(side - 14.)).when(!can, |d| d.opacity(0.25)))
                    .when(banned, |d| {
                        d.child(div().absolute().left(px(5.)).right(px(5.)).top(px(side / 2. - 5.)).h(px(2.)).bg(foe()))
                    })
                    .when(wanted, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom(px(3.))
                                .right(px(3.))
                                .px(px(4.))
                                .rounded(px(3.))
                                .bg(ally())
                                .text_size(px(10.))
                                .text_color(ink0())
                                .child("队友"),
                        )
                    }),
            )
            .child(
                div()
                    .max_w(px(side - 2.))
                    .truncate()
                    .text_size(px(11.))
                    .line_height(px(15.))
                    .text_color(if selected {
                        snow()
                    } else if can {
                        fog()
                    } else {
                        mist()
                    })
                    .child(short_name(model, id)),
            )
    }
}

/// 格子只放得下五个字，称号更长的改用本名，不截断。
fn short_name(model: &flow::Model, id: i64) -> String {
    let title = model.champion_name(id);
    let real = model.champions.get(&id).map_or("", |c| c.description.as_str());
    if title.chars().count() > 5 && !real.is_empty() { real.into() } else { title.into() }
}

impl Render for Grid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.panel(window, cx)
    }
}
