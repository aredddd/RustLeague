//! 对局中的静止页和对局后的结算页。

use flow::{Intent, OpKey, Phase};
use gpui::{Context, Entity, IntoElement, Render, Window, div, prelude::*, px};

use crate::{champ::Fit, insight::Insight, people, score, store::Store, text, theme::*, widgets::*};

pub struct After {
    store: Entity<Store>,
    insight: Entity<Insight>,
}

impl After {
    pub fn new(store: Entity<Store>, insight: Entity<Insight>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        cx.observe(&insight, |_, _, cx| cx.notify()).detach();
        Self { store, insight }
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }

    /// 对局中从托盘打开时：双方名单和各人近况。
    fn playing(&self, cx: &Context<Self>) -> gpui::Div {
        let store = self.store.read(cx);
        let players = &self.insight.read(cx).players;
        let side = |label: &'static str, tint, list: &[insights::PlayerCard]| {
            col()
                .flex_1()
                .min_w_0()
                .gap(px(6.))
                .child(bold(label, px(17.)).text_color(tint))
                .children(list.iter().map(|c| people::line(store, c, Fit::PLAIN)))
        };
        self.message("对局进行中", None).when(!players.allies.is_empty(), |d| {
            d.child(div().flex().pt(px(20.)).gap(PAD).child(side("己方", ally(), &players.allies)).child(side(
                "敌方",
                foe(),
                &players.enemies,
            )))
        })
    }

    /// 自动再来一局的倒计时，旁边可以取消这一次。
    fn counting(&self, cx: &Context<Self>) -> Option<gpui::Div> {
        let left = self.insight.read(cx).counting()[1]?;
        let insight = self.insight.clone();
        let skip = Box::new(move |_: &_, _: &mut _, cx: &mut gpui::App| insight.update(cx, |i, cx| i.skip(cx)));
        Some(
            row()
                .gap(px(14.))
                .child(bold(format!("{left} 秒后再来一局"), px(17.)))
                .child(button("skip-again", "取消", Tone::Outline, Some(skip)).h(px(40.))),
        )
    }

    fn message(&self, title: &'static str, action: Option<gpui::AnyElement>) -> gpui::Div {
        col()
            .size_full()
            .justify_end()
            .px(EDGE)
            .pb(px(72.))
            .gap(px(10.))
            .child(loud(title, px(84.)).text_color(snow_hi()))
            .children(action.map(|a| row().pt(px(20.)).child(a)))
    }
}

impl Render for After {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let free = |key| !model.ops.busy(key);
        match model.phase {
            Phase::GameStart => return self.message("正在进入游戏", None),
            Phase::InGame => return self.playing(cx),
            Phase::Reconnect => {
                let b =
                    hero_button("reconnect", "重新连接", Tone::Gold, free(OpKey::Reconnect).then(|| self.act(Intent::Reconnect)));
                return self.message("和游戏断开了", Some(b.into_any_element()));
            }
            Phase::Failed => {
                let b =
                    hero_button("repair", "切回官方界面", Tone::Gold, free(OpKey::ShowUx).then(|| self.act(Intent::HandBack)));
                return self.message("游戏没有启动成功", Some(b.into_any_element()));
            }
            Phase::WaitingForStats => {
                let b = hero_button(
                    "skip-stats",
                    "跳过结算，回到大厅",
                    Tone::Outline,
                    free(OpKey::ExitPostgame).then(|| self.act(Intent::ExitPostgame)),
                );
                return self.message("正在等待结算", Some(b.into_any_element()));
            }
            _ => {}
        }
        let again = hero_button("again", "再来一局", Tone::Gold, free(OpKey::PlayAgain).then(|| self.act(Intent::PlayAgain)));
        let home =
            hero_button("home", "回到大厅", Tone::Outline, free(OpKey::ExitPostgame).then(|| self.act(Intent::ExitPostgame)));
        let skip = model
            .honor_step
            .as_ref()
            .map(|_| hero_button("skip", "跳过点赞", Tone::Outline, free(OpKey::SkipHonor).then(|| self.act(Intent::SkipHonor))));
        let Some(eog) = &model.eog else {
            let both = row().gap(px(12.)).child(home).child(again).children(skip).children(self.counting(cx));
            return self.message("对局结束", Some(both.into_any_element()));
        };
        let sides = score::from_eog(eog);
        let won = sides.iter().any(|s| s.ours && s.won);
        let (verdict, tint) = match () {
            _ if eog.game_ended_in_early_surrender => ("重开", mist()),
            _ if won => ("胜利", ally()),
            _ => ("失败", foe()),
        };
        let me = sides.iter().flat_map(|s| &s.lines).find(|l| l.me);
        let tier = model.lp_change.as_ref().map(|l| l.tier.clone());
        let lp = model.lp_change.as_ref().filter(|l| l.game_id == 0 || l.game_id == eog.game_id).map(|l| {
            let up = l.league_points_delta >= 0;
            col()
                .gap(px(2.))
                .child(
                    bold(format!("{}{} 胜点", if up { "+" } else { "−" }, l.league_points_delta.abs()), px(40.))
                        .text_color(if up { ally() } else { foe() }),
                )
                .child(div().child(format!("{}，{} 胜点", text::rank(&l.tier, &l.division), l.league_points)))
        });
        col()
            .size_full()
            .child(
                // 结果直接压在自己英雄的原画上
                row()
                    .flex_none()
                    .h(px(190.))
                    .px(EDGE)
                    .gap(px(36.))
                    .child(loud(verdict, px(120.)).text_color(tint))
                    .children(me.map(|m| {
                        col().gap(px(2.)).child(bold(format!("{} / {} / {}", m.kda[0], m.kda[1], m.kda[2]), px(34.))).child(
                            div().child(format!(
                                "{}，{}",
                                store.model.champion_name(m.champion),
                                text::clock(eog.game_length as u64)
                            )),
                        )
                    }))
                    .child(div().flex_1())
                    .children(lp.map(|l| {
                        row()
                            .gap(px(16.))
                            .p(px(16.))
                            .pr(px(24.))
                            .rounded(RADIUS)
                            .bg(glass())
                            .children(tier.map(|t| crest(store, &t, px(76.))))
                            .child(l)
                    })),
            )
            .child(
                div().id("eog").flex_1().min_h_0().overflow_y_scroll().px(EDGE).child(score::table(store, &sides, false, None)),
            )
            .child(col().flex_none().px(EDGE).pt(px(14.)).pb(px(22.)).child(
                row().gap(px(12.)).children(self.counting(cx)).child(div().flex_1()).children(skip).child(home).child(again),
            ))
    }
}
