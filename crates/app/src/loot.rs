//! 战利品：左边按类别铺开，右边是选中那件能做的事。没有任何批量操作。

use flow::{
    DealKind, Intent, Section,
    deal::{auto_picks, is_shard, slots},
    goods::{Load, clean, loot_image, loot_name},
};
use gpui::{AnyElement, Context, Div, Entity, IntoElement, Render, SharedString, Window, div, prelude::*, px, uniform_list};
use lcu::types::{Loot, LootRecipe};

use crate::{store::Store, text::grouped, theme::*, widgets::*};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    All,
    Champion,
    Skin,
    Chest,
    Material,
    Other,
}

const KINDS: [(Kind, &str); 6] = [
    (Kind::All, "全部"),
    (Kind::Champion, "英雄"),
    (Kind::Skin, "皮肤"),
    (Kind::Chest, "宝箱"),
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

/// 占位棋子上写的字。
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

/// 卡片最窄多少
const CARD: f32 = 124.;
const SIDE: f32 = 320.;

impl LootView {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this: &mut Self, store, cx| {
            let goods = &store.read(cx).model.goods;
            // 用掉的东西不能还留在选择里
            this.extra.retain(|id| goods.stock(id) > 0);
            if this.selected.as_ref().is_some_and(|id| goods.stock(id) == 0) {
                this.selected = None;
                this.rerolling = false;
                this.extra.clear();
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

    /// 重铸选料：同类碎片点一下加入，再点移除。返回这次点击是不是用来选料的。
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
            "ALREADY_OWNED" => Some(("已拥有", celadon())),
            "CHAMPION_NOT_OWNED" => Some(("缺英雄", ochre())),
            _ => None,
        };
        let side = px(width - 12.);
        col()
            .id(SharedString::from(l.loot_id.clone()))
            .w(px(width))
            .p(px(4.))
            .gap(px(6.))
            .rounded(px(10.))
            .border_2()
            .border_color(alpha(paper(), if picked { 1. } else { 0. }))
            .cursor_pointer()
            .hover(|s| s.bg(ink1()))
            .child(
                pic(store.thumb(&loot_image(goods, &l.loot_id)), &letter(l, &name), side, RADIUS_S)
                    .when(l.count > 1, |d| {
                        d.child(
                            div()
                                .absolute()
                                .right(px(5.))
                                .bottom(px(5.))
                                .px(px(7.))
                                .rounded(px(4.))
                                .bg(alpha(ink0(), 0.85))
                                .child(display(grouped(l.count), px(15.))),
                        )
                    })
                    .children(state.map(|(text, tint)| {
                        div()
                            .absolute()
                            .left(px(5.))
                            .top(px(5.))
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(4.))
                            .bg(alpha(ink0(), 0.85))
                            .text_size(px(11.))
                            .text_color(tint)
                            .child(text)
                    })),
            )
            .child(div().w(side).truncate().text_size(px(13.)).text_color(if picked { paper_hi() } else { fog() }).child(name))
            .on_click(cx.listener(move |this, _, _, cx| this.select(id.clone(), cx)))
            .into_any_element()
    }

    /// 一个配方一行：做什么、花什么、按钮。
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
        let (title, verb) = match r.kind.as_str() {
            "OPEN" => ("打开".to_string(), "打开"),
            "DISENCHANT" => ("分解".into(), "分解"),
            "UPGRADE" => ("合成永久物品".into(), "合成"),
            "REROLL" => ("三件重铸一件".into(), "重铸"),
            "FORGE" => (format!("合成 {}", label.unwrap_or_default()), "合成"),
            _ => return None,
        };
        // 除了自己以外还要什么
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
        let button = if reroll && !self.rerolling {
            button(
                "reroll-start",
                "选碎片",
                Tone::Outline,
                Some(Box::new(cx.listener(|this, _, _, cx| {
                    this.rerolling = true;
                    cx.notify();
                }))),
            )
        } else {
            let click = ready.map(|picks| self.act(Intent::Prepare(DealKind::Craft { recipe: r.recipe_name.clone(), picks })));
            button(SharedString::from(r.recipe_name.clone()), format!("{verb}…"), Tone::Outline, click)
        };
        let detail = match (&gain, reroll && self.rerolling) {
            (Some((name, n)), _) => Some((format!("得到 {} {name}", grouped(*n)), celadon())),
            (_, true) => Some((format!("在左边再点 {} 件同类碎片", r.slots.len() - 1 - self.extra.len()), ochre())),
            _ if r.kind == "OPEN" && costs.is_empty() => Some(("不需要钥匙".into(), fog())),
            _ => None,
        };
        Some(
            row()
                .gap(px(12.))
                .py(px(12.))
                .border_t_1()
                .border_color(ink2())
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(3.))
                        .child(display(title, px(17.)))
                        .children(detail.map(|(t, tint)| note(t).text_color(tint)))
                        .children(costs.into_iter().map(|(name, need, have)| {
                            let text = format!("需要 {} {name}（现有 {}）", grouped(need), grouped(have));
                            note(text).text_color(if have < need { cinnabar_hi() } else { fog() })
                        })),
                )
                .child(button)
                .into_any_element(),
        )
    }

    fn side(&self, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let goods = &store.model.goods;
        let base = panel().w(px(SIDE)).flex_none().h_full().overflow_hidden();
        let Some(l) = self.selected.as_ref().and_then(|id| goods.loot(id)) else {
            return base
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .px(px(36.))
                .child(div().text_center().text_color(mist()).child("点左边任意一件，看它能做什么"));
        };
        let name = loot_name(goods, &l.loot_id);
        let recipes = goods.recipes.get(&l.loot_id);
        let actions: Vec<AnyElement> = recipes.into_iter().flatten().filter_map(|r| self.action(r, l, cx)).collect();
        let empty = match recipes {
            None => Some("正在读取可用操作…"),
            Some(_) if actions.is_empty() => Some("这件目前没有可做的操作"),
            _ => None,
        };
        let sub = match l.kind.as_str() {
            _ if is_shard(l) && l.redeemable_status == "ALREADY_OWNED" => "碎片，你已经永久拥有它",
            _ if is_shard(l) => "碎片，合成后才永久拥有",
            "CHEST" => "宝箱",
            "MATERIAL" | "CURRENCY" => "材料",
            _ => "",
        };
        base.flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .h(px(196.))
                    .flex_none()
                    .bg(ink2())
                    .rounded_t(RADIUS)
                    .overflow_hidden()
                    .map(|d| match store.thumb(&loot_image(goods, &l.loot_id)) {
                        // 立绘铺满，物品图标完整居中
                        crate::store::Look::Ready(i) if is_shard(l) => d.child(cover(i).rounded_t(RADIUS)),
                        look => d.flex().items_center().justify_center().child(pic(look, &letter(l, &name), px(132.), RADIUS)),
                    })
                    .child(fade_up(ink1(), 0.0, 0.5)),
            )
            .child(
                col()
                    .id("loot-actions")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(20.))
                    .pb(px(16.))
                    .gap(px(4.))
                    .child(display(name, px(24.)).text_color(paper_hi()))
                    .child(row().justify_between().child(note(sub)).child(note(format!("数量 {}", grouped(l.count)))))
                    .child(div().h(px(8.)))
                    .children(actions)
                    .children(empty.map(note)),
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
        let wealth = ["CURRENCY_champion", "CURRENCY_cosmetic", "CURRENCY_mythic", "MATERIAL_key"].map(|id| {
            row()
                .gap(px(10.))
                .child(
                    pic(
                        store.thumb(&loot_image(goods, id)),
                        if id == "MATERIAL_key" {
                            "匙"
                        } else {
                            ["蓝", "橙", "神"][match id {
                                "CURRENCY_champion" => 0,
                                "CURRENCY_cosmetic" => 1,
                                _ => 2,
                            }]
                        },
                        px(38.),
                        RADIUS_S,
                    )
                    .bg(alpha(ink0(), 0.)),
                )
                .child(col().child(note(loot_name(goods, id))).child(display(grouped(goods.stock(id)), px(24.))))
        });
        let (columns, width) = grid(window, SIDE, CARD);
        let body = match goods.load(Section::Loot) {
            Load::Idle | Load::Loading => note("正在读取战利品…").into_any_element(),
            Load::Failed(why) => failed(why, self.act(Intent::Load(Section::Loot))),
            Load::Ready if total == 0 => note("这一类还没有东西").into_any_element(),
            Load::Ready => uniform_list(
                "loot-grid",
                total.div_ceil(columns),
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|r| {
                            let line = shown.iter().skip(r * columns).take(columns);
                            row().items_start().gap(px(8.)).pb(px(8.)).children(line.map(|l| this.card(l, width, cx)))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .size_full()
            .into_any_element(),
        };
        let filters = KINDS.map(|(k, label)| {
            chip(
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
            .p(px(28.))
            .gap(px(20.))
            .child(row().gap(px(44.)).children(wealth))
            .child(row().gap(px(4.)).children(filters))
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
