//! 战绩：默认是自己，也能按“名字#编号”和大区查别人。方案 A+ 暗金精雕风格。

use std::sync::Arc;

use flow::Intent;
use gpui::{AnyElement, Context, Entity, IntoElement, Render, Window, div, linear_color_stop, linear_gradient, prelude::*, px};
use insights::{GameRecord, HistoryQuery, HistoryView, Region, Source, Status, Who};

use crate::{
    icons::{Icon, icon, icon_button},
    input::{InputEvent, TextInput},
    insight::Insight,
    people::{NoteBox, waiting},
    score,
    side::outcome,
    store::Store,
    text,
    theme::*,
    widgets::*,
};

/// 可以单独看的模式
const QUEUES: [i64; 6] = [420, 440, 400, 430, 450, 2400];

pub struct History {
    store: Entity<Store>,
    insight: Entity<Insight>,
    input: Entity<TextInput>,
    note: Entity<NoteBox>,
    query: HistoryQuery,
    /// 搜索框旁边选的大区，空是自己的
    region: Option<Region>,
    choosing: bool,
    /// 输入的不是“名字#编号”
    wrong: bool,
    selected: Option<i64>,
    seen: Arc<HistoryView>,
}

impl History {
    pub fn new(store: Entity<Store>, insight: Entity<Insight>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        cx.observe(&insight, |this: &mut Self, insight, cx| {
            let view = insight.read(cx).history.clone();
            if Arc::ptr_eq(&view, &this.seen) {
                return;
            }
            this.seen = view;
            if this.fresh() {
                let games = &this.seen.games;
                if !games.iter().any(|g| Some(g.id) == this.selected) {
                    match games.first().map(|g| g.id) {
                        Some(id) => this.select(id, cx),
                        None => this.selected = None,
                    }
                }
                let me = this.seen.query.as_ref().is_some_and(|q| this.mine(q, cx));
                let (puuid, name) = if me { Default::default() } else { (this.seen.puuid.clone(), this.seen.name.clone()) };
                this.note.update(cx, |n, cx| n.show(&puuid, &name, cx));
            }
            cx.notify();
        })
        .detach();
        let input = cx.new(|cx| TextInput::new("名字#编号", cx));
        cx.subscribe(&input, |this, _, event, cx| match event {
            InputEvent::Submit => this.search(cx),
            InputEvent::Changed => {
                this.wrong = false;
                cx.notify();
            }
        })
        .detach();
        let note = cx.new(|cx| NoteBox::new(insight.clone(), cx));
        Self {
            store,
            insight,
            input,
            note,
            query: HistoryQuery { who: Who::Me, region: None, page: 0, queue: None },
            region: None,
            choosing: false,
            wrong: false,
            selected: None,
            seen: Arc::default(),
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.open(self.query.clone(), cx);
    }

    pub fn open(&mut self, query: HistoryQuery, cx: &mut Context<Self>) {
        self.query = query.clone();
        self.choosing = false;
        self.insight.read(cx).open_history(query);
        cx.notify();
    }

    pub fn search(&mut self, cx: &mut Context<Self>) {
        let text = self.input.read(cx).text().trim().to_string();
        let who = if text.is_empty() { Some(Who::Me) } else { Who::parse(&text) };
        match who {
            Some(who) => {
                let region = self.region.filter(|_| who != Who::Me);
                self.open(HistoryQuery { who, region, page: 0, queue: None }, cx)
            }
            None => {
                self.wrong = true;
                cx.notify();
            }
        }
    }

    pub fn type_in(&mut self, text: &str, region: Option<Region>, cx: &mut Context<Self>) {
        self.region = region;
        self.input.update(cx, |i, cx| i.set_text(text.to_string(), cx));
    }

    fn mine(&self, query: &HistoryQuery, cx: &Context<Self>) -> bool {
        let me = self.store.read(cx).model.me.as_ref();
        match &query.who {
            Who::Me => true,
            Who::Puuid(id) => me.is_some_and(|m| m.puuid == *id),
            Who::RiotId { .. } => me.is_some_and(|m| !m.puuid.is_empty() && m.puuid == self.seen.puuid),
        }
    }

    fn fresh(&self) -> bool {
        self.seen.query.as_ref() == Some(&self.query) && !matches!(self.seen.status, Status::Loading | Status::Failed(_))
    }

    fn select(&mut self, id: i64, cx: &mut Context<Self>) {
        self.selected = Some(id);
        let alone = self.seen.games.iter().find(|g| g.id == id).is_some_and(|g| g.players.len() < 2);
        let connected = self.store.read(cx).model.connected;
        if alone || connected {
            let store = self.store.clone();
            cx.defer(move |cx| {
                store.update(cx, |s, cx| {
                    if alone {
                        s.act(Intent::OpenGame(id), cx);
                    }
                    if s.model.connected {
                        s.act(Intent::LoadReplay(id), cx);
                    }
                })
            });
        }
        cx.notify();
    }

    fn entry(&self, game: &GameRecord, cx: &Context<Self>) -> Option<impl IntoElement> {
        let store = self.store.read(cx);
        let p = game.player(&self.seen.puuid)?;
        let (label, tint) = outcome(p.outcome);
        let id = game.id;
        let on = self.selected == Some(id);
        Some(
            row()
                .id(("game", id as u64))
                .h(px(60.))
                .flex_none()
                .pr(px(14.))
                .gap(px(10.))
                .rounded(RADIUS_S)
                .cursor_pointer()
                .overflow_hidden()
                .relative()
                .bg(if on { alpha(ink3(), 0.94) } else { alpha(ink2(), 0.78) })
                .border_1()
                .border_color(if on { brass_line_mid() } else { soft_line() })
                .when(!on, |d| d.hover(|s| s.bg(alpha(ink3(), 0.82)).border_color(brass_line())))
                .child(div().w(px(3.)).h_full().bg(tint))
                .child(champion(store, p.champion, px(40.)))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(
                            row()
                                .gap(px(6.))
                                .child(bold(label, px(14.)).text_color(tint))
                                .child(note(text::queue(game.queue)).text_size(px(11.5)).truncate()),
                        )
                        .child(
                            note(format!(
                                "{} · {}",
                                text::ago(game.at, Store::epoch_ms() as i64),
                                text::clock(game.seconds as u64)
                            ))
                            .text_size(px(11.))
                            .text_color(mist()),
                        ),
                )
                .child(
                    col()
                        .flex_none()
                        .items_end()
                        .gap(px(2.))
                        .child(bold(format!("{} / {} / {}", p.kills, p.deaths, p.assists), px(14.)).text_color(snow_hi()))
                        .child(
                            note(format!("KDA {}", score::kda_ratio([p.kills, p.deaths, p.assists])))
                                .text_size(px(11.))
                                .text_color(mist()),
                        ),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.select(id, cx))),
        )
    }

    fn tools(&self, cx: &Context<Self>) -> impl IntoElement {
        let region = row()
            .id("region")
            .relative()
            .h(px(34.))
            .px(px(12.))
            .gap(px(6.))
            .rounded_r(RADIUS_S)
            .bg(ink2())
            .border_y_1()
            .border_r_1()
            .border_color(soft_line())
            .cursor_pointer()
            .hover(|s| s.bg(ink3()).border_color(brass_line_mid()))
            .text_size(px(12.5))
            .whitespace_nowrap()
            .child(self.region.map_or("本区", Region::label))
            .child(icon(Icon::Down, px(13.), fog()))
            .on_click(cx.listener(|this, _, _, cx| {
                this.choosing = !this.choosing;
                cx.notify();
            }));
        let search = row()
            .w(px(270.))
            .flex_none()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(34.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .rounded_l(RADIUS_S)
                    .bg(alpha(ink0(), 0.88))
                    .border_1()
                    .border_color(if self.wrong { foe().into() } else { soft_line() })
                    .text_size(px(12.5))
                    .child(div().flex_1().min_w_0().child(self.input.clone())),
            )
            .child(region);
        let queue = self.query.queue;
        let mode = |id: Option<i64>, label: &'static str| {
            let click = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                this.open(HistoryQuery { queue: id, page: 0, ..this.query.clone() }, cx)
            });
            hex_pill(("queue", id.unwrap_or(0) as u64), label, queue == id, Box::new(click)).h(px(30.))
        };
        row()
            .flex_none()
            .gap(px(8.))
            .child(search)
            .when(self.query.who != Who::Me, |d| {
                let back = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                    this.type_in("", None, cx);
                    this.search(cx);
                });
                d.child(hex_outline("mine", "看自己", Some(Box::new(back))).h(px(34.)))
            })
            .child(div().flex_1())
            .child(
                row()
                    .flex_none()
                    .gap(px(4.))
                    .child(mode(None, "全部"))
                    .children(QUEUES.map(|id| mode(Some(id), if id == 430 { "盲选" } else { short(id) }))),
            )
    }

    fn regions(&self, cx: &Context<Self>) -> impl IntoElement {
        let all = std::iter::once(None).chain(Region::ALL.iter().copied().map(Some));
        col()
            .absolute()
            .left(EDGE + px(150.))
            .top(px(58.))
            .w(px(144.))
            .p(px(5.))
            .occlude()
            .rounded(RADIUS)
            .bg(ink2())
            .border_1()
            .border_color(brass_line_mid())
            .shadow_lg()
            .children(all.enumerate().map(|(i, region)| {
                row()
                    .id(("region", i))
                    .h(px(34.))
                    .px(px(10.))
                    .rounded(RADIUS_S)
                    .cursor_pointer()
                    .text_size(px(13.))
                    .hover(|s| s.bg(ink3()))
                    .when(region == self.region, |d| d.text_color(gold_hi()))
                    .child(region.map_or("本区", Region::label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        (this.region, this.choosing) = (region, false);
                        cx.notify();
                    }))
            }))
    }

    fn head(&self, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let view = &self.seen;
        let mine = self.mine(&self.query, cx);
        let known = view.query.as_ref().is_some_and(|q| q.who == self.query.who);
        let mut queue_specs: Vec<(&str, &str)> = vec![("RANKED_SOLO_5x5", "单双排"), ("RANKED_FLEX_SR", "灵活排位")];
        if mine && model.ranked.queues.iter().any(|r| r.queue_type == "RANKED_TFT" && !matches!(r.tier.as_str(), "" | "NONE")) {
            queue_specs.push(("RANKED_TFT", "云顶排位"));
        }
        let ranks: Vec<_> = queue_specs
            .into_iter()
            .enumerate()
            .map(|(idx, (kind, label))| {
                let found = if mine {
                    let r = model.ranked.queues.iter().find(|r| r.queue_type == kind);
                    r.map(|r| (r.tier.clone(), r.division.clone(), r.league_points, r.wins, r.losses))
                } else {
                    let rank = view.rank.as_ref().filter(|_| known);
                    let line = rank.and_then(|r| if kind == "RANKED_SOLO_5x5" { r.solo.as_ref() } else { r.flex.as_ref() });
                    line.map(|r| (r.tier.clone(), r.division.clone(), r.points, r.wins, r.losses))
                };
                let found = found.filter(|r| !matches!(r.0.as_str(), "" | "NONE"));
                let blank = !mine && view.rank.is_none();
                let tier = found.as_ref().map_or(String::new(), |r| r.0.clone());
                let (rank_txt, detail) = match found {
                    Some((tier, division, points, wins, losses)) => {
                        let games = wins + losses;
                        let record = if games > 0 {
                            format!(" · {} 胜 {} 负 ({}%)", wins, losses, wins * 100 / games)
                        } else {
                            String::new()
                        };
                        (text::rank(&tier, &division), format!("{points} 胜点{record}"))
                    }
                    None => ("未定级".into(), String::new()),
                };
                row().gap(px(12.)).when(idx > 0 && !blank, |d| d.pl(px(20.)).border_l_1().border_color(brass_line())).when(
                    !blank,
                    |d| {
                        d.child(crest(store, &tier, px(42.))).child(
                            col()
                                .gap(px(2.))
                                .child(note(label).text_size(px(11.)).text_color(mist()))
                                .child(
                                    bold(rank_txt, px(16.))
                                        .text_color(if tier.is_empty() { fog() } else { tier_color(&tier) })
                                        .whitespace_nowrap(),
                                )
                                .child(note(detail).text_size(px(11.))),
                        )
                    },
                )
            })
            .collect();

        let counted: Vec<_> = view
            .games
            .iter()
            .filter(|_| known)
            .filter_map(|g| g.player(&view.puuid))
            .filter(|p| matches!(p.outcome, insights::Outcome::Win | insights::Outcome::Loss))
            .collect();
        let wins = counted.iter().filter(|p| p.outcome == insights::Outcome::Win).count();
        let sum = counted.iter().fold([0; 3], |t, p| [t[0] + p.kills, t[1] + p.deaths, t[2] + p.assists]);
        let recent = (!counted.is_empty()).then(|| {
            let rate = wins * 100 / counted.len();
            col()
                .gap(px(2.))
                .items_end()
                .child(note(format!("本页 {} 局 · {rate}%", counted.len())).text_size(px(11.)).text_color(mist()))
                .child(bold(format!("{wins} 胜 {} 负", counted.len() - wins), px(18.)).text_color(snow_hi()))
                .child(note(format!("KDA {}", score::kda_ratio(sum))).text_size(px(11.5)).text_color(gold()))
        });
        let name = match &self.query.who {
            _ if mine => None,
            Who::RiotId { name, tag } => Some((name.clone(), tag.clone())),
            _ => known.then(|| (view.name.clone(), view.tag.clone())),
        };
        row()
            .relative()
            .flex_none()
            .min_h(px(74.))
            .px(px(20.))
            .py(px(12.))
            .gap(px(22.))
            .rounded(RADIUS_S)
            .bg(linear_gradient(180., linear_color_stop(alpha(ink2(), 0.88), 0.), linear_color_stop(alpha(ink1(), 0.94), 1.)))
            .border_1()
            .border_color(brass_line())
            .child(div().absolute().left_0().top(px(8.)).bottom(px(8.)).w(px(2.)).bg(gold()))
            .children(name.map(|(name, tag)| {
                col()
                    .w(px(200.))
                    .flex_none()
                    .gap(px(4.))
                    .child(
                        row()
                            .gap(px(6.))
                            .child(bold(name, px(17.)).truncate().text_color(snow_hi()))
                            .child(note(format!("#{tag}")).flex_none()),
                    )
                    .when(known && !view.puuid.is_empty(), |d| d.child(self.note.clone()))
            }))
            .children(ranks)
            .child(div().flex_1())
            .children(recent)
    }

    fn pager(&self, cx: &Context<Self>) -> impl IntoElement {
        let page = self.query.page;
        let turn = |to: Option<usize>| {
            to.map(|page| {
                Box::new(cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                    this.open(HistoryQuery { page, ..this.query.clone() }, cx)
                })) as Click
            })
        };
        let more = self.fresh() && self.seen.more;
        row()
            .flex_none()
            .h(px(40.))
            .justify_center()
            .gap(px(14.))
            .child(icon_button("before", Icon::Before, "上一页", Tone::Outline, px(40.), turn(page.checked_sub(1))))
            .child(bold(format!("{}", page + 1), px(15.)).text_color(gold_hi()))
            .child(icon_button("after", Icon::After, "下一页", Tone::Outline, px(40.), turn(more.then_some(page + 1))))
    }

    fn list(&self, cx: &Context<Self>) -> AnyElement {
        let view = &self.seen;
        let same = view.query.as_ref() == Some(&self.query);
        let failed_now = same.then_some(view.status).and_then(|s| match s {
            Status::Failed(why) => Some(why.to_string()),
            _ => None,
        });
        if let Some(why) = failed_now {
            return failed(&why, Box::new(cx.listener(|this, _, _, cx| this.refresh(cx))));
        }
        if view.games.is_empty() {
            return match waiting(view.status).filter(|_| view.status != Status::Idle) {
                None if same => bold("没有对局记录", px(16.)).text_color(fog()).into_any_element(),
                _ => note("正在读取战绩…").into_any_element(),
            };
        }
        col()
            .gap(px(6.))
            .when(!same, |d| d.opacity(0.4))
            .children(view.games.iter().filter_map(|g| self.entry(g, cx)))
            .into_any_element()
    }

    fn detail(&self, compact: bool, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let Some(game) = self.seen.games.iter().find(|g| Some(g.id) == self.selected) else {
            return div().into_any_element();
        };
        let sides = if game.players.len() > 1 {
            score::from_record(game, &self.seen.puuid)
        } else if let Some(whole) = store.model.games.get(&game.id) {
            let who = lcu::types::Summoner { puuid: self.seen.puuid.clone(), ..Default::default() };
            score::from_game(whole, &who)
        } else {
            return note("正在读取这一局…").into_any_element();
        };
        let (this, region) = (cx.entity(), self.query.region);
        let open = move |l: &score::Line| -> Click {
            let (this, puuid) = (this.clone(), l.puuid.clone());
            Box::new(move |_, _, cx| {
                this.update(cx, |this, cx| {
                    let who = Who::Puuid(puuid.clone());
                    this.open(HistoryQuery { who, region, page: 0, queue: None }, cx)
                })
            })
        };
        let replay = store.model.replays.get(&game.id);
        let dl_busy = store.model.ops.busy(flow::OpKey::ReplayDownload(game.id));
        let watch_busy = store.model.ops.busy(flow::OpKey::ReplayWatch(game.id));
        let (replay_label, replay_action) = replay_button_state(replay, dl_busy, watch_busy, store.model.connected);
        let game_id = game.id;
        let replay_btn: AnyElement = match replay_action {
            Some(ReplayAction::Watch) => {
                let s = self.store.clone();
                hex_cta_sm(
                    ("replay-watch", game_id as u64),
                    replay_label,
                    Some(Box::new(move |_, _, cx| s.update(cx, |s, cx| s.act(Intent::WatchReplay(game_id), cx)))),
                )
                .into_any_element()
            }
            Some(ReplayAction::Download) => {
                let s = self.store.clone();
                hex_outline(
                    ("replay-dl", game_id as u64),
                    replay_label,
                    Some(Box::new(move |_, _, cx| s.update(cx, |s, cx| s.act(Intent::DownloadReplay(game_id), cx)))),
                )
                .h(px(30.))
                .px(px(12.))
                .text_color(gold_hi())
                .into_any_element()
            }
            None => hex_outline(("replay-na", game_id as u64), replay_label, None).h(px(30.)).px(px(12.)).into_any_element(),
        };
        let detail_bar = row()
            .flex_none()
            .pb(px(10.))
            .mb(px(10.))
            .gap(px(10.))
            .border_b_1()
            .border_color(soft_line())
            .child(bold(text::queue(game.queue), px(14.)).text_color(snow_hi()))
            .child(note(text::clock(game.seconds as u64)).text_color(mist()))
            .child(div().flex_1())
            .child(replay_btn);
        col()
            .p(px(14.))
            .rounded(RADIUS_S)
            .bg(alpha(ink1(), 0.86))
            .border_1()
            .border_color(brass_line())
            .child(detail_bar)
            .child(score::table(store, &sides, compact, Some(&open)))
            .into_any_element()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReplayAction {
    Download,
    Watch,
}

fn replay_button_state(
    meta: Option<&lcu::types::ReplayMetadata>,
    dl_busy: bool,
    watch_busy: bool,
    connected: bool,
) -> (String, Option<ReplayAction>) {
    if !connected {
        return ("不可用".into(), None);
    }
    if watch_busy {
        return ("打开中…".into(), None);
    }
    if dl_busy {
        return ("下载中…".into(), None);
    }
    match meta.map(|m| m.state.as_str()) {
        Some("watch") => ("观看回放".into(), Some(ReplayAction::Watch)),
        Some("downloading") => {
            let pct = meta.map_or(0, |m| m.download_progress);
            let label = if (1..=99).contains(&pct) { format!("下载中 {pct}%") } else { "下载中…".into() };
            (label, None)
        }
        Some("incompatible" | "missingOrExpired" | "lost" | "unsupported" | "error") => ("不可用".into(), None),
        Some("found" | "download" | "retryDownload" | "checking") | None => ("下载回放".into(), Some(ReplayAction::Download)),
        Some(_) => ("不可用".into(), None),
    }
}

fn short(queue: i64) -> &'static str {
    match queue {
        440 => "灵活",
        2400 => "海斗",
        id => text::queue(id),
    }
}

impl Render for History {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().width < px(1400.);
        let partial = self.fresh() && self.seen.source == Source::Client && !self.seen.games.is_empty();
        col()
            .relative()
            .size_full()
            .bg(alpha(ink0(), 0.94))
            .px(EDGE)
            .pt(px(18.))
            .pb(px(18.))
            .gap(px(14.))
            .child(self.tools(cx))
            .child(self.head(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(16.))
                    .child(
                        col()
                            .w(px(286.))
                            .flex_none()
                            .h_full()
                            .gap(px(8.))
                            .child(div().id("games").flex_1().min_h_0().overflow_y_scroll().child(self.list(cx)))
                            .when(partial, |d| d.child(note("战绩服务器连不上，来自客户端").text_color(mist())))
                            .child(self.pager(cx)),
                    )
                    .child(div().id("detail").flex_1().min_w_0().h_full().overflow_y_scroll().child(self.detail(compact, cx))),
            )
            .when(self.choosing, |d| d.child(self.regions(cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lcu::types::ReplayMetadata;

    #[test]
    fn replay_button_maps_lcu_states_cleanly() {
        let meta = |state: &str, p: i32| ReplayMetadata { game_id: 1, state: state.into(), download_progress: p };
        assert_eq!(replay_button_state(None, false, false, true), ("下载回放".into(), Some(ReplayAction::Download)));
        assert_eq!(
            replay_button_state(Some(&meta("found", 0)), false, false, true),
            ("下载回放".into(), Some(ReplayAction::Download))
        );
        assert_eq!(replay_button_state(Some(&meta("downloading", 42)), false, false, true), ("下载中 42%".into(), None));
        assert_eq!(
            replay_button_state(Some(&meta("watch", 100)), false, false, true),
            ("观看回放".into(), Some(ReplayAction::Watch))
        );
        assert_eq!(replay_button_state(Some(&meta("missingOrExpired", 0)), false, false, true), ("不可用".into(), None));
        assert_eq!(replay_button_state(Some(&meta("watch", 100)), false, false, false), ("不可用".into(), None));
    }
}
