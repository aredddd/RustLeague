//! 商城：浏览、搜索、筛选、购买。充值、礼包等一律回官方界面。

use flow::{
    DealKind, Intent, Section,
    deal::money,
    goods::{Load, moment, offer_image, price},
};
use gpui::{AnyElement, Context, Div, Entity, IntoElement, Render, SharedString, Window, div, prelude::*, px, uniform_list};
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

const SORTS: [(Sort, &str); 3] = [(Sort::Newest, "最新"), (Sort::Cheapest, "便宜在前"), (Sort::Dearest, "贵的在前")];

/// 筛选条件，和目录、拥有情况一起决定列表；有变化才重算。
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

/// 卡片最窄多少
const CARD: f32 = 140.;
const SIDE: f32 = 320.;

impl ShopView {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let search = cx.new(|cx| TextInput::new("搜名字、拼音或首字母", cx));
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
                    // 英雄能用称号和英文名搜；其他只有一个名字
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
    }

    fn picture(&self, c: &CatalogItem, cx: &Context<Self>) -> Look {
        let store = self.store.read(cx);
        let look = store.thumb(&offer_image(&store.model, &c.inventory_type, c.item_id));
        // 炫彩没有单独的图时，用所属皮肤的立绘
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
        let side = px(width - 12.);
        col()
            .id(SharedString::from(format!("{}{}", key.0, key.1)))
            .w(px(width))
            .p(px(4.))
            .gap(px(5.))
            .rounded(px(10.))
            .border_2()
            .border_color(alpha(paper(), if picked { 1. } else { 0. }))
            .cursor_pointer()
            .hover(|s| s.bg(ink1()))
            .child(
                pic(self.picture(c, cx), &c.name, side, RADIUS_S)
                    .when(owned, |d| d.child(div().absolute().inset_0().rounded(RADIUS_S).bg(alpha(ink0(), 0.45))))
                    .when(sale && !owned, |d| {
                        d.child(
                            div()
                                .absolute()
                                .left(px(5.))
                                .top(px(5.))
                                .px(px(6.))
                                .py(px(1.))
                                .rounded(px(4.))
                                .bg(ochre())
                                .text_size(px(11.))
                                .text_color(ink0())
                                .child("限时折扣"),
                        )
                    }),
            )
            .child(
                div()
                    .w(side)
                    .truncate()
                    .text_size(px(13.))
                    .text_color(if owned { mist() } else { paper() })
                    .child(c.name.clone()),
            )
            .child(if owned {
                note("已拥有").text_color(celadon())
            } else {
                row().gap(px(8.)).children(prices.iter().map(|(currency, now, full)| cost(currency, *now, *full, 15.)))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(key.clone());
                cx.notify();
            }))
            .into_any_element()
    }

    fn side(&self, cx: &Context<Self>) -> Div {
        let model = &self.store.read(cx).model;
        let base = panel().w(px(SIDE)).flex_none().h_full().overflow_hidden().flex().flex_col();
        let elsewhere = col()
            .flex_none()
            .p(px(20.))
            .gap(px(10.))
            .border_t_1()
            .border_color(ink2())
            .child(note("充值、礼包、宝箱、通行证请到官方界面"))
            .child(row().child(button("shop-official", "切回官方界面", Tone::Outline, Some(self.act(Intent::HandBack)))));
        let Some(c) = self.selected.as_ref().and_then(|(kind, id)| model.goods.offer(kind, *id)) else {
            let hint = div().text_center().text_color(mist()).child("点左边任意一件看价格和购买");
            return base.child(col().flex_1().justify_center().items_center().px(px(36.)).child(hint)).child(elsewhere);
        };
        let owned = model.goods.has(&c.inventory_type, c.item_id);
        let need = c.item_requirements.iter().find(|r| !model.goods.has(&r.inventory_type, r.item_id));
        let need = need.map(|r| format!("要先拥有：{}", flow::goods::offer_name(model, &r.inventory_type, r.item_id)));
        let offers = prices(c, Store::epoch_ms()).into_iter().map(|(currency, now, full)| {
            let have = model.goods.balance(currency);
            let short = have.is_some_and(|h| h < now);
            let kind = DealKind::Buy { kind: c.inventory_type.clone(), id: c.item_id, currency: currency.into() };
            let click = (!owned && !short && have.is_some() && need.is_none()).then(|| self.act(Intent::Prepare(kind)));
            let left = match have {
                None => note("读不到余额").text_color(ochre()),
                Some(h) if h < now => note(format!("还差 {} {}", grouped(now - h), money(currency))).text_color(cinnabar_hi()),
                Some(h) => note(format!("买后剩 {}", grouped(h - now))),
            };
            row()
                .gap(px(12.))
                .py(px(12.))
                .border_t_1()
                .border_color(ink2())
                .child(col().flex_1().gap(px(2.)).child(cost(currency, now, full, 21.)).when(!owned, |d| d.child(left)))
                .child(button(currency, "购买…", Tone::Outline, click))
        });
        base.child(
            div()
                .relative()
                .h(px(220.))
                .flex_none()
                .bg(ink2())
                .rounded_t(RADIUS)
                .overflow_hidden()
                .map(|d| match self.picture(c, cx) {
                    Look::Ready(i) if matches!(shelf(c), Some(Shelf::Skin | Shelf::Champion | Shelf::Chroma)) => {
                        d.child(cover(i).rounded_t(RADIUS))
                    }
                    look => d.flex().items_center().justify_center().child(pic(look, &c.name, px(150.), RADIUS)),
                })
                .child(fade_up(ink1(), 0.0, 0.5)),
        )
        .child(
            col()
                .flex_1()
                .px(px(20.))
                .gap(px(6.))
                .child(display(c.name.clone(), px(24.)).text_color(paper_hi()))
                .child(match (&need, owned) {
                    (_, true) => note("已拥有").text_color(celadon()),
                    (Some(need), _) => note(need.clone()).text_color(ochre()),
                    _ => note("还没有"),
                })
                .child(div().h(px(6.)))
                .children(offers),
        )
        .child(elsewhere)
    }
}

fn shelf(c: &CatalogItem) -> Option<Shelf> {
    if c.sub_inventory_type == "RECOLOR" {
        return Some(Shelf::Chroma);
    }
    SHELVES.iter().find(|s| s.2 == c.inventory_type).map(|s| s.0)
}

/// (币种, 现价, 原价)
fn prices(c: &CatalogItem, epoch: f64) -> Vec<(&'static str, i64, i64)> {
    ["IP", "RP"].into_iter().filter_map(|k| price(c, k, epoch).map(|(now, full)| (k, now, full))).collect()
}

fn cost(currency: &str, now: i64, full: i64, size: f32) -> Div {
    row()
        .gap(px(5.))
        .items_baseline()
        .child(display(grouped(now), px(size)).text_color(if currency == "IP" { rgb_blue() } else { ochre() }))
        .when(now < full, |d| d.child(note(grouped(full)).line_through().text_color(mist())))
        .child(note(if currency == "IP" { "蓝萃" } else { "点券" }).text_color(mist()))
}

impl Render for ShopView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refilter(cx);
        let store = self.store.read(cx);
        let goods = &store.model.goods;
        let wealth = ["IP", "RP"].map(|c| {
            let text = goods.balance(c).map_or("—".to_string(), grouped);
            col().child(note(money(c))).child(display(text, px(24.)).text_color(if c == "IP" { rgb_blue() } else { ochre() }))
        });
        let shelves = SHELVES.map(|(s, label, _)| {
            chip(label, label, self.filter.shelf == s, Box::new(cx.listener(move |this, _, _, cx| this.open(s, cx))))
        });
        let sorts = SORTS.map(|(s, label)| {
            chip(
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
            chip(
                "missing",
                "只看没有的",
                self.filter.missing,
                Box::new(cx.listener(|this, _, _, cx| {
                    this.filter.missing ^= true;
                    cx.notify();
                })),
            ),
            chip(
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
            Load::Idle | Load::Loading => col()
                .gap(px(6.))
                .child(div().text_color(fog()).child("正在读取商城目录…"))
                .child(note("目录有几兆，第一次打开可能要等十几秒"))
                .into_any_element(),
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
                            row().items_start().gap(px(8.)).pb(px(10.)).children(line.map(|c| this.card(c, width, cx)))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .size_full()
            .into_any_element(),
        };
        let line = || div().w(px(1.)).h(px(18.)).mx(px(8.)).bg(ink3());
        col()
            .size_full()
            .p(px(28.))
            .gap(px(18.))
            .child(
                row().gap(px(44.)).children(wealth).child(div().flex_1()).child(
                    row()
                        .w(px(250.))
                        .h(px(36.))
                        .px(px(12.))
                        .rounded(RADIUS_S)
                        .bg(ink1())
                        .border_1()
                        .border_color(ink3())
                        .child(self.search.clone()),
                ),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(px(4.))
                    .children(shelves)
                    .child(line())
                    .children(toggles)
                    .child(line())
                    .children(sorts)
                    .child(div().flex_1())
                    .child(note(format!("{total} 件"))),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(PAD)
                    .child(div().flex_1().min_w_0().h_full().child(body))
                    .child(self.side(cx)),
            )
    }
}
