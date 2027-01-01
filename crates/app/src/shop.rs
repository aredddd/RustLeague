//! 商城：英雄与皮肤展示、搜索、筛选、购买（方案 A+ 暗金精雕风格）。

use flow::{
    DealKind, Intent, Section,
    deal::money,
    goods::{Load, moment, offer_image, price},
};
use gpui::{
    AnyElement, Context, Div, Entity, FontWeight, IntoElement, Render, SharedString, Window, div, linear_color_stop,
    linear_gradient, prelude::*, px, uniform_list,
};
use lcu::types::{CatalogItem, Champion};

use crate::{
    input::{InputEvent, TextInput},
    search,
    store::{Look, Store},
    text::grouped,
    theme::*,
    widgets::*,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shelf {
    Champion,
    Skin,
    Chroma,
    Icon,
    Ward,
    Emote,
}

const SHELVES: [(Shelf, &str, &str); 6] = [
    (Shelf::Skin, "皮肤", "CHAMPION_SKIN"),
    (Shelf::Chroma, "炫彩", "CHAMPION_SKIN"),
    (Shelf::Champion, "英雄", "CHAMPION"),
    (Shelf::Icon, "头像", "SUMMONER_ICON"),
    (Shelf::Ward, "守卫", "WARD_SKIN"),
    (Shelf::Emote, "表情", "EMOTE"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Newest,
    Cheapest,
    Dearest,
}

const SORTS: [(Sort, &str); 3] = [(Sort::Newest, "最新"), (Sort::Cheapest, "低价"), (Sort::Dearest, "高价")];

#[derive(Clone, PartialEq)]
struct Filter {
    shelf: Shelf,
    query: String,
    missing: bool,
    sale: bool,
    sort: Sort,
    stamp: (usize, usize),
}

pub struct ShopView {
    store: Entity<Store>,
    search: Entity<TextInput>,
    filter: Filter,
    done: Option<Filter>,
    shown: Vec<usize>,
    pub selected: Option<(String, i64)>,
}

const CARD: f32 = 142.;
const SIDE: f32 = 344.;

impl ShopView {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let search = cx.new(|cx| TextInput::new("搜索", cx));
        cx.subscribe(&search, |this: &mut Self, input, event, cx| {
            if *event == InputEvent::Changed {
                this.filter.query = input.read(cx).text().trim().to_lowercase();
                cx.notify();
            }
        })
        .detach();
        let filter =
            Filter { shelf: Shelf::Skin, query: String::new(), missing: false, sale: false, sort: Sort::Newest, stamp: (0, 0) };
        Self { store, search, filter, done: None, shown: vec![], selected: None }
    }

    pub fn open(&mut self, shelf: Shelf, cx: &mut Context<Self>) {
        self.filter.shelf = shelf;
        self.selected = None;
        cx.notify();
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }

    fn refilter(&mut self, cx: &Context<Self>) {
        let model = &self.store.read(cx).model;
        let goods = &model.goods;
        self.filter.stamp = (goods.catalog.len(), goods.owned.values().map(|s| s.len()).sum());
        if self.done.as_ref() == Some(&self.filter) {
            return;
        }
        let f = self.filter.clone();
        let epoch = Store::epoch_ms();
        let mut list: Vec<(usize, f64, i64)> = goods
            .catalog
            .iter()
            .enumerate()
            .filter(|(_, c)| shelf(c) == Some(f.shelf))
            .filter(|(_, c)| !f.missing || !goods.has(&c.inventory_type, c.item_id))
            .filter(|(_, c)| !f.sale || prices(c, epoch).iter().any(|p| p.1 < p.2))
            .filter(|(_, c)| {
                f.query.is_empty() || {
                    let known = (f.shelf == Shelf::Champion).then(|| model.champions.get(&c.item_id)).flatten();
                    let plain = Champion { name: c.name.clone(), ..Default::default() };
                    search::matches(known.unwrap_or(&plain), &f.query)
                }
            })
            .map(|(i, c)| (i, moment(&c.release_date).unwrap_or(0.), prices(c, epoch).first().map_or(0, |p| p.1)))
            .collect();
        match f.sort {
            Sort::Newest => list.sort_by(|a, b| b.1.total_cmp(&a.1)),
            Sort::Cheapest => list.sort_by_key(|x| x.2),
            Sort::Dearest => list.sort_by_key(|x| std::cmp::Reverse(x.2)),
        }
        self.shown = list.into_iter().map(|x| x.0).collect();
        self.done = Some(f);
        if self.selected.is_none() {
            self.selected = self.shown.first().map(|&i| (goods.catalog[i].inventory_type.clone(), goods.catalog[i].item_id));
        }
    }

    fn picture(&self, c: &CatalogItem, cx: &Context<Self>) -> Look {
        let store = self.store.read(cx);
        let look = store.thumb(&offer_image(&store.model, &c.inventory_type, c.item_id));
        match look {
            Look::Missing if shelf(c) == Some(Shelf::Chroma) => {
                let base = c.item_requirements.iter().find(|r| r.inventory_type == "CHAMPION_SKIN").map_or(0, |r| r.item_id);
                store.thumb(&offer_image(&store.model, "CHAMPION_SKIN", base))
            }
            look => look,
        }
    }

    fn card(&self, c: &CatalogItem, width: f32, cx: &Context<Self>) -> AnyElement {
        let owned = self.store.read(cx).model.goods.has(&c.inventory_type, c.item_id);
        let key = (c.inventory_type.clone(), c.item_id);
        let picked = self.selected.as_ref() == Some(&key);
        let prices = prices(c, Store::epoch_ms());
        let sale = prices.iter().any(|p| p.1 < p.2);
        let portrait = matches!(shelf(c), Some(Shelf::Skin | Shelf::Champion | Shelf::Chroma));
        let card_h = if portrait { (width * 1.18).clamp(158., 196.) } else { (width * 0.96).clamp(132., 160.) };
        let tier = (shelf(c) == Some(Shelf::Skin)).then(|| skin_rarity(&prices)).flatten();

        div()
            .id(SharedString::from(format!("{}{}", key.0, key.1)))
            .relative()
            .w(px(width))
            .h(px(card_h))
            .rounded(RADIUS_S)
            .overflow_hidden()
            .bg(ink2())
            .border_1()
            .border_color(if picked { gold_hi().into() } else { soft_line() })
            .cursor_pointer()
            .when(!picked, |d| d.hover(|s| s.border_color(brass_line_mid())))
            // 原画底图或居中物品图
            .map(|d| match self.picture(c, cx) {
                Look::Ready(i) if portrait => d.child(cover(i)),
                look => d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .pb(px(38.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(pic(look, &c.name, px(76.), RADIUS_S).bg(gpui::transparent_black())),
                ),
            })
            .when(owned, |d| d.child(div().absolute().inset_0().bg(alpha(ink0(), 0.48))))
            // 统一深海暗幕，保证文字和价格清晰耐看
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(alpha(ink0(), 0.08), 0.),
                linear_color_stop(alpha(ink0(), 0.95), 0.94),
            )))
            // 品质色标（皮肤货架）
            .children(tier.map(|(label, color)| {
                row()
                    .absolute()
                    .left(px(8.))
                    .top(px(8.))
                    .px(px(6.))
                    .py(px(2.))
                    .gap(px(5.))
                    .rounded(RADIUS_S)
                    .bg(alpha(ink0(), 0.82))
                    .border_1()
                    .border_color(soft_line())
                    .child(diamond(px(5.), alpha(color, 1.)))
                    .child(bold(label, px(10.)).text_color(snow()))
            }))
            .when(sale && !owned, |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(8.))
                        .top(px(8.))
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(RADIUS_S)
                        .bg(warn())
                        .text_size(px(10.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(gold_ink())
                        .child("限时折扣"),
                )
            })
            .when(picked && !(sale && !owned), |d| {
                d.child(div().absolute().right(px(8.)).top(px(8.)).child(diamond(px(6.), alpha(gold_hi(), 1.))))
            })
            // 底部名称与极简菱形币种价
            .child(
                col()
                    .absolute()
                    .left(px(10.))
                    .right(px(10.))
                    .bottom(px(9.))
                    .gap(px(3.))
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if picked {
                                gold_hi()
                            } else if owned {
                                fog()
                            } else {
                                snow_hi()
                            })
                            .child(c.name.clone()),
                    )
                    .child(if owned {
                        note("已拥有").text_color(ally())
                    } else {
                        row().gap(px(8.)).children(prices.iter().map(|(currency, now, full)| compact_cost(currency, *now, *full)))
                    }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(key.clone());
                cx.notify();
            }))
            .into_any_element()
    }

    fn side(&self, cx: &Context<Self>) -> Div {
        let model = &self.store.read(cx).model;
        let base = col()
            .relative()
            .w(px(SIDE))
            .flex_none()
            .h_full()
            .overflow_hidden()
            .rounded(RADIUS_S)
            .bg(linear_gradient(180., linear_color_stop(alpha(ink2(), 0.94), 0.), linear_color_stop(alpha(ink1(), 0.98), 1.)))
            .border_1()
            .border_color(brass_line_mid())
            .child(top_gold_trim(px(24.)));
        let Some(c) = self.selected.as_ref().and_then(|(kind, id)| model.goods.offer(kind, *id)) else {
            return base;
        };
        let owned = model.goods.has(&c.inventory_type, c.item_id);
        let need = c.item_requirements.iter().find(|r| !model.goods.has(&r.inventory_type, r.item_id));
        let need = need.map(|r| format!("需要 {}", flow::goods::offer_name(model, &r.inventory_type, r.item_id)));
        let list_prices = prices(c, Store::epoch_ms());
        let tier = (shelf(c) == Some(Shelf::Skin)).then(|| skin_rarity(&list_prices)).flatten();
        let offers = list_prices.into_iter().enumerate().map(|(idx, (currency, now, full))| {
            let have = model.goods.balance(currency);
            let short = have.is_some_and(|h| h < now);
            let kind = DealKind::Buy { kind: c.inventory_type.clone(), id: c.item_id, currency: currency.into() };
            let click = (!owned && !short && have.is_some() && need.is_none()).then(|| self.act(Intent::Prepare(kind)));
            let left = match have {
                None => note("读不到余额").text_color(warn()),
                Some(h) if h < now => note(format!("还差 {} {}", grouped(now - h), money(currency))).text_color(foe_hi()),
                Some(h) => note(format!("买后剩 {}", grouped(h - now))),
            };
            let btn = if idx == 0 {
                hex_cta_sm(currency, "购买…", click).into_any_element()
            } else {
                hex_outline(currency, "购买…", click).into_any_element()
            };
            row()
                .gap(px(12.))
                .py(px(13.))
                .border_b_1()
                .border_color(soft_line())
                .child(col().flex_1().gap(px(2.)).child(cost(currency, now, full, 19.)).when(!owned, |d| d.child(left)))
                .child(btn)
        });
        let portrait = matches!(shelf(c), Some(Shelf::Skin | Shelf::Champion | Shelf::Chroma));
        base.child(
            div()
                .relative()
                .h(px(282.))
                .flex_none()
                .bg(ink1())
                .overflow_hidden()
                .map(|d| match self.picture(c, cx) {
                    Look::Ready(i) if portrait => d.child(cover(i)),
                    look => d
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(pic(look, &c.name, px(140.), RADIUS).bg(gpui::transparent_black())),
                })
                .child(fade_up(ink1(), 0., 0.5))
                .child(
                    div()
                        .absolute()
                        .top(px(8.))
                        .left(px(8.))
                        .w(px(10.))
                        .h(px(10.))
                        .border_t_1()
                        .border_l_1()
                        .border_color(brass_line_mid()),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(8.))
                        .right(px(8.))
                        .w(px(10.))
                        .h(px(10.))
                        .border_t_1()
                        .border_r_1()
                        .border_color(brass_line_mid()),
                )
                .children(tier.map(|(label, color)| {
                    row()
                        .absolute()
                        .left(px(16.))
                        .top(px(16.))
                        .px(px(7.))
                        .py(px(2.))
                        .gap(px(5.))
                        .rounded(RADIUS_S)
                        .bg(alpha(ink0(), 0.84))
                        .border_1()
                        .border_color(soft_line())
                        .child(diamond(px(5.), alpha(color, 1.)))
                        .child(bold(label, px(11.)).text_color(snow()))
                })),
        )
        .child(
            col()
                .flex_1()
                .px(px(20.))
                .pt(px(4.))
                .pb(px(18.))
                .gap(px(5.))
                .child(bold(c.name.clone(), px(21.)).text_color(snow_hi()))
                .children(match (&need, owned) {
                    (_, true) => Some(note("已拥有").text_color(ally())),
                    (Some(need), _) => Some(note(need.clone()).text_color(warn())),
                    _ => None,
                })
                .child(div().py(px(6.)).child(brass_rule()))
                .children(offers),
        )
    }
}

fn shelf(c: &CatalogItem) -> Option<Shelf> {
    if c.sub_inventory_type == "RECOLOR" {
        return Some(Shelf::Chroma);
    }
    SHELVES.iter().find(|s| s.2 == c.inventory_type).map(|s| s.0)
}

fn prices(c: &CatalogItem, epoch: f64) -> Vec<(&'static str, i64, i64)> {
    ["IP", "RP"].into_iter().filter_map(|k| price(c, k, epoch).map(|(now, full)| (k, now, full))).collect()
}

/// 按点券原价给出皮肤品质色标（零额外说明，仅色标 + 级名）。
fn skin_rarity(prices: &[(&'static str, i64, i64)]) -> Option<(&'static str, gpui::Rgba)> {
    let full = prices.iter().find(|(k, _, _)| *k == "RP").map(|(_, _, f)| *f)?;
    match full {
        2775.. => Some(("终极", warn())),
        1820..2775 => Some(("传说", foe_hi())),
        1350..1820 => Some(("史诗", ally())),
        _ => None,
    }
}

fn compact_cost(currency: &str, now: i64, full: i64) -> Div {
    let tint = if currency == "IP" { essence() } else { warn() };
    row()
        .gap(px(4.))
        .child(diamond(px(5.), alpha(tint, 1.)))
        .child(bold(grouped(now), px(12.)).text_color(tint))
        .when(now < full, |d| d.child(note(grouped(full)).text_size(px(10.5)).line_through().text_color(mist())))
}

fn cost(currency: &str, now: i64, full: i64, size: f32) -> Div {
    let tint = if currency == "IP" { essence() } else { warn() };
    row()
        .gap(px(5.))
        .items_baseline()
        .child(bold(grouped(now), px(size)).text_color(tint))
        .when(now < full, |d| d.child(note(grouped(full)).line_through().text_color(mist())))
        .child(note(if currency == "IP" { "蓝色精粹" } else { "点券" }).text_color(fog()))
}

impl Render for ShopView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refilter(cx);
        let store = self.store.read(cx);
        let goods = &store.model.goods;
        let wealth = ["IP", "RP"].into_iter().enumerate().map(|(idx, c)| {
            let text = goods.balance(c).map_or("—".to_string(), grouped);
            let tint = if c == "IP" { essence() } else { warn() };
            row()
                .gap(px(9.))
                .when(idx > 0, |d| d.pl(px(20.)).border_l_1().border_color(brass_line()))
                .child(diamond(px(9.), alpha(tint, 0.95)))
                .child(
                    col()
                        .gap(px(1.))
                        .child(note(money(c)).text_size(px(10.5)).text_color(mist()))
                        .child(bold(text, px(16.)).text_color(tint)),
                )
        });
        let shelves = SHELVES.map(|(s, label, _)| {
            hex_tab(label, label, self.filter.shelf == s, Box::new(cx.listener(move |this, _, _, cx| this.open(s, cx))))
        });
        let sorts = SORTS.map(|(s, label)| {
            hex_pill(
                label,
                label,
                self.filter.sort == s,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.filter.sort = s;
                    cx.notify();
                })),
            )
        });
        let toggles = [
            hex_pill(
                "missing",
                "未拥有",
                self.filter.missing,
                Box::new(cx.listener(|this, _, _, cx| {
                    this.filter.missing ^= true;
                    cx.notify();
                })),
            ),
            hex_pill(
                "sale",
                "限时折扣",
                self.filter.sale,
                Box::new(cx.listener(|this, _, _, cx| {
                    this.filter.sale ^= true;
                    cx.notify();
                })),
            ),
        ];
        let (columns, width) = grid(window, SIDE, CARD);
        let total = self.shown.len();
        let body = match goods.load(Section::Store) {
            Load::Idle | Load::Loading => note("正在读取商城…").into_any_element(),
            Load::Failed(why) => failed(why, self.act(Intent::Load(Section::Store))),
            Load::Ready if goods.catalog.is_empty() => failed("客户端没有给出商城目录", self.act(Intent::Load(Section::Store))),
            Load::Ready if total == 0 => note("没有符合条件的物品").into_any_element(),
            Load::Ready => uniform_list(
                "shop-grid",
                total.div_ceil(columns),
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    let catalog = &this.store.read(cx).model.goods.catalog;
                    range
                        .map(|r| {
                            let line = this.shown.iter().skip(r * columns).take(columns).filter_map(|&i| catalog.get(i));
                            row().items_start().gap(px(12.)).pb(px(12.)).children(line.map(|c| this.card(c, width, cx)))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .size_full()
            .into_any_element(),
        };
        let sep = || div().w(px(1.)).h(px(14.)).mx(px(8.)).bg(soft_line());

        col()
            .size_full()
            .bg(alpha(ink0(), 0.94))
            // 顶部 54px 资产与搜索通栏
            .child(
                row()
                    .h(px(54.))
                    .flex_none()
                    .px(EDGE)
                    .gap(px(20.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(alpha(ink2(), 0.92), 0.),
                        linear_color_stop(alpha(ink1(), 0.96), 1.),
                    ))
                    .border_b_1()
                    .border_color(brass_line())
                    .children(wealth)
                    .child(div().flex_1())
                    .child(
                        row()
                            .w(px(210.))
                            .h(px(30.))
                            .px(px(10.))
                            .rounded(RADIUS_S)
                            .bg(alpha(ink0(), 0.88))
                            .border_1()
                            .border_color(soft_line())
                            .text_size(px(12.))
                            .child(self.search.clone()),
                    )
                    .child(note(format!("{} 件", grouped(total as i64))).text_color(mist())),
            )
            // 42px 货架与筛选条
            .child(
                row()
                    .h(px(42.))
                    .flex_none()
                    .px(EDGE)
                    .gap(px(4.))
                    .bg(alpha(ink1(), 0.72))
                    .border_b_1()
                    .border_color(soft_line())
                    .children(shelves)
                    .child(sep())
                    .children(toggles)
                    .child(div().flex_1())
                    .children(sorts),
            )
            // 主体：左竖幅皮肤/英雄画廊 + 右双层暗金详情购买面板
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .px(EDGE)
                    .py(px(18.))
                    .gap(px(20.))
                    .child(div().flex_1().min_w_0().h_full().child(body))
                    .child(self.side(cx)),
            )
    }
}
