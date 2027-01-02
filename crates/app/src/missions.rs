//! 任务与活动通行证（方案 A+ 暗金精雕风格）。

use std::collections::HashMap;

use flow::{
    DealKind, Intent, OpKey, Section,
    goods::{Load, clean, moment},
};
use gpui::{
    AnyElement, Context, Div, Entity, IntoElement, Render, SharedString, Window, div, linear_color_stop, linear_gradient,
    prelude::*, px,
};
use lcu::types::{Grant, Mission, TrackItem, TrackReward};

use crate::{store::Store, text::grouped, theme::*, widgets::*};

pub struct MissionsView {
    store: Entity<Store>,
    /// 多选一的奖励选了哪些，键是任务或奖励编号
    pub picks: HashMap<String, Vec<String>>,
    event: Option<String>,
    loaded: Option<String>,
}

const SITE: &str = "https://lol.qq.com/";

impl MissionsView {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this: &mut Self, store, cx| {
            let model = &store.read(cx).model;
            let events = &model.goods.events;
            if this.event.as_ref().is_none_or(|e| events.iter().all(|x| x.event_id != *e)) {
                this.event = events.first().map(|e| e.event_id.clone());
            }
            if this.loaded.as_ref().is_some_and(|e| !model.goods.tracks.contains_key(e)) && !model.connected {
                this.loaded = None;
            }
            if this.event.is_some() && this.loaded != this.event && model.connected {
                this.loaded = this.event.clone();
                let event = this.event.clone().unwrap_or_default();
                cx.defer(move |cx| store.update(cx, |s, cx| s.act(Intent::LoadTrack(event), cx)));
            }
            cx.notify();
        })
        .detach();
        Self { store, picks: HashMap::new(), event: None, loaded: None }
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }

    fn toggle(&mut self, owner: &str, pick: &str, max: usize, cx: &mut Context<Self>) {
        let list = self.picks.entry(owner.into()).or_default();
        if let Some(i) = list.iter().position(|p| p == pick) {
            list.remove(i);
        } else {
            if list.len() >= max.max(1) {
                list.remove(0);
            }
            list.push(pick.into());
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn choice(
        &self,
        owner: &str,
        pick: &str,
        name: String,
        image: &str,
        amount: i64,
        max: usize,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let on = self.picks.get(owner).is_some_and(|p| p.iter().any(|x| x == pick));
        let (owner_id, pick_id) = (owner.to_string(), pick.to_string());
        row()
            .id(SharedString::from(format!("{owner}/{pick}")))
            .h(px(44.))
            .gap(px(9.))
            .pl(px(5.))
            .pr(px(12.))
            .rounded(RADIUS_S)
            .border_1()
            .border_color(if on { gold_hi().into() } else { soft_line() })
            .bg(if on { alpha(gold(), 0.14) } else { alpha(ink0(), 0.78) })
            .cursor_pointer()
            .hover(|s| s.border_color(brass_line_mid()))
            .child(pic(self.store.read(cx).thumb(image), &name, px(34.), RADIUS_S))
            .child(div().text_size(px(12.5)).text_color(if on { gold_hi() } else { fog() }).child(name))
            .when(amount > 1, |d| d.child(bold(grouped(amount), px(13.)).text_color(if on { gold_hi() } else { essence() })))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(&owner_id, &pick_id, max, cx)))
    }

    fn claim(
        &self,
        owner: &str,
        title: String,
        max: usize,
        choices: Vec<AnyElement>,
        make: impl Fn(Vec<String>) -> DealKind,
    ) -> Div {
        let picked = self.picks.get(owner).cloned().unwrap_or_default();
        let ready = !picked.is_empty();
        let count = picked.len();
        let kind = make(picked);
        let btn = if ready {
            hex_cta_sm(SharedString::from(format!("claim-{owner}")), "领取…", Some(self.act(Intent::Prepare(kind))))
                .into_any_element()
        } else {
            hex_outline(SharedString::from(format!("claim-{owner}")), "领取…", None).into_any_element()
        };
        col()
            .p(px(14.))
            .gap(px(10.))
            .rounded(RADIUS_S)
            .bg(linear_gradient(180., linear_color_stop(alpha(ink2(), 0.9), 0.), linear_color_stop(alpha(ink1(), 0.95), 1.)))
            .border_1()
            .border_color(brass_line())
            .border_l_2()
            .border_color(if ready { gold().into() } else { brass_line_mid() })
            .child(
                row()
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().truncate().child(bold(title, px(15.)).text_color(snow_hi())))
                    .child(bold(format!("{count} / {max}"), px(13.)).text_color(if ready { gold_hi() } else { warn() }))
                    .child(btn),
            )
            .child(row().flex_wrap().gap(px(8.)).children(choices))
    }

    fn mission_claim(&self, m: &Mission, cx: &Context<Self>) -> Div {
        let max = m.reward_strategy.select_max_group_count.max(1) as usize;
        let mut groups: Vec<&str> = Vec::new();
        for r in &m.rewards {
            if !r.reward_group.is_empty() && !groups.contains(&r.reward_group.as_str()) {
                groups.push(&r.reward_group);
            }
        }
        let choices = groups.iter().map(|g| {
            let of: Vec<_> = m.rewards.iter().filter(|r| r.reward_group == *g).collect();
            let name = of.iter().map(|r| clean(&r.description)).collect::<Vec<_>>().join(" + ");
            let image = if of[0].icon_url.is_empty() { &of[0].small_icon_url } else { &of[0].icon_url };
            let amount = if of.len() == 1 { of[0].quantity } else { 1 };
            self.choice(&m.id, g, name, image, amount, max, cx).into_any_element()
        });
        let id = m.id.clone();
        self.claim(&m.id, clean(&m.title), max, choices.collect(), move |groups| DealKind::Mission { id: id.clone(), groups })
    }

    fn grant_claim(&self, g: &Grant, cx: &Context<Self>) -> Div {
        let max = g.reward_group.selection_strategy_config.max_selections_allowed.max(1) as usize;
        let title = clean(&g.reward_group.localizations.title);
        let title = if title.is_empty() { "待选择的奖励".into() } else { title };
        let choices = g.reward_group.rewards.iter().map(|r| {
            let name = clean(&r.localizations.title);
            self.choice(&g.info.id, &r.id, name, &r.media.icon_url, r.quantity, max, cx).into_any_element()
        });
        let id = g.info.id.clone();
        self.claim(&g.info.id, title, max, choices.collect(), move |picks| DealKind::Grant { id: id.clone(), picks })
    }

    fn mission(&self, m: &Mission, narrow: bool, cx: &Context<Self>) -> Div {
        let store = self.store.read(cx);
        let done = m.status == "COMPLETED";
        let progress = m.objectives.first().map(|o| &o.progress);
        let (at, total) = progress.map_or((0, 0), |p| (p.current_progress, p.total_count));
        let reward = m.rewards.first().map(|r| {
            let name = clean(&r.description);
            let image = if r.icon_url.is_empty() { &r.small_icon_url } else { &r.icon_url };
            row()
                .w(px(if narrow { 132. } else { 164. }))
                .flex_none()
                .gap(px(9.))
                .child(div().p(px(1.)).rounded(RADIUS_S).border_1().border_color(brass_line()).bg(ink0()).child(pic(
                    store.thumb(image),
                    &name,
                    px(30.),
                    px(1.),
                )))
                .child(
                    col()
                        .min_w_0()
                        .child(div().truncate().text_size(px(11.5)).text_color(fog()).child(name))
                        .child(bold(format!("×{}", grouped(r.quantity.max(1))), px(13.)).text_color(snow_hi())),
                )
        });
        row()
            .gap(px(16.))
            .px(px(16.))
            .h(px(62.))
            .flex_none()
            .rounded(RADIUS_S)
            .bg(alpha(ink2(), 0.82))
            .border_1()
            .border_color(soft_line())
            .when(done, |d| d.opacity(0.5))
            .child(div().flex_1().min_w_0().truncate().child(bold(clean(&m.title), px(14.5)).text_color(snow_hi())))
            .child(col().w(px(if narrow { 136. } else { 156. })).flex_none().gap(px(6.)).map(|d| {
                if done {
                    d.child(note("已完成").text_color(ally()))
                } else {
                    d.child(
                        row()
                            .justify_between()
                            .child(bold(format!("{} / {}", grouped(at), grouped(total)), px(13.)).text_color(snow_hi()))
                            .child(note(left(m.end_time as f64)).text_size(px(11.)).text_color(mist())),
                    )
                    .child(hex_meter(at as f32 / total.max(1) as f32))
                }
            }))
            .children(reward)
    }

    fn reward(&self, r: &TrackReward, cx: &Context<Self>) -> Div {
        let name = clean(&r.reward_name);
        let claimable = r.state == "Unselected";
        let (label, tint) = match r.state.as_str() {
            "Selected" => ("已领", mist()),
            "Unselected" => ("可领", warn()),
            "Locked" => ("需通行证", mist()),
            _ => ("", mist()),
        };
        let faded = matches!(r.state.as_str(), "Selected" | "Locked");
        row()
            .gap(px(8.))
            .px(px(7.))
            .py(px(5.))
            .rounded(RADIUS_S)
            .border_1()
            .border_color(if claimable { brass_line_mid() } else { alpha(gold(), 0.) })
            .bg(if claimable { alpha(gold(), 0.14) } else { alpha(ink0(), 0.) })
            .when(faded, |d| d.opacity(0.45))
            .child(pic(self.store.read(cx).thumb(&r.thumb_icon_path), &name, px(28.), RADIUS_S))
            .child(
                col()
                    .min_w_0()
                    .child(div().truncate().text_size(px(12.)).text_color(if claimable { gold_hi() } else { snow() }).child(name))
                    .child(note(label).text_size(px(10.5)).text_color(tint)),
            )
    }

    fn level(&self, item: &TrackItem, now: i64, cx: &Context<Self>) -> Div {
        let level: i64 = item.threshold.parse().unwrap_or(0);
        let (free, paid): (Vec<_>, Vec<_>) = item.reward_options.iter().partition(|r| r.header_type != "PREMIUM");
        let cell = |list: Vec<&TrackReward>| {
            div().flex_1().min_w_0().flex().flex_col().gap(px(4.)).children(list.into_iter().map(|r| self.reward(r, cx)))
        };
        row()
            .flex_none()
            .min_h(px(48.))
            .py(px(5.))
            .gap(px(10.))
            .border_b_1()
            .border_color(alpha(snow_hi(), 0.04))
            .child(bold(item.threshold.clone(), px(15.)).w(px(30.)).text_color(if level <= now { gold_hi() } else { mist() }))
            .child(cell(free))
            .child(cell(paid))
    }

    fn pass(&self, cx: &Context<Self>) -> Div {
        let model = &self.store.read(cx).model;
        let base = col()
            .relative()
            .w(px(384.))
            .flex_none()
            .h_full()
            .overflow_hidden()
            .rounded(RADIUS_S)
            .bg(linear_gradient(180., linear_color_stop(alpha(ink2(), 0.94), 0.), linear_color_stop(alpha(ink1(), 0.98), 1.)))
            .border_1()
            .border_color(brass_line_mid())
            .child(top_gold_trim(px(24.)));
        let web =
            row().flex_none().px(px(18.)).py(px(12.)).border_t_1().border_color(soft_line()).justify_end().child(hex_outline(
                "web",
                "网页活动",
                Some(Box::new(|_, _, cx| cx.open_url(SITE))),
            ));
        let Some(event) = model.goods.events.iter().find(|e| Some(&e.event_id) == self.event.as_ref()) else {
            let text = if *model.goods.load(Section::Missions) == Load::Ready {
                "没有进行中的活动"
            } else {
                "正在读取活动…"
            };
            return base.child(col().flex_1().items_center().justify_center().text_color(mist()).child(text)).child(web);
        };
        let info = &event.event_info;
        let track = model.goods.tracks.get(&event.event_id);
        let ready = model.track_ready(&event.event_id).len();
        let xp = track.map(|t| t.xp.clone()).unwrap_or_default();
        let ends = moment(&serde_json::Value::from(info.progress_end_date.as_str()))
            .or_else(|| moment(&serde_json::Value::from(info.end_date.as_str())));
        let claim = (ready > 0).then(|| self.act(Intent::Prepare(DealKind::Track { event: event.event_id.clone() })));
        let others = model.goods.events.iter().filter(|_| model.goods.events.len() > 1).map(|e| {
            let id = e.event_id.clone();
            hex_pill(
                SharedString::from(id.clone()),
                clean(&e.event_info.event_name),
                Some(&id) == self.event.as_ref(),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.event = Some(id.clone());
                    this.loaded = None;
                    cx.notify();
                })),
            )
        });
        let levels = track.map(|t| {
            t.items
                .iter()
                .chain(&t.bonus)
                .filter(|i| !i.reward_options.is_empty())
                .map(|i| self.level(i, xp.current_level, cx))
                .collect::<Vec<_>>()
        });
        let claim_btn = if ready > 0 {
            hex_cta_sm("claim-all", format!("全部领取 {ready}"), claim).into_any_element()
        } else {
            hex_outline("claim-all", "全部领取", None).into_any_element()
        };
        base.child(
            col()
                .flex_none()
                .px(px(18.))
                .pt(px(18.))
                .pb(px(14.))
                .gap(px(12.))
                .border_b_1()
                .border_color(soft_line())
                .children((model.goods.events.len() > 1).then(|| row().flex_wrap().gap(px(4.)).children(others)))
                .child(
                    row()
                        .items_start()
                        .gap(px(10.))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(3.))
                                .child(bold(clean(&info.event_name), px(19.)).text_color(snow_hi()))
                                .child(note(format!(
                                    "{} · {}",
                                    ends.map(left).unwrap_or_default(),
                                    if info.is_pass_purchased { "已有通行证" } else { "未解锁通行证" }
                                ))),
                        )
                        .child(claim_btn),
                )
                .child(
                    col()
                        .gap(px(6.))
                        .child(
                            row()
                                .justify_between()
                                .child(bold(format!("{} 级", xp.current_level), px(14.)).text_color(gold_hi()))
                                .child(note(format!("{} / {}", grouped(xp.current_level_xp), grouped(xp.total_level_xp)))),
                        )
                        .child(hex_meter(xp.current_level_xp as f32 / xp.total_level_xp.max(1) as f32)),
                ),
        )
        .child(
            row()
                .flex_none()
                .px(px(18.))
                .py(px(8.))
                .gap(px(10.))
                .border_b_1()
                .border_color(soft_line())
                .child(note("等级").text_size(px(10.5)).text_color(mist()).w(px(30.)))
                .child(note("免费").text_size(px(10.5)).text_color(mist()).flex_1())
                .child(note("通行证").text_size(px(10.5)).text_color(mist()).flex_1()),
        )
        .child(
            col()
                .id("track")
                .flex_1()
                .min_h_0()
                .px(px(18.))
                .py(px(4.))
                .overflow_y_scroll()
                .children(levels.into_iter().flatten()),
        )
        .child(web)
    }
}

fn left(end_ms: f64) -> String {
    let hours = (end_ms - Store::epoch_ms()) / 3_600_000.;
    match () {
        _ if end_ms <= 0. || hours > 24. * 365. => String::new(),
        _ if hours <= 0. => "已结束".into(),
        _ if hours < 48. => format!("剩 {} 小时", hours.ceil() as i64),
        _ => format!("剩 {} 天", (hours / 24.) as i64),
    }
}

impl Render for MissionsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = window.viewport_size().width < px(1400.);
        let model = &self.store.read(cx).model;
        let goods = &model.goods;
        let claimable_auto = model.unambiguous_claims().len();
        let claiming = model.ops.busy(OpKey::ClaimReward);
        let auto_on = model.auto_claim_rewards;
        let store_for_switch = self.store.clone();
        let toolbar = row()
            .flex_none()
            .h(px(44.))
            .mb(px(12.))
            .px(px(14.))
            .gap(px(14.))
            .rounded(RADIUS_S)
            .bg(alpha(ink2(), 0.84))
            .border_1()
            .border_color(brass_line())
            .child(diamond(px(4.), alpha(gold(), 0.9)))
            .child(bold("任务与奖励", px(14.)).text_color(snow_hi()))
            .child(div().flex_1())
            .child(hex_switch(
                "auto-claim-rewards",
                "自动领取",
                auto_on,
                Box::new(move |_, _, cx| {
                    let next = !store_for_switch.read(cx).model.auto_claim_rewards;
                    if !cfg!(test) && !cfg!(feature = "shots") {
                        let file = crate::diag::path().with_file_name(crate::diag::AUTO_CLAIM);
                        let _ = if next { std::fs::write(file, "") } else { std::fs::remove_file(file) };
                    }
                    store_for_switch.update(cx, |s, cx| s.act(Intent::SetAutoClaimRewards(next), cx));
                }),
            ))
            .child(if claimable_auto > 0 && !claiming {
                hex_cta_sm("claim-all-rewards", format!("一键全部领取 {claimable_auto}"), Some(self.act(Intent::ClaimAllRewards)))
                    .into_any_element()
            } else {
                hex_outline("claim-all-rewards", if claiming { "领取中…" } else { "一键全部领取" }, None)
                    .h(px(30.))
                    .into_any_element()
            });
        let sec_head = |label: &'static str, count: Option<usize>| {
            row()
                .gap(px(8.))
                .pb(px(4.))
                .child(bold(label, px(12.)).text_color(fog()))
                .children(count.map(|n| bold(format!("{n}"), px(12.)).text_color(gold())))
                .child(div().flex_1().h(px(1.)).bg(linear_gradient(
                    90.,
                    linear_color_stop(brass_line(), 0.),
                    linear_color_stop(alpha(gold(), 0.), 1.),
                )))
        };
        let body = match goods.load(Section::Missions) {
            Load::Idle | Load::Loading => note("正在读取任务…").into_any_element(),
            Load::Failed(why) => failed(why, self.act(Intent::Load(Section::Missions))),
            Load::Ready => {
                let claims: Vec<Div> = goods
                    .grants
                    .iter()
                    .map(|g| self.grant_claim(g, cx))
                    .chain(goods.missions.iter().filter(|m| m.status == "SELECT_REWARDS").map(|m| self.mission_claim(m, cx)))
                    .collect();
                let mut open: Vec<&Mission> = goods.missions.iter().filter(|m| m.status == "PENDING").collect();
                open.sort_by_key(|m| (m.end_time / 86_400_000, m.sequence));
                let done: Vec<&Mission> = goods.missions.iter().filter(|m| m.status == "COMPLETED").take(10).collect();
                col()
                    .gap(px(8.))
                    .child(toolbar)
                    .when(!claims.is_empty(), |d| d.child(sec_head("待领取", Some(claims.len()))).children(claims))
                    .child(div().pt(px(4.)).child(sec_head("进行中", Some(open.len()))))
                    .children(open.iter().map(|m| self.mission(m, narrow, cx)))
                    .when(open.is_empty(), |d| d.child(note("没有进行中的任务")))
                    .when(!done.is_empty(), |d| {
                        d.child(div().pt(px(6.)).child(sec_head("最近完成", None)))
                            .children(done.iter().map(|m| self.mission(m, narrow, cx)))
                    })
                    .into_any_element()
            }
        };
        div()
            .flex()
            .size_full()
            .bg(alpha(ink0(), 0.94))
            .px(EDGE)
            .py(px(18.))
            .gap(px(20.))
            .child(div().id("missions").flex_1().min_w_0().h_full().overflow_y_scroll().child(body))
            .child(self.pass(cx).w(px(if narrow { 368. } else { 408. })))
    }
}
