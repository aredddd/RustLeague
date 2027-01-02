//! 对局中的静止页和对局后的结算页：点赞、赛后聊天、加好友、举报。

use std::collections::BTreeSet;

use flow::{Intent, OpKey, Phase};
use gpui::{
    AnyElement, Context, Entity, IntoElement, Render, SharedString, Window, div, linear_color_stop, linear_gradient, prelude::*,
    px,
};

use crate::{champ::Fit, chat::ChatBox, insight::Insight, people, score, store::Store, text, theme::*, widgets::*};

const REPORT_CATEGORIES: [(&str, &str); 5] = [
    ("LEAVING_AFK", "挂机 / 离开"),
    ("VERBAL_ABUSE", "言语辱骂"),
    ("INTENTIONAL_FEEDING", "故意送头"),
    ("NEGATIVE_ATTITUDE", "消极游戏"),
    ("CHEATING", "作弊 / 脚本"),
];

#[derive(Clone, Debug)]
struct ReportTarget {
    game_id: i64,
    summoner_id: i64,
    puuid: String,
    name: String,
}

pub struct After {
    store: Entity<Store>,
    insight: Entity<Insight>,
    postgame_chat: Entity<ChatBox>,
    chat_open: bool,
    reporting: Option<ReportTarget>,
    report_cats: BTreeSet<&'static str>,
}

impl After {
    pub fn new(store: Entity<Store>, insight: Entity<Insight>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this: &mut Self, store, cx| {
            let phase = store.read(cx).model.phase;
            if !matches!(phase, Phase::PreEndOfGame | Phase::EndOfGame) {
                this.chat_open = false;
                this.reporting = None;
                this.report_cats.clear();
            }
            cx.notify();
        })
        .detach();
        cx.observe(&insight, |_, _, cx| cx.notify()).detach();
        let postgame_chat = cx.new(|cx| ChatBox::postgame(store.clone(), cx));
        Self { store, insight, postgame_chat, chat_open: false, reporting: None, report_cats: BTreeSet::new() }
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

    fn message(&self, title: &'static str, action: Option<AnyElement>) -> gpui::Div {
        col()
            .size_full()
            .justify_end()
            .px(EDGE)
            .pb(px(72.))
            .gap(px(10.))
            .child(loud(title, px(84.)).text_color(snow_hi()))
            .children(action.map(|a| row().pt(px(20.)).child(a)))
    }

    /// PreEndOfGame 队友点赞卡片。
    fn honor_vote(&self, cx: &Context<Self>, footer: AnyElement) -> gpui::Div {
        let store = self.store.read(cx);
        let model = &store.model;
        let ballot = model.honor_ballot.as_ref();
        let busy = model.ops.busy(OpKey::Honor);
        let game_id = ballot.map_or(0, |b| b.game_id);
        let cards: Vec<AnyElement> = ballot
            .into_iter()
            .flat_map(|b| b.candidates())
            .filter(|p| !p.bot_player)
            .map(|p| {
                let done = model.honored_players.contains(&p.summoner_id);
                let sid = p.summoner_id;
                let puuid = p.puuid.clone();
                let name = if p.summoner_name.is_empty() {
                    model.champion_name(p.champion_id).to_string()
                } else {
                    p.summoner_name.clone()
                };
                col()
                    .id(SharedString::from(format!("honor-card-{sid}-{puuid}")))
                    .w(px(164.))
                    .p(px(16.))
                    .gap(px(10.))
                    .items_center()
                    .rounded(RADIUS_S)
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(alpha(ink2(), 0.92), 0.),
                        linear_color_stop(alpha(ink1(), 0.96), 1.),
                    ))
                    .border_1()
                    .border_color(if done { gold_hi().into() } else { brass_line() })
                    .child(champion(store, p.champion_id, px(58.)))
                    .child(bold(name, px(14.)).w_full().text_center().truncate().text_color(snow_hi()))
                    .child(if done {
                        note("已点赞").text_color(gold_hi()).into_any_element()
                    } else {
                        hex_outline(
                            SharedString::from(format!("honor-go-{sid}-{puuid}")),
                            "点赞",
                            (!busy).then(|| {
                                self.act(Intent::HonorPlayer {
                                    game_id,
                                    summoner_id: sid,
                                    puuid: puuid.clone(),
                                    category: "HEART".into(),
                                })
                            }),
                        )
                        .h(px(28.))
                        .px(px(14.))
                        .text_color(gold_hi())
                        .into_any_element()
                    })
                    .into_any_element()
            })
            .collect();
        col()
            .size_full()
            .justify_end()
            .px(EDGE)
            .pb(px(56.))
            .gap(px(22.))
            .child(loud("点赞队友", px(64.)).text_color(snow_hi()))
            .child(row().flex_wrap().gap(px(14.)).children(cards))
            .child(footer)
    }

    fn report_modal(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let target = self.reporting.as_ref()?;
        let can_submit = !self.report_cats.is_empty();
        let target_send = target.clone();
        let cats_send: Vec<String> = self.report_cats.iter().map(|s| (*s).to_string()).collect();
        Some(
            div()
                .id("report-backdrop")
                .occlude()
                .absolute()
                .inset_0()
                .bg(alpha(ink0(), 0.72))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    col()
                        .w(px(360.))
                        .p(px(20.))
                        .gap(px(14.))
                        .rounded(RADIUS)
                        .bg(ink1())
                        .border_1()
                        .border_color(brass_line_mid())
                        .shadow_lg()
                        .child(top_gold_trim(px(20.)))
                        .child(
                            row()
                                .gap(px(8.))
                                .child(diamond(px(4.), alpha(foe(), 0.9)))
                                .child(bold(format!("举报 {}", target.name), px(16.)).text_color(snow_hi()).flex_1().truncate()),
                        )
                        .child(row().flex_wrap().gap(px(8.)).children(REPORT_CATEGORIES.into_iter().map(|(code, label)| {
                            let on = self.report_cats.contains(code);
                            hex_pill(
                                SharedString::from(format!("rep-cat-{code}")),
                                label,
                                on,
                                Box::new(cx.listener(move |this, _, _, cx| {
                                    if !this.report_cats.remove(code) {
                                        this.report_cats.insert(code);
                                    }
                                    cx.notify();
                                })),
                            )
                            .h(px(30.))
                        })))
                        .child(
                            row()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    hex_outline(
                                        "rep-cancel",
                                        "取消",
                                        Some(Box::new(cx.listener(|this, _, _, cx| {
                                            this.reporting = None;
                                            this.report_cats.clear();
                                            cx.notify();
                                        }))),
                                    )
                                    .h(px(32.)),
                                )
                                .child(if can_submit {
                                    hex_cta_sm(
                                        "rep-submit",
                                        "提交举报",
                                        Some(Box::new(cx.listener(move |this, _, _, cx| {
                                            let intent = Intent::ReportPlayer {
                                                game_id: target_send.game_id,
                                                summoner_id: target_send.summoner_id,
                                                puuid: target_send.puuid.clone(),
                                                categories: cats_send.clone(),
                                            };
                                            this.store.update(cx, |s, cx| s.act(intent, cx));
                                            this.reporting = None;
                                            this.report_cats.clear();
                                            cx.notify();
                                        }))),
                                    )
                                    .into_any_element()
                                } else {
                                    hex_outline("rep-submit", "提交举报", None).h(px(32.)).into_any_element()
                                }),
                        ),
                )
                .into_any_element(),
        )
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
            if model.phase == Phase::PreEndOfGame
                && model.honor_ballot.as_ref().is_some_and(|b| b.candidates().iter().any(|p| !p.bot_player))
            {
                return self.honor_vote(cx, both.into_any_element());
            }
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
        let game_id = eog.game_id;
        let honors_received = model.honors_received;
        let ballot_ids: BTreeSet<i64> =
            model.honor_ballot.iter().flat_map(|b| b.candidates()).filter(|p| !p.bot_player).map(|p| p.summoner_id).collect();
        let row_actions = |l: &score::Line, ours: bool| -> Option<AnyElement> {
            if l.me || (l.summoner_id <= 0 && l.puuid.is_empty()) {
                return None;
            }
            let sid = l.summoner_id;
            let puuid = l.puuid.clone();
            let can_honor = (ours || ballot_ids.contains(&sid)) && (sid > 0 || !puuid.is_empty());
            let honored = model.honored_players.contains(&sid);
            let is_friend =
                model.friends.iter().any(|f| (sid > 0 && f.summoner_id == sid) || (!puuid.is_empty() && f.puuid == puuid));
            let added = model.added_friends.contains(&sid);
            let reported = model.reported_players.contains(&sid);
            let report_target = ReportTarget { game_id, summoner_id: sid, puuid: puuid.clone(), name: l.name.clone() };
            let honor_btn = can_honor.then(|| {
                if honored {
                    note("已赞").text_size(px(11.)).text_color(gold()).into_any_element()
                } else {
                    let puuid = puuid.clone();
                    hex_outline(
                        SharedString::from(format!("eog-honor-{sid}-{puuid}")),
                        "赞",
                        free(OpKey::Honor).then(|| {
                            self.act(Intent::HonorPlayer { game_id, summoner_id: sid, puuid, category: "HEART".into() })
                        }),
                    )
                    .h(px(24.))
                    .px(px(8.))
                    .text_size(px(11.))
                    .text_color(gold_hi())
                    .into_any_element()
                }
            });
            let friend_btn = (!is_friend).then(|| {
                if added {
                    note("已申请").text_size(px(11.)).text_color(mist()).into_any_element()
                } else {
                    let intent = Intent::AddFriend {
                        summoner_id: sid,
                        puuid: puuid.clone(),
                        game_name: l.game_name.clone(),
                        tag_line: l.tag_line.clone(),
                    };
                    hex_outline(
                        SharedString::from(format!("eog-add-{sid}-{puuid}")),
                        "加好友",
                        free(OpKey::AddFriend(sid)).then(|| self.act(intent)),
                    )
                    .h(px(24.))
                    .px(px(8.))
                    .text_size(px(11.))
                    .into_any_element()
                }
            });
            let report_btn = if reported {
                note("已举报").text_size(px(11.)).text_color(mist()).into_any_element()
            } else {
                hex_outline(
                    SharedString::from(format!("eog-rep-{sid}-{puuid}")),
                    "举报",
                    free(OpKey::Report(sid)).then(|| {
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.report_cats.clear();
                            this.reporting = Some(report_target.clone());
                            cx.notify();
                        })) as Click
                    }),
                )
                .h(px(24.))
                .px(px(8.))
                .text_size(px(11.))
                .text_color(foe())
                .into_any_element()
            };
            Some(row().flex_none().gap(px(4.)).children(honor_btn).children(friend_btn).child(report_btn).into_any_element())
        };
        let chat_room = model.postgame_chat_id();
        let chat_count = chat_room.and_then(|id| model.messages.get(id)).map_or(0, |list| {
            list.iter().filter(|m| matches!(m.kind.as_str(), "chat" | "groupchat") && !m.body.is_empty()).count()
        });
        let chat_drawer = (self.chat_open && chat_room.is_some()).then(|| {
            col()
                .id("postgame-chat-drawer")
                .occlude()
                .absolute()
                .left(EDGE)
                .bottom(px(84.))
                .w(px(360.))
                .h(px(240.))
                .p(px(12.))
                .gap(px(8.))
                .rounded(RADIUS)
                .bg(alpha(ink1(), 0.96))
                .border_1()
                .border_color(brass_line_mid())
                .shadow_lg()
                .child(top_gold_trim(px(20.)))
                .child(
                    row()
                        .flex_none()
                        .gap(px(8.))
                        .child(diamond(px(4.), alpha(gold(), 0.9)))
                        .child(bold("赛后聊天", px(13.)).text_color(snow_hi()).flex_1())
                        .child(
                            hex_outline(
                                "postgame-chat-close",
                                "×",
                                Some(Box::new(cx.listener(|this, _, _, cx| {
                                    this.chat_open = false;
                                    cx.notify();
                                }))),
                            )
                            .h(px(24.))
                            .px(px(8.)),
                        ),
                )
                .child(div().flex_1().min_h_0().child(self.postgame_chat.clone()))
        });
        col()
            .relative()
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
                            row()
                                .gap(px(10.))
                                .child(div().child(format!(
                                    "{}，{}",
                                    store.model.champion_name(m.champion),
                                    text::clock(eog.game_length as u64)
                                )))
                                .when(honors_received > 0, |d| {
                                    d.child(
                                        div()
                                            .px(px(8.))
                                            .py(px(2.))
                                            .rounded(RADIUS_S)
                                            .bg(alpha(gold(), 0.16))
                                            .border_1()
                                            .border_color(brass_line_mid())
                                            .text_size(px(12.))
                                            .text_color(gold_hi())
                                            .child(format!("收到点赞 ×{honors_received}")),
                                    )
                                }),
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
            .child(div().id("eog").flex_1().min_h_0().overflow_y_scroll().px(EDGE).child(score::table_with_actions(
                store,
                &sides,
                false,
                None,
                Some(&row_actions),
            )))
            .child(
                col().flex_none().px(EDGE).pt(px(14.)).pb(px(22.)).child(
                    row()
                        .gap(px(12.))
                        .when(chat_room.is_some(), |d| {
                            let label = if chat_count > 0 { format!("赛后聊天 {chat_count}") } else { "赛后聊天".into() };
                            d.child(
                                hex_pill(
                                    "postgame-chat-toggle",
                                    label,
                                    self.chat_open,
                                    Box::new(cx.listener(|this, _, _, cx| {
                                        crate::sound::play(crate::sound::Sound::Click);
                                        this.chat_open = !this.chat_open;
                                        cx.notify();
                                    })),
                                )
                                .h(px(36.)),
                            )
                        })
                        .children(self.counting(cx))
                        .child(div().flex_1())
                        .children(skip)
                        .child(home)
                        .child(again),
                ),
            )
            .children(chat_drawer)
            .children(self.report_modal(cx))
    }
}
