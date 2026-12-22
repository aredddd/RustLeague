//! 战绩：左边最近对局，右边选中那一局的双方数据。

use flow::Intent;
use gpui::{Context, Entity, IntoElement, Render, Window, div, prelude::*, px};
use lcu::types::Game;

use crate::{score, store::Store, text, theme::*, widgets::*};

pub struct History {
    store: Entity<Store>,
    selected: Option<i64>,
}

impl History {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this: &mut Self, store, cx| {
            // 列表到了就默认打开最近一局
            let first = store.read(cx).model.history.as_ref().and_then(|h| h.first()).map(|g| g.game_id);
            if let Some(id) = first.filter(|_| this.selected.is_none()) {
                this.select(id, cx);
            }
            cx.notify();
        })
        .detach();
        Self { store, selected: None }
    }

    /// 每次切到这一页都刷新列表，旧内容先留着。
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.store.update(cx, |s, cx| s.act(Intent::LoadHistory, cx));
    }

    fn select(&mut self, id: i64, cx: &mut Context<Self>) {
        self.selected = Some(id);
        // 观察回调里不能直接再改仓储，推迟到本轮更新之后
        let store = self.store.clone();
        cx.defer(move |cx| store.update(cx, |s, cx| s.act(Intent::OpenGame(id), cx)));
        cx.notify();
    }

    fn entry(&self, game: &Game, cx: &Context<Self>) -> Option<impl IntoElement> {
        let store = self.store.read(cx);
        let me = game.participants.first()?;
        let s = &me.stats;
        let (label, tint) = verdict(game)?;
        let id = game.game_id;
        let on = self.selected == Some(id);
        Some(
            row()
                .id(("game", id as u64))
                .h(px(64.))
                .flex_none()
                .pr(px(14.))
                .gap(px(12.))
                .rounded(RADIUS_S)
                .cursor_pointer()
                .overflow_hidden()
                .relative()
                .bg(if on { ink2().into() } else { alpha(ink1(), 0.8) })
                .when(!on, |d| d.hover(|s| s.bg(ink2())))
                .child(div().w(px(4.)).h_full().bg(tint))
                .child(champion(store, me.champion_id, px(46.)))
                .child(
                    col()
                        .flex_1()
                        .gap(px(2.))
                        .child(
                            row()
                                .gap(px(8.))
                                .child(bold(label, px(17.)).text_color(tint))
                                .child(note(text::queue(game.queue_id))),
                        )
                        .child(
                            note(format!(
                                "{}，{}",
                                text::ago(game.game_creation, Store::epoch_ms() as i64),
                                text::clock(game.game_duration as u64)
                            ))
                            .text_color(mist()),
                        ),
                )
                .child(
                    col()
                        .items_end()
                        .gap(px(2.))
                        .child(bold(format!("{} / {} / {}", s.kills, s.deaths, s.assists), px(17.)))
                        .child(note(format!("KDA {}", score::kda_ratio([s.kills, s.deaths, s.assists]))).text_color(mist())),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.select(id, cx))),
        )
    }
}

/// 列表里只有自己一个参与者，胜负直接看自己；重开局不算胜负。
fn verdict(game: &Game) -> Option<(&'static str, gpui::Rgba)> {
    let s = &game.participants.first()?.stats;
    Some(match () {
        _ if s.game_ended_in_early_surrender => ("重开", mist()),
        _ if s.win => ("胜利", ally()),
        _ => ("失败", foe()),
    })
}

impl Render for History {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 窗口窄时详情只剩五百多像素，改用紧凑列宽
        let compact = window.viewport_size().width < px(1400.);
        let store = self.store.read(cx);
        let model = &store.model;
        let games = model.history.as_deref().unwrap_or_default();
        let counted: Vec<_> =
            games.iter().filter_map(|g| g.participants.first()).filter(|p| !p.stats.game_ended_in_early_surrender).collect();
        let wins = counted.iter().filter(|p| p.stats.win).count();
        let sum = counted.iter().fold([0; 3], |t, p| [t[0] + p.stats.kills, t[1] + p.stats.deaths, t[2] + p.stats.assists]);
        let ranks = [("RANKED_SOLO_5x5", "单双排"), ("RANKED_FLEX_SR", "灵活排位")].map(|(kind, label)| {
            let r = model.ranked.queues.iter().find(|r| r.queue_type == kind);
            let (rank, detail) = match r.filter(|r| !matches!(r.tier.as_str(), "" | "NONE")) {
                Some(r) => {
                    let games = (r.wins + r.losses).max(1);
                    let record = if r.wins + r.losses > 0 {
                        format!("，{} 胜 {} 负，胜率 {}%", r.wins, r.losses, r.wins * 100 / games)
                    } else {
                        String::new()
                    };
                    (text::rank(&r.tier, &r.division), format!("{} 胜点{record}", r.league_points))
                }
                None => ("未定级".into(), String::new()),
            };
            row()
                .gap(px(12.))
                .child(crest(store, r.map_or("", |r| &r.tier), px(84.)))
                .child(col().gap(px(3.)).child(note(label)).child(bold(rank, px(28.))).child(note(detail)))
        });
        let recent = (!counted.is_empty()).then(|| {
            col()
                .gap(px(3.))
                .items_end()
                .child(note(format!("最近 {} 局", counted.len())))
                .child(bold(format!("{wins} 胜 {} 负", counted.len() - wins), px(28.)))
                .child(note(format!("KDA {}", score::kda_ratio(sum))))
        });
        let detail = self.selected.and_then(|id| model.games.get(&id));
        let right = match detail {
            Some(game) => {
                let me = model.me.clone().unwrap_or_default();
                col().child(score::table(store, &score::from_game(game, &me), compact)).into_any_element()
            }
            None if self.selected.is_some() => note("正在读取这一局…").into_any_element(),
            None => div().into_any_element(),
        };
        let list = match (&model.history, &model.history_error) {
            (_, Some(e)) => col()
                .gap(px(10.))
                .child(div().text_color(foe_hi()).child("战绩读取失败"))
                .child(note(e.clone()))
                .child(row().child(button(
                    "retry",
                    "再试一次",
                    Tone::Outline,
                    Some(Box::new(cx.listener(|this, _, _, cx| this.refresh(cx)))),
                )))
                .into_any_element(),
            (None, _) => note("正在读取战绩…").into_any_element(),
            (Some(h), _) if h.is_empty() => {
                col().gap(px(4.)).child(bold("还没有对局记录", px(18.))).child(note("打完一局后会出现在这里")).into_any_element()
            }
            (Some(h), _) => col().gap(px(4.)).children(h.iter().filter_map(|g| self.entry(g, cx))).into_any_element(),
        };
        col()
            .size_full()
            .px(EDGE)
            .pt(px(20.))
            .pb(px(20.))
            .gap(px(18.))
            .child(row().flex_none().gap(px(44.)).children(ranks).child(div().flex_1()).children(recent))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(PAD)
                    .child(div().id("games").w(px(332.)).flex_none().h_full().overflow_y_scroll().child(list))
                    .child(div().id("detail").flex_1().min_w_0().h_full().overflow_y_scroll().child(right)),
            )
    }
}
