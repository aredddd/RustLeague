//! 对局中的静止页和对局后的结算页。

use flow::{Intent, OpKey, Phase};
use gpui::{Context, Entity, IntoElement, Render, Window, div, prelude::*, px};

use crate::{score, store::Store, text, theme::*, widgets::*};

pub struct After {
    store: Entity<Store>,
}

impl After {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self { store }
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }

    fn message(&self, title: &'static str, detail: &'static str, action: Option<gpui::AnyElement>) -> gpui::Div {
        col()
            .size_full()
            .justify_center()
            .px(px(96.))
            .gap(px(14.))
            .child(display(title, px(72.)).text_color(paper_hi()))
            .child(div().text_size(size::LEAD).text_color(fog()).child(detail))
            .children(action.map(|a| row().pt(px(20.)).child(a)))
    }
}

impl Render for After {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let free = |key| !model.ops.busy(key);
        match model.phase {
            Phase::GameStart => return self.message("正在进入游戏", "游戏窗口马上出现", None),
            Phase::InGame => return self.message("对局进行中", "这里已停止刷新，打完会自动回来", None),
            Phase::Reconnect => {
                let b = hero_button(
                    "reconnect",
                    "重新连接",
                    Tone::Paper,
                    free(OpKey::Reconnect).then(|| self.act(Intent::Reconnect)),
                );
                return self.message("对局还在继续", "你和游戏断开了", Some(b.into_any_element()));
            }
            Phase::Failed => {
                return self.message("游戏没有启动成功", "可以点右上角切回官方界面，让它来修复", None);
            }
            Phase::WaitingForStats => return self.message("正在等待结算", "通常几秒就好", None),
            _ => {}
        }
        let again = hero_button("again", "再来一局", Tone::Paper, free(OpKey::PlayAgain).then(|| self.act(Intent::PlayAgain)));
        let skip = model.honor_step.as_ref().map(|_| {
            row()
                .gap(px(14.))
                .px(px(18.))
                .h(px(56.))
                .rounded(RADIUS)
                .bg(ink1())
                .child(div().flex_1().text_color(fog()).child("点赞环节暂时要在官方界面完成，也可以直接跳过"))
                .child(button("skip", "跳过点赞", Tone::Outline, free(OpKey::SkipHonor).then(|| self.act(Intent::SkipHonor))))
        });
        let Some(eog) = &model.eog else {
            return col()
                .size_full()
                .child(self.message("对局结束", "正在读取结算数据", Some(again.into_any_element())))
                .children(skip);
        };
        let sides = score::from_eog(eog);
        let won = sides.iter().any(|s| s.ours && s.won);
        let (verdict, tint) = match () {
            _ if eog.game_ended_in_early_surrender => ("重开", mist()),
            _ if won => ("胜利", celadon()),
            _ => ("失败", cinnabar()),
        };
        let me = sides.iter().flat_map(|s| &s.lines).find(|l| l.me);
        let art = me.and_then(|m| store.champion_tile(m.champion, 0));
        let lp = model.lp_change.as_ref().filter(|l| l.game_id == 0 || l.game_id == eog.game_id).map(|l| {
            let up = l.league_points_delta >= 0;
            col()
                .items_end()
                .gap(px(2.))
                .child(
                    display(format!("{}{} 胜点", if up { "+" } else { "−" }, l.league_points_delta.abs()), px(40.))
                        .text_color(if up { celadon() } else { cinnabar() }),
                )
                .child(note(format!("{} · {} 胜点", text::rank(&l.tier, &l.division), l.league_points)))
        });
        col()
            .size_full()
            .child(
                div()
                    .relative()
                    .h(px(150.))
                    .flex_none()
                    .bg(ink1())
                    .children(art.map(|a| {
                        div()
                            .absolute()
                            .right_0()
                            .top_0()
                            .bottom_0()
                            .w(px(620.))
                            .overflow_hidden()
                            .child(cover(a).opacity(0.45))
                            .child(div().absolute().inset_0().bg(gpui::linear_gradient(
                                90.,
                                gpui::linear_color_stop(ink1(), 0.0),
                                gpui::linear_color_stop(alpha(ink1(), 0.0), 1.0),
                            )))
                    }))
                    .child(
                        row()
                            .relative()
                            .size_full()
                            .px(px(36.))
                            .gap(px(32.))
                            .child(display(verdict, px(84.)).text_color(tint))
                            .children(me.map(|m| {
                                col()
                                    .gap(px(4.))
                                    .child(display(format!("{} / {} / {}", m.kda[0], m.kda[1], m.kda[2]), px(32.)))
                                    .child(note(format!(
                                        "{} · {}",
                                        store.model.champion_name(m.champion),
                                        text::clock(eog.game_length as u64)
                                    )))
                            }))
                            .child(div().flex_1())
                            .children(lp),
                    ),
            )
            .child(
                div()
                    .id("eog")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(36.))
                    .py(px(18.))
                    .child(score::table(store, &sides, false)),
            )
            .child(
                col().flex_none().px(px(36.)).pt(px(14.)).pb(px(24.)).gap(px(12.)).children(skip).child(
                    row()
                        .justify_end()
                        .gap(px(12.))
                        .child(hero_button("home", "回到大厅", Tone::Outline, Some(self.act(Intent::LeaveLobby))))
                        .child(again),
                ),
            )
    }
}
