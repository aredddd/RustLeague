//! 战利品：顶部精粹资产条、暗金碎片网格、右侧双层暗金详情面板（方案 A+）。

use flow::{
    DealKind, Intent, Section,
    deal::{auto_picks, is_shard, slots},
    goods::{Load, clean, loot_image, loot_name},
};
use gpui::{
    AnyElement, Context, Div, Entity, FontWeight, IntoElement, Render, SharedString, Window, div, linear_color_stop,
    linear_gradient, prelude::*, px, uniform_list,
};
use lcu::types::{Loot, LootRecipe};

use crate::{store::Store, text::grouped, theme::*, widgets::*};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    All,
    Chest,
    Champion,
    Skin,
    Material,
    Other,
}

const KINDS: [(Kind, &str); 6] = [
    (Kind::All, "全部"),
    (Kind::Chest, "宝箱与法球"),
    (Kind::Champion, "英雄碎片"),
    (Kind::Skin, "皮肤碎片"),
    (Kind::Material, "精萃与材料"),
    (Kind::Other, "其他"),
];

fn kind(l: &Loot) -> Kind {
    match () {
        _ if l.kind.starts_with("CHAMPION") => Kind::Champion,
        _ if l.kind.starts_with("SKIN") => Kind::Skin,
        _ if l.kind == "CHEST" || l.loot_id.starts_with("CHEST_") => Kind::Chest,
        _ if matches!(l.kind.as_str(), "MATERIAL" | "CURRENCY") => Kind::Material,
        _ => Kind::Other,
    }
}

fn letter(l: &Loot, name: &str) -> String {
    match (kind(l), l.loot_id.as_str()) {
        (Kind::Chest, _) => "箱".into(),
        (_, "MATERIAL_key") => "匙".into(),
        (_, "MATERIAL_key_fragment") => "片".into(),
        _ => name.into(),
    }
}

pub struct LootView {
    store: Entity<Store>,
    filter: Kind,
    pub selected: Option<String>,
    /// 重铸时额外选的碎片，不含选中的那件
    pub extra: Vec<String>,
    pub rerolling: bool,
}

const CARD: f32 = 122.;
const SIDE: f32 = 324.;

impl LootView {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this: &mut Self, store, cx| {
            let goods = &store.read(cx).model.goods;
            this.extra.retain(|id| goods.stock(id) > 0);
            if this.selected.as_ref().is_some_and(|id| goods.stock(id) == 0) {
                this.selected = None;
                this.rerolling = false;
                this.extra.clear();
            }
            if this.selected.is_none() && *goods.load(Section::Loot) == Load::Ready {
                let first = goods.loot.iter().find(|l| l.kind != "CURRENCY").map(|l| l.loot_id.clone());
                if let Some(id) = first {
                    this.select(id, cx);
                }
            }
            cx.notify();
        })
        .detach();
        Self { store, filter: Kind::All, selected: None, extra: vec![], rerolling: false }
    }

    pub fn select(&mut self, id: String, cx: &mut Context<Self>) {
        if self.rerolling && self.pick_extra(&id, cx) {
            return;
        }
        self.rerolling = false;
        self.extra.clear();
        self.selected = Some(id.clone());
        self.store.update(cx, |s, cx| s.act(Intent::LoadRecipes(id), cx));
        cx.notify();
    }

    fn recipes<'a>(&self, cx: &'a Context<Self>) -> &'a [LootRecipe] {
        let goods = &self.store.read(cx).model.goods;
        self.selected.as_ref().and_then(|id| goods.recipes.get(id)).map_or(&[], |r| r)
    }

    fn pick_extra(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(recipe) = self.recipes(cx).iter().find(|r| r.kind == "REROLL") else { return false };
        let fits = recipe.slots.iter().all(|s| s.loot_ids.iter().any(|l| l == id));
        let need = recipe.slots.len().saturating_sub(1);
        let stock = self.store.read(cx).model.goods.stock(id) as usize;
        if !fits {
            return false;
        }
        let used = self.extra.iter().filter(|e| *e == id).count() + (self.selected.as_deref() == Some(id)) as usize;
        if used < stock && self.extra.len() < need {
            self.extra.push(id.into());
        } else {
            self.extra.retain(|e| e != id);
        }
        cx.notify();
        true
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }

    fn card(&self, l: &Loot, width: f32, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let goods = &store.model.goods;
        let name = loot_name(goods, &l.loot_id);
        let picked = self.selected.as_ref() == Some(&l.loot_id) || self.extra.contains(&l.loot_id);
        let id = l.loot_id.clone();
        let state = match l.redeemable_status.as_str() {
            "ALREADY_OWNED" => Some(("已拥有", ally())),
            "CHAMPION_NOT_OWNED" => Some(("缺英雄", warn())),
            _ => None,
        };
        let thumb_h = (width * 0.84).clamp(96., 126.);
        col()
            .id(SharedString::from(l.loot_id.clone()))
            .w(px(width))
            .rounded(RADIUS_S)
            .overflow_hidden()
            .bg(if picked { alpha(ink3(), 0.95) } else { alpha(ink2(), 0.88) })
            .border_1()
            .border_color(if picked { gold_hi().into() } else { soft_line() })
            .cursor_pointer()
            .when(!picked, |d| d.hover(|s| s.bg(ink3()).border_color(brass_line_mid())))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(thumb_h))
                    .bg(ink1())
                    .overflow_hidden()
                    .map(|d| match store.thumb(&loot_image(goods, &l.loot_id)) {
                        crate::store::Look::Ready(i) if is_shard(l) => d.child(cover(i)),
                        look => d
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(pic(look, &letter(l, &name), px(64.), RADIUS_S).bg(gpui::transparent_black())),
                    })
                    .child(fade_up(ink1(), 0., 0.45))
                    .children(state.map(|(text, tint)| div().absolute().left(px(6.)).top(px(6.)).child(hex_badge(text, tint))))
                    .when(l.count > 1, |d| {
                        d.child(
                            row()
                                .absolute()
                                .right(px(6.))
                                .bottom(px(6.))
                                .min_w(px(20.))
                                .h(px(19.))
                                .px(px(5.))
                                .justify_center()
                                .rounded(RADIUS_S)
                                .bg(alpha(ink0(), 0.88))
                                .border_1()
                                .border_color(brass_line())
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(gold_hi())
                                .child(grouped(l.count)),
                        )
                    })
                    .when(picked, |d| {
                        d.child(div().absolute().right(px(7.)).top(px(7.)).child(diamond(px(6.), alpha(gold_hi(), 1.))))
                    }),
            )
            .child(
                div()
                    .w_full()
                    .px(px(8.))
                    .py(px(7.))
                    .truncate()
                    .text_size(px(12.))
                    .font_weight(if picked { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                    .text_color(if picked { gold_hi() } else { snow() })
                    .child(name),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.select(id.clone(), cx)))
            .into_any_element()
    }

    fn action(&self, r: &LootRecipe, from: &Loot, cx: &Context<Self>) -> Option<AnyElement> {
        let goods = &self.store.read(cx).model.goods;
        let reroll = r.kind == "REROLL";
        let picks = if reroll {
            let mut all = vec![from.loot_id.clone()];
            all.extend(self.extra.iter().cloned());
            (all.len() == r.slots.len()).then_some(all)
        } else {
            auto_picks(goods, r, &from.loot_id)
        };
        let label = [&r.context_menu_text, &r.description].into_iter().map(|t| clean(t)).find(|t| !t.is_empty());
        let label = label.or_else(|| r.outputs.first().map(|o| loot_name(goods, &o.loot_name)));
        let (title, verb, primary) = match r.kind.as_str() {
            "OPEN" => ("打开".to_string(), "打开", true),
            "DISENCHANT" => ("分解".into(), "分解", false),
            "UPGRADE" => ("合成永久".into(), "合成", true),
            "REROLL" => ("重铸".into(), "重铸", false),
            "FORGE" => (format!("合成 {}", label.unwrap_or_default()), "合成", true),
            _ => return None,
        };
        let costs: Vec<(String, i64, i64)> = if reroll {
            vec![]
        } else {
            let list = slots(r);
            list.iter()
                .zip(picks.iter().flatten())
                .filter(|(s, p)| **p != from.loot_id || s.quantity > 1)
                .map(|(s, p)| (loot_name(goods, p), s.quantity, goods.stock(p)))
                .collect()
        };
        let short = costs.iter().any(|(_, need, have)| have < need);
        let gain = r.outputs.iter().find(|_| r.kind == "DISENCHANT").map(|o| (loot_name(goods, &o.loot_name), o.quantity));
        let ready = picks.filter(|_| !short);
        let btn = if reroll && !self.rerolling {
            hex_outline(
                "reroll-start",
                "选碎片",
                Some(Box::new(cx.listener(|this, _, _, cx| {
                    this.rerolling = true;
                    cx.notify();
                }))),
            )
            .into_any_element()
        } else {
            let click = ready.map(|picks| self.act(Intent::Prepare(DealKind::Craft { recipe: r.recipe_name.clone(), picks })));
            let id = SharedString::from(r.recipe_name.clone());
            let txt = format!("{verb}…");
            if primary { hex_cta_sm(id, txt, click).into_any_element() } else { hex_outline(id, txt, click).into_any_element() }
        };
        let detail = match (&gain, reroll && self.rerolling) {
            (Some((name, n)), _) => Some((format!("+{} {name}", grouped(*n)), ally())),
            (_, true) => Some((format!("碎片 {} / {}", 1 + self.extra.len(), r.slots.len()), warn())),
            _ => None,
        };
        Some(
            row()
                .gap(px(12.))
                .py(px(13.))
                .border_b_1()
                .border_color(soft_line())
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.))
                        .child(bold(title, px(14.5)).text_color(snow_hi()))
                        .children(detail.map(|(t, tint)| note(t).text_color(tint)))
                        .children(costs.into_iter().map(|(name, need, have)| {
                            let text = format!("−{} {name} · 现有 {}", grouped(need), grouped(have));
                            note(text).text_color(if have < need { foe_hi() } else { fog() })
                        })),
                )
                .child(btn)
                .into_any_element(),
        )
    }

    fn side(&self, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let goods = &store.model.goods;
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
        let Some(l) = self.selected.as_ref().and_then(|id| goods.loot(id)) else {
            return base;
        };
        let name = loot_name(goods, &l.loot_id);
        let recipes = goods.recipes.get(&l.loot_id);
        let actions: Vec<AnyElement> = recipes.into_iter().flatten().filter_map(|r| self.action(r, l, cx)).collect();
        let loading = recipes.is_none().then(|| note("正在读取…"));
        let sub = match l.kind.as_str() {
            _ if is_shard(l) && l.redeemable_status == "ALREADY_OWNED" => "碎片 · 已拥有",
            _ if is_shard(l) && l.redeemable_status == "CHAMPION_NOT_OWNED" => "碎片 · 缺英雄",
            _ if is_shard(l) => "碎片",
            "CHEST" => "宝箱",
            "MATERIAL" | "CURRENCY" => "材料",
            _ => "",
        };
        base.child(
            div()
                .relative()
                .h(px(224.))
                .flex_none()
                .bg(ink1())
                .overflow_hidden()
                .map(|d| match store.thumb(&loot_image(goods, &l.loot_id)) {
                    crate::store::Look::Ready(i) if is_shard(l) => d.child(cover(i)),
                    look => d
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(pic(look, &letter(l, &name), px(120.), RADIUS).bg(gpui::transparent_black())),
                })
                .child(fade_up(ink1(), 0., 0.52))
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
                ),
        )
        .child(
            col()
                .id("loot-actions")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(20.))
                .pt(px(4.))
                .pb(px(18.))
                .gap(px(4.))
                .child(bold(name, px(21.)).text_color(snow_hi()))
                .child(row().justify_between().child(note(sub)).child(note(format!("数量 {}", grouped(l.count)))))
                .child(div().py(px(6.)).child(brass_rule()))
                .children(actions)
                .children(loading),
        )
    }
}

impl Render for LootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let goods = &store.model.goods;
        let shown: Vec<Loot> = goods
            .loot
            .iter()
            .filter(|l| self.filter == Kind::All || kind(l) == self.filter)
            .filter(|l| self.filter != Kind::All || l.kind != "CURRENCY")
            .cloned()
            .collect();
        let total = shown.len();

        let chest_count: i64 = goods.loot.iter().filter(|l| kind(l) == Kind::Chest).map(|l| l.count).sum();
        let wealth_specs: [(&str, &str, gpui::Rgba, Option<i64>); 5] = [
            ("CURRENCY_champion", "蓝", essence(), None),
            ("CURRENCY_cosmetic", "橙", warn(), None),
            ("CURRENCY_mythic", "神", mythic(), None),
            ("MATERIAL_key", "匙", gold_hi(), None),
            ("CHEST_generic", "箱", gold(), Some(chest_count)),
        ];
        let wealth = wealth_specs.into_iter().enumerate().map(|(idx, (id, fallback, tint, override_qty))| {
            let qty = override_qty.unwrap_or_else(|| goods.stock(id));
            let label = if override_qty.is_some() { "宝箱".to_string() } else { loot_name(goods, id) };
            row()
                .gap(px(10.))
                .when(idx > 0, |d| d.pl(px(18.)).border_l_1().border_color(brass_line()))
                .child(pic(store.thumb(&loot_image(goods, id)), fallback, px(26.), RADIUS_S).bg(gpui::transparent_black()))
                .child(
                    col()
                        .gap(px(1.))
                        .child(note(label).text_size(px(10.5)).text_color(mist()))
                        .child(bold(grouped(qty), px(16.)).text_color(tint)),
                )
        });

        let (columns, width) = grid(window, SIDE, CARD);
        let body = match goods.load(Section::Loot) {
            Load::Idle | Load::Loading => note("正在读取战利品…").into_any_element(),
            Load::Failed(why) => failed(why, self.act(Intent::Load(Section::Loot))),
            Load::Ready if total == 0 => note("没有物品").into_any_element(),
            Load::Ready => uniform_list(
                "loot-grid",
                total.div_ceil(columns),
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|r| {
                            let line = shown.iter().skip(r * columns).take(columns);
                            row().items_start().gap(px(10.)).pb(px(10.)).children(line.map(|l| this.card(l, width, cx)))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .size_full()
            .into_any_element(),
        };
        let filters = KINDS.map(|(k, label)| {
            hex_tab(
                label,
                label,
                self.filter == k,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.filter = k;
                    cx.notify();
                })),
            )
        });

        col()
            .size_full()
            .bg(alpha(ink0(), 0.94))
            // 顶部 54px 精粹与钥匙资产条
            .child(
                row()
                    .h(px(54.))
                    .flex_none()
                    .px(EDGE)
                    .gap(px(18.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(alpha(ink2(), 0.92), 0.),
                        linear_color_stop(alpha(ink1(), 0.96), 1.),
                    ))
                    .border_b_1()
                    .border_color(brass_line())
                    .children(wealth),
            )
            // 42px 下划线分类筛选栏
            .child(
                row()
                    .h(px(42.))
                    .flex_none()
                    .px(EDGE)
                    .gap(px(2.))
                    .bg(alpha(ink1(), 0.72))
                    .border_b_1()
                    .border_color(soft_line())
                    .children(filters)
                    .child(div().flex_1())
                    .child(note(format!("{total} 件")).text_color(mist())),
            )
            // 主体：左碎片网格 + 右双层暗金详情面板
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
