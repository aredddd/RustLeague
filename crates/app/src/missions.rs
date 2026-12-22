//! 任务与活动：左边任务和待领奖励，右边活动通行证。

use std::collections::HashMap;

use flow::{
    DealKind, Intent, Section,
    goods::{Load, clean, moment},
};
use gpui::{AnyElement, Context, Div, Entity, IntoElement, Render, SharedString, Window, div, prelude::*, px};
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
            // 断线后通行证内容会被清掉，要重新读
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
            // 选满后再点，顶掉最早的那个
            if list.len() >= max.max(1) {
                list.remove(0);
            }
            list.push(pick.into());
        }
        cx.notify();
    }

    /// 一个可选的奖励块。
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
            .gap(px(10.))
            .pr(px(14.))
            .p(px(5.))
            .rounded(RADIUS_S)
            .border_1()
            .border_color(if on { gold() } else { ink3() })
            .when(on, |d| d.bg(ink2()))
            .cursor_pointer()
            .hover(|s| s.bg(ink2()))
            .child(pic(self.store.read(cx).thumb(image), &name, px(40.), px(4.)))
            .child(div().text_color(if on { snow_hi() } else { fog() }).child(name))
            .when(amount > 1, |d| d.child(bold(grouped(amount), px(16.))))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(&owner_id, &pick_id, max, cx)))
    }

    /// 待领取的卡片：选好才能领。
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
        let kind = make(picked);
        panel()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .border_l_2()
            .border_color(warn())
            .child(
                row()
                    .gap(px(12.))
                    .child(div().flex_1().min_w_0().truncate().child(bold(title, px(19.))))
                    .child(note(if ready { String::new() } else { format!("先选 {max} 份") }).text_color(warn()))
                    .child(button(
                        SharedString::from(format!("claim-{owner}")),
                        "领取…",
                        Tone::Outline,
                        ready.then(|| self.act(Intent::Prepare(kind))),
                    )),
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
        let text = clean(if m.description.is_empty() { &m.helper_text } else { &m.description });
        let reward = m.rewards.first().map(|r| {
            let name = clean(&r.description);
            let image = if r.icon_url.is_empty() { &r.small_icon_url } else { &r.icon_url };
            row()
                .w(px(if narrow { 122. } else { 168. }))
                .flex_none()
                .gap(px(9.))
                .child(pic(store.thumb(image), &name, px(34.), px(4.)))
                .child(
                    col()
                        .min_w_0()
                        .child(div().truncate().text_size(px(13.)).text_color(fog()).child(name))
                        .child(bold(format!("×{}", grouped(r.quantity.max(1))), px(14.))),
                )
        });
        row()
            .gap(px(18.))
            .px(px(16.))
            .h(px(72.))
            .flex_none()
            .rounded(RADIUS_S)
            .bg(alpha(ink1(), 0.85))
            .when(done, |d| d.opacity(0.55))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(bold(clean(&m.title), px(17.)).truncate())
                    .child(note(text).truncate()),
            )
            .child(col().w(px(if narrow { 134. } else { 156. })).flex_none().gap(px(6.)).map(|d| {
                if done {
                    d.child(note("已完成").text_color(ally()))
                } else {
                    d.child(
                        row()
                            .justify_between()
                            .child(bold(format!("{} / {}", grouped(at), grouped(total)), px(15.)))
                            .child(note(left(m.end_time as f64)).text_color(mist())),
                    )
                    .child(meter(at as f32 / total.max(1) as f32, ally()))
                }
            }))
            .children(reward)
    }

    fn reward(&self, r: &TrackReward, cx: &Context<Self>) -> Div {
        let name = clean(&r.reward_name);
        let (label, tint) = match r.state.as_str() {
            "Selected" => ("已领", mist()),
            "Unselected" => ("可领", warn()),
            "Locked" => ("需通行证", mist()),
            _ => ("", mist()),
        };
        let faded = matches!(r.state.as_str(), "Selected" | "Locked");
        row()
            .gap(px(10.))
            .child(pic(self.store.read(cx).thumb(&r.thumb_icon_path), &name, px(34.), px(4.)).when(faded, |d| d.opacity(0.45)))
            .child(
                col()
                    .min_w_0()
                    .child(div().truncate().text_size(px(13.)).text_color(if faded { mist() } else { snow() }).child(name))
                    .child(note(label).text_size(px(11.)).text_color(tint)),
            )
    }

    fn level(&self, item: &TrackItem, now: i64, cx: &Context<Self>) -> Div {
        let level: i64 = item.threshold.parse().unwrap_or(0);
        let (free, paid): (Vec<_>, Vec<_>) = item.reward_options.iter().partition(|r| r.header_type != "PREMIUM");
        let cell = |list: Vec<&TrackReward>| {
            div().flex_1().min_w_0().flex().flex_col().gap(px(6.)).children(list.into_iter().map(|r| self.reward(r, cx)))
        };
        row()
            .flex_none()
            .min_h(px(52.))
            .py(px(6.))
            .gap(px(12.))
            .child(bold(item.threshold.clone(), px(18.)).w(px(30.)).text_color(if level <= now { snow() } else { mist() }))
            .child(cell(free))
            .child(cell(paid))
    }

    fn pass(&self, cx: &Context<Self>) -> Div {
        let model = &self.store.read(cx).model;
        let base = panel().w(px(420.)).flex_none().h_full().flex().flex_col().overflow_hidden();
        let web = row()
            .flex_none()
            .p(px(16.))
            .gap(px(10.))
            .border_t_1()
            .border_color(ink2())
            .child(div().flex_1().min_w_0().child(note("网页活动、购买通行证不在这里做")))
            .child(button("web", "浏览器打开活动页", Tone::Outline, Some(Box::new(|_, _, cx| cx.open_url(SITE)))))
            .child(button("event-official", "官方界面", Tone::Outline, Some(self.act(Intent::HandBack))));
        let Some(event) = model.goods.events.iter().find(|e| Some(&e.event_id) == self.event.as_ref()) else {
            let text = if *model.goods.load(Section::Missions) == Load::Ready {
                "现在没有进行中的活动"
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
            chip(
                SharedString::from(id.clone()),
                clean(&e.event_info.event_name),
                Some(&id) == self.event.as_ref(),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.event = Some(id.clone());
                    this.loaded = this.event.clone();
                    let id = id.clone();
                    this.store.update(cx, |s, cx| s.act(Intent::LoadTrack(id), cx));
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
        base.child(
            col()
                .flex_none()
                .p(px(20.))
                .gap(px(12.))
                .children((model.goods.events.len() > 1).then(|| row().flex_wrap().gap(px(4.)).children(others)))
                .child(
                    row()
                        .items_start()
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(3.))
                                .child(bold(clean(&info.event_name), px(24.)).text_color(snow_hi()))
                                .child(note(format!(
                                    "{}，{}",
                                    ends.map(left).unwrap_or_default(),
                                    if info.is_pass_purchased { "已有通行证" } else { "没有通行证" }
                                ))),
                        )
                        .child(button(
                            "claim-all",
                            if ready > 0 { format!("全部领取 {ready}…") } else { "没有可领的".into() },
                            if ready > 0 { Tone::Gold } else { Tone::Quiet },
                            claim,
                        )),
                )
                .child(
                    row()
                        .gap(px(12.))
                        .child(bold(format!("{} 级", xp.current_level), px(18.)))
                        .child(div().flex_1().child(meter(xp.current_level_xp as f32 / xp.total_level_xp.max(1) as f32, ally())))
                        .child(note(format!("{} / {}", grouped(xp.current_level_xp), grouped(xp.total_level_xp)))),
                ),
        )
        .child(
            row()
                .flex_none()
                .px(px(20.))
                .gap(px(12.))
                .child(note("等级").w(px(30.)))
                .child(note("免费").flex_1())
                .child(note("通行证").flex_1()),
        )
        .child(
            col()
                .id("track")
                .flex_1()
                .min_h_0()
                .px(px(20.))
                .pt(px(4.))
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
        let goods = &self.store.read(cx).model.goods;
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
                // 快到期、快完成的在前
                open.sort_by_key(|m| (m.end_time / 86_400_000, m.sequence));
                let done: Vec<&Mission> = goods.missions.iter().filter(|m| m.status == "COMPLETED").take(10).collect();
                let head = |text: String| bold(text, px(20.)).text_color(fog()).pt(px(10.));
                col()
                    .gap(px(8.))
                    .when(!claims.is_empty(), |d| {
                        d.child(head(format!("待领取 {}", claims.len())).pt_0().text_color(warn())).children(claims)
                    })
                    .child(head(format!("进行中 {}", open.len())))
                    .children(open.iter().map(|m| self.mission(m, narrow, cx)))
                    .when(open.is_empty(), |d| d.child(note("没有进行中的任务")))
                    .when(!done.is_empty(), |d| {
                        d.child(head("最近完成".into())).children(done.iter().map(|m| self.mission(m, narrow, cx)))
                    })
                    .into_any_element()
            }
        };
        div()
            .flex()
            .size_full()
            .px(EDGE)
            .pt(px(24.))
            .pb(px(20.))
            .gap(PAD)
            .child(div().id("missions").flex_1().min_w_0().h_full().overflow_y_scroll().child(body))
            .child(self.pass(cx).w(px(if narrow { 372. } else { 420. })))
    }
}
