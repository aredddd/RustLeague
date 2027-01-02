//! 大厅：左轨分域选模式、居中双层暗金组队大厅、分路与云顶装扮、排队。

use std::{
    collections::BTreeSet,
    sync::{Mutex, OnceLock},
    time::Duration,
};

use flow::{Hall, Intent, OpKey, Phase, TftSlot};
use gpui::{
    Animation, AnimationExt, AnyElement, Context, Div, Entity, FontWeight, IntoElement, PathBuilder, Pixels, Render,
    SharedString, Stateful, Styled, Window, canvas, div, ease_out_quint, linear_color_stop, linear_gradient, point, prelude::*,
    px, relative, rgb,
};
use lcu::types::{Lobby, LobbyMember, Queue};

use crate::{
    art,
    chat::ChatBox,
    icons::{Icon, icon, named},
    insight::{Insight, Switch},
    store::{Look, Store},
    text,
    theme::*,
    ticker::Ticker,
    widgets::*,
};

/// 常玩的排前面，其余按编号。
const FAVOURITES: [i64; 12] = [420, 440, 400, 430, 480, 490, 450, 2400, 1100, 1090, 1160, 1130];
const POSITIONS: [&str; 6] = ["TOP", "JUNGLE", "MIDDLE", "BOTTOM", "UTILITY", "FILL"];
/// 自定义 / 训练模式添加电脑时轮换使用的常见英雄编号
const BOT_CHAMPIONS: [i64; 10] = [1, 22, 86, 18, 99, 11, 54, 12, 17, 21];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Realm {
    Rift,
    Aram,
    Tft,
    Other,
}

impl Realm {
    fn of(q: &Queue) -> Self {
        if flow::room::is_tft_queue(q) {
            Self::Tft
        } else if q.map_id == 12 || matches!(q.id, 450 | 2400) || matches!(q.game_mode.as_str(), "ARAM" | "KIWI") {
            Self::Aram
        } else if q.map_id == 11
            || matches!(q.id, 420 | 440 | 400 | 430 | 480 | 490)
            || matches!(q.game_mode.as_str(), "CLASSIC" | "SWIFTPLAY")
        {
            Self::Rift
        } else {
            Self::Other
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Rift => "召唤师峡谷",
            Self::Aram => "嚎哭深渊",
            Self::Tft => "云顶之弈",
            Self::Other => "限时模式",
        }
    }

    fn kicker(self, q: &Queue) -> &'static str {
        match self {
            Self::Rift => "5V5 召唤师峡谷",
            Self::Aram => "5V5 嚎哭深渊",
            Self::Tft if q.id == 1160 || q.name.contains("双人") || q.short_name.contains("双人") => "4×2 云顶之弈",
            Self::Tft => "8人 云顶之弈",
            Self::Other if q.map_id == 30 || q.game_mode == "CHERRY" => "2V2 斗魂竞技场",
            Self::Other => "限时轮换",
        }
    }
}

pub struct LobbyView {
    store: Entity<Store>,
    insight: Entity<Insight>,
    /// 两个开关上次画出来的样子
    switches: [bool; 2],
    /// 左侧模式目录当前选中的队列编号
    selected_mode: Option<i64>,
    /// 用户在大厅手动隐藏的模式编号
    hidden: BTreeSet<i64>,
    /// 是否展开已隐藏模式列表
    show_hidden: bool,
    /// 云顶之弈房间正在切换的装扮分类
    tft_picker: Option<TftSlot>,
    /// 组队大厅队内聊天框
    lobby_chat: Entity<ChatBox>,
    /// 是否展开大厅队内聊天抽屉
    chat_open: bool,
    /// 房间内左侧模式栏是否折叠
    rail_collapsed: bool,
    timer: Entity<Ticker>,
    penalty: Entity<Ticker>,
}

impl LobbyView {
    pub fn new(store: Entity<Store>, insight: Entity<Insight>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this: &mut Self, store, cx| {
            let model = &store.read(cx).model;
            let in_tft = model.lobby.as_ref().is_some_and(|l| flow::room::is_tft_config(&l.game_config));
            if !in_tft || model.phase == Phase::Matchmaking {
                this.tft_picker = None;
            }
            if model.lobby.is_none() {
                this.chat_open = false;
            }
            cx.notify();
        })
        .detach();
        cx.observe(&insight, |this: &mut Self, insight, cx| {
            let now = switches(insight.read(cx));
            if now != this.switches {
                this.switches = now;
                cx.notify();
            }
        })
        .detach();
        let known = switches(insight.read(cx));
        let timer = cx.new(|cx| {
            Ticker::new(store.clone(), cx, |s| {
                (s.model.phase == Phase::Matchmaking).then(|| {
                    let seconds = s.model.queued_ms(s.now()) / 1000;
                    bold(text::clock(seconds), px(38.)).text_color(gold_hi()).into_any_element()
                })
            })
        });
        let penalty = cx.new(|cx| {
            Ticker::new(store.clone(), cx, |s| {
                let (why, left) = s.model.penalty(s.now()).filter(|p| p.1 > 0)?;
                Some(
                    row()
                        .gap(px(10.))
                        .child(bold(text::clock(left), px(22.)).text_color(warn()))
                        .child(note(why))
                        .into_any_element(),
                )
            })
        });
        let hidden = load_hidden();
        let lobby_chat = cx.new(|cx| ChatBox::lobby(store.clone(), cx));
        Self {
            store,
            insight,
            switches: known,
            selected_mode: None,
            hidden,
            show_hidden: false,
            tft_picker: None,
            lobby_chat,
            chat_open: false,
            rail_collapsed: false,
            timer,
            penalty,
        }
    }

    /// 展开云顶之弈装扮选择抽屉（截图与测试共用）。
    pub fn open_tft_picker(&mut self, slot: TftSlot, cx: &mut Context<Self>) {
        self.tft_picker = Some(slot);
        cx.notify();
    }

    fn hide_mode(&mut self, queue_id: i64, cx: &mut Context<Self>) {
        if self.hidden.insert(queue_id) {
            if self.selected_mode == Some(queue_id) {
                self.selected_mode = None;
            }
            save_hidden(&self.hidden);
            cx.notify();
        }
    }

    fn unhide_mode(&mut self, queue_id: i64, cx: &mut Context<Self>) {
        if self.hidden.remove(&queue_id) {
            if self.hidden.is_empty() {
                self.show_hidden = false;
            }
            save_hidden(&self.hidden);
            cx.notify();
        }
    }

    fn restore_all_modes(&mut self, cx: &mut Context<Self>) {
        self.hidden.clear();
        self.show_hidden = false;
        save_hidden(&self.hidden);
        cx.notify();
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }

    /// 自动接受和自动再来一局开关组。
    fn toggles(&self) -> Div {
        row().flex_none().gap(px(14.)).children(Switch::ALL.into_iter().zip(self.switches).map(|(which, on)| {
            let insight = self.insight.clone();
            hex_switch(
                which.label(),
                which.label(),
                on,
                Box::new(move |_, _, cx| insight.update(cx, |i, cx| i.toggle(which, cx))),
            )
        }))
    }

    /// 左侧分域模式目录：未进房间时选中预览（再点建房），已在房间内时 1 次点击直接切换模式。
    #[allow(clippy::too_many_arguments)]
    fn mode_rail(
        &self,
        width: Pixels,
        queues: &[&Queue],
        active_queue: Option<i64>,
        active_custom: Option<&'static str>,
        in_party: bool,
        disabled: bool,
        cx: &Context<Self>,
    ) -> Div {
        let model = &self.store.read(cx).model;
        let can_hide = !in_party && queues.len() > 1;
        let open = |intent: Intent| (!disabled).then(|| self.act(intent));
        let sections: Vec<(Realm, Vec<&Queue>)> = [Realm::Rift, Realm::Aram, Realm::Tft, Realm::Other]
            .into_iter()
            .filter_map(|realm| {
                let list: Vec<&Queue> = queues.iter().copied().filter(|q| Realm::of(q) == realm).collect();
                (!list.is_empty()).then_some((realm, list))
            })
            .collect();
        let px_pad = if in_party { px(10.) } else { px(14.) };
        let practice_on = active_custom == Some("practice");
        col()
            .w(width)
            .h_full()
            .flex_none()
            .bg(linear_gradient(180., linear_color_stop(ink1(), 0.), linear_color_stop(rgb(0x070b12), 1.)))
            .border_r_1()
            .border_color(brass_line())
            .when(in_party, |d| {
                d.child(
                    row()
                        .flex_none()
                        .h(px(34.))
                        .px(px(12.))
                        .border_b_1()
                        .border_color(soft_line())
                        .child(diamond(px(4.), alpha(gold(), 0.85)))
                        .child(bold("模式切换", px(11.5)).pl(px(6.)).text_color(fog()).flex_1())
                        .child(named(
                            row()
                                .id("rail-collapse")
                                .size(px(22.))
                                .justify_center()
                                .rounded(RADIUS_S)
                                .cursor_pointer()
                                .hover(|s| s.bg(alpha(ink3(), 0.8)))
                                .child(icon(Icon::Before, px(12.), mist()))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.rail_collapsed = true;
                                    cx.notify();
                                })),
                            "收起模式",
                        )),
                )
            })
            .child(
                col()
                    .id(if in_party { "party-mode-rail" } else { "mode-rail-list" })
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px_pad)
                    .pt(px(10.))
                    .pb(px(8.))
                    .when(disabled, |d| d.opacity(0.5))
                    .children(sections.into_iter().enumerate().map(|(si, (realm, list))| {
                        let is_tft = realm == Realm::Tft;
                        let head_color = if is_tft { gold() } else { fog() };
                        col()
                            .when(si > 0, |d| {
                                d.child(div().h(px(1.)).mx(px(6.)).my(px(7.)).bg(if is_tft {
                                    linear_gradient(
                                        90.,
                                        linear_color_stop(brass_line_mid(), 0.),
                                        linear_color_stop(alpha(gold(), 0.), 1.),
                                    )
                                } else {
                                    linear_gradient(
                                        90.,
                                        linear_color_stop(alpha(snow_hi(), 0.), 0.),
                                        linear_color_stop(soft_line(), 0.5),
                                    )
                                }))
                            })
                            .child(
                                row()
                                    .h(px(22.))
                                    .px(px(8.))
                                    .mb(px(3.))
                                    .gap(px(6.))
                                    .child(diamond(px(5.), alpha(if is_tft { gold_hi() } else { gold_soft() }, 0.9)))
                                    .child(bold(realm.label(), px(11.)).text_color(head_color))
                                    .child(div().flex_1().h(px(1.)).bg(linear_gradient(
                                        90.,
                                        linear_color_stop(brass_line(), 0.),
                                        linear_color_stop(alpha(gold(), 0.), 1.),
                                    ))),
                            )
                            .children(list.into_iter().map(|q| {
                                let id = q.id;
                                let picked = active_queue == Some(id);
                                let kind = queue_rank_type(q);
                                let rank = (!kind.is_empty())
                                    .then(|| model.ranked.queues.iter().find(|r| r.queue_type == kind))
                                    .flatten()
                                    .filter(|r| !matches!(r.tier.as_str(), "" | "NONE"));
                                let hide_btn = can_hide.then(|| {
                                    let click = cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                                        cx.stop_propagation();
                                        crate::sound::play(crate::sound::Sound::Click);
                                        this.hide_mode(id, cx);
                                    });
                                    let btn = row()
                                        .id(("hide-mode", id as u64))
                                        .size(px(20.))
                                        .justify_center()
                                        .rounded(RADIUS_S)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(alpha(snow_hi(), 0.08)))
                                        .child(icon(Icon::Hide, px(11.), mist()))
                                        .on_click(click);
                                    div().invisible().group_hover("mode-row", |s| s.visible()).child(named(btn, "隐藏模式"))
                                });
                                let clickable = !disabled && (!in_party || !picked);
                                row()
                                    .id((if in_party { "party-mode" } else { "mode-item" }, id as u64))
                                    .group("mode-row")
                                    .relative()
                                    .h(if in_party { px(34.) } else { px(38.) })
                                    .pl(px(10.))
                                    .pr(px(8.))
                                    .mb(px(2.))
                                    .gap(px(6.))
                                    .rounded(RADIUS_S)
                                    .border_1()
                                    .when(clickable, |d| d.cursor_pointer())
                                    .map(|d| {
                                        if picked {
                                            d.bg(linear_gradient(
                                                90.,
                                                linear_color_stop(alpha(gold(), 0.17), 0.),
                                                linear_color_stop(alpha(gold(), 0.04), 1.),
                                            ))
                                            .border_color(brass_line_mid())
                                        } else {
                                            d.border_color(alpha(gold(), 0.)).when(clickable, |d| {
                                                d.hover(|s| s.bg(alpha(ink3(), 0.68)).border_color(alpha(gold(), 0.14)))
                                            })
                                        }
                                    })
                                    .when(picked, |d| {
                                        d.child(div().absolute().left_0().top(px(5.)).bottom(px(5.)).w(px(2.)).bg(gold_hi()))
                                    })
                                    .child(diamond(px(4.), if picked { alpha(gold_hi(), 1.) } else { alpha(mist(), 0.45) }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(if in_party { px(12.5) } else { px(13.5) })
                                            .font_weight(if picked { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                                            .text_color(if picked { gold_hi() } else { snow() })
                                            .child(title(q)),
                                    )
                                    .children(rank.map(|r| {
                                        let games = r.wins + r.losses;
                                        let wr = (!in_party && games > 0).then(|| format!("{}%", r.wins * 100 / games));
                                        row()
                                            .flex_none()
                                            .gap(px(4.))
                                            .text_size(px(10.5))
                                            .child(div().text_color(tier_color(&r.tier)).child(short_rank(&r.tier, &r.division)))
                                            .children(wr.map(|w| div().text_color(fog()).child(w)))
                                    }))
                                    .children(hide_btn)
                                    .when(clickable, |d| {
                                        d.on_click(cx.listener(move |this, _, _, cx| {
                                            crate::sound::play(crate::sound::Sound::Click);
                                            if in_party || this.selected_mode == Some(id) {
                                                this.selected_mode = Some(id);
                                                this.store.update(cx, |s, cx| s.act(Intent::CreateQueue(id), cx));
                                            } else {
                                                this.selected_mode = Some(id);
                                                cx.notify();
                                            }
                                        }))
                                    })
                            }))
                    })),
            )
            // 底部快捷区：训练模式 + 自定义三段条
            .child(
                col()
                    .flex_none()
                    .px(px_pad)
                    .pt(px(10.))
                    .pb(px(12.))
                    .gap(px(7.))
                    .bg(alpha(ink0(), 0.72))
                    .border_t_1()
                    .border_color(brass_line())
                    .when(disabled, |d| d.opacity(0.5))
                    .child(
                        hex_outline(
                            if in_party { "party-practice" } else { "practice" },
                            "训练模式",
                            (!practice_on).then(|| open(Intent::CreatePractice)).flatten(),
                        )
                        .w_full()
                        .h(px(30.))
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(alpha(gold(), if practice_on { 0.24 } else { 0.12 }), 0.),
                            linear_color_stop(alpha(gold(), if practice_on { 0.10 } else { 0.05 }), 1.),
                        ))
                        .when(practice_on, |d| d.border_color(gold_hi()))
                        .text_color(gold_hi()),
                    )
                    .child(
                        row().gap(px(6.)).child(note("自定义").text_color(mist()).w(px(36.)).flex_none()).child(
                            row()
                                .flex_1()
                                .h(px(26.))
                                .rounded(RADIUS_S)
                                .bg(alpha(ink2(), 0.78))
                                .border_1()
                                .border_color(soft_line())
                                .overflow_hidden()
                                .child(custom_seg(
                                    if in_party { "party-draft" } else { "draft" },
                                    "征召",
                                    active_custom == Some("draft"),
                                    open(Intent::CreateCustom { draft: true }),
                                ))
                                .child(div().w(px(1.)).h_full().bg(soft_line()))
                                .child(custom_seg(
                                    if in_party { "party-blind" } else { "blind" },
                                    "盲选",
                                    active_custom == Some("blind"),
                                    open(Intent::CreateCustom { draft: false }),
                                ))
                                .child(div().w(px(1.)).h_full().bg(soft_line()))
                                .child(custom_seg(
                                    if in_party { "party-custom-aram" } else { "custom-aram" },
                                    "大乱斗",
                                    active_custom == Some("custom-aram"),
                                    open(Intent::CreateCustomAram),
                                )),
                        ),
                    ),
            )
    }

    fn visible_queues<'a>(&self, model: &'a flow::Model) -> (Vec<&'a Queue>, Vec<&'a Queue>) {
        let mut all_queues: Vec<_> = model.queues.iter().filter(|q| flow::room::is_lobby_selectable_queue(q)).collect();
        all_queues.sort_by_key(|q| {
            (
                FAVOURITES.iter().position(|&f| f == q.id).unwrap_or(99),
                !q.is_ranked,
                std::cmp::Reverse(q.game_select_priority),
                q.id,
            )
        });
        let hidden_queues: Vec<_> = all_queues.iter().copied().filter(|q| self.hidden.contains(&q.id)).collect();
        let queues: Vec<_> = all_queues.iter().copied().filter(|q| !self.hidden.contains(&q.id)).collect();
        (queues, hidden_queues)
    }

    fn modes(&self, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let (queues, hidden_queues) = self.visible_queues(model);
        let open = |intent: Intent| Some(self.act(intent));

        if queues.is_empty() {
            let restore = (!hidden_queues.is_empty()).then(|| {
                hex_cta("restore-empty", "恢复全部模式", Some(Box::new(cx.listener(|this, _, _, cx| this.restore_all_modes(cx)))))
            });
            return col()
                .size_full()
                .bg(ink0())
                .justify_center()
                .items_center()
                .gap(px(16.))
                .child(bold(
                    if model.queues.is_empty() {
                        "正在读取模式…"
                    } else if !hidden_queues.is_empty() {
                        "模式已全部隐藏"
                    } else {
                        "现在没有开放的模式"
                    },
                    px(20.),
                ))
                .children(restore)
                .into_any_element();
        }

        let active = self.selected_mode.and_then(|id| queues.iter().copied().find(|q| q.id == id)).unwrap_or(queues[0]);
        let rail = self.mode_rail(px(276.), &queues, Some(active.id), None, false, false, cx);

        // 右侧高清原画舞台：优先展示玩家主页皮肤原画或清晰模式主图，避免黑糊的 parties-background 剪影发闷
        let art_paths = art::mode(active.id, &active.game_mode, active.map_id);
        let profile_splash = art::splash(model, model.backdrop);
        let active_realm = Realm::of(active);
        let mut stage_paths: Vec<String> = Vec::with_capacity(3);
        if active_realm == Realm::Rift {
            if !profile_splash.is_empty() {
                stage_paths.push(profile_splash);
            }
            stage_paths.push(art_paths[0].clone());
            if art_paths[1] != art_paths[0] {
                stage_paths.push(art_paths[1].clone());
            }
        } else {
            if art_paths[0] != art_paths[1] {
                stage_paths.push(art_paths[0].clone());
            }
            if !profile_splash.is_empty() {
                stage_paths.push(profile_splash);
            }
            stage_paths.push(art_paths[1].clone());
        }
        let stage_look = store.poster(&stage_paths);
        let active_kind = queue_rank_type(active);
        let active_rank = (!active_kind.is_empty())
            .then(|| model.ranked.queues.iter().find(|r| r.queue_type == active_kind))
            .flatten()
            .filter(|r| !matches!(r.tier.as_str(), "" | "NONE"));

        let stats_bar = active_rank.map(|r| {
            let games = r.wins + r.losses;
            let wr = if games > 0 { r.wins * 100 / games } else { 0 };
            let sep = || {
                div().w(px(1.)).h(px(32.)).mt(px(4.)).bg(linear_gradient(
                    180.,
                    linear_color_stop(alpha(gold(), 0.), 0.),
                    linear_color_stop(brass_line_mid(), 0.5),
                ))
            };
            row()
                .items_start()
                .gap(px(28.))
                .child(
                    col()
                        .gap(px(4.))
                        .child(note("段位").text_color(mist()))
                        .child(bold(text::rank(&r.tier, &r.division), px(20.)).text_color(tier_color(&r.tier))),
                )
                .child(sep())
                .child(
                    col()
                        .gap(px(4.))
                        .child(note("胜点").text_color(mist()))
                        .child(bold(format!("{} 胜点", r.league_points), px(20.)).text_color(snow_hi())),
                )
                .when(games > 0, |d| {
                    d.child(sep())
                        .child(
                            col()
                                .gap(px(4.))
                                .child(note("胜率").text_color(mist()))
                                .child(bold(format!("{wr}%"), px(20.)).text_color(snow_hi()))
                                .child(div().w(px(68.)).child(hex_meter(wr as f32 / 100.))),
                        )
                        .child(sep())
                        .child(
                            col()
                                .gap(px(4.))
                                .child(note("战绩").text_color(mist()))
                                .child(bold(format!("{} 胜 {} 负", r.wins, r.losses), px(17.)).text_color(snow())),
                        )
                })
        });

        let stage = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .overflow_hidden()
            .bg(linear_gradient(180., linear_color_stop(ink2(), 0.), linear_color_stop(ink0(), 1.)))
            .when_some(if let Look::Ready(i) = stage_look { Some(i) } else { None }, |d, i| d.child(cover(i)))
            // 上部 60% 保持原画清透鲜明（仅左缘极轻暗角），只在底部标题与段位栏区域做柔和渐变托底
            .child(div().absolute().inset_0().bg(linear_gradient(
                90.,
                linear_color_stop(alpha(ink0(), 0.24), 0.),
                linear_color_stop(alpha(ink0(), 0.0), 0.36),
            )))
            .child(div().absolute().left_0().right_0().bottom_0().h(relative(0.46)).bg(linear_gradient(
                180.,
                linear_color_stop(alpha(ink0(), 0.0), 0.),
                linear_color_stop(alpha(ink0(), 0.94), 1.),
            )))
            // 顶部左右两枚克制构图角标
            .child(
                div()
                    .absolute()
                    .top(px(20.))
                    .left(px(24.))
                    .w(px(14.))
                    .h(px(14.))
                    .border_t_1()
                    .border_l_1()
                    .border_color(brass_line_mid()),
            )
            .child(
                div()
                    .absolute()
                    .top(px(20.))
                    .right(px(24.))
                    .w(px(14.))
                    .h(px(14.))
                    .border_t_1()
                    .border_r_1()
                    .border_color(brass_line_mid()),
            )
            .child(
                col()
                    .relative()
                    .flex_1()
                    .justify_end()
                    .px(px(40.))
                    .pb(px(28.))
                    .gap(px(18.))
                    .child(
                        row()
                            .items_end()
                            .gap(px(22.))
                            .when(!active_kind.is_empty(), |d| {
                                d.child(crest(store, active_rank.map_or("", |r| r.tier.as_str()), px(84.)))
                            })
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(6.))
                                    .child(
                                        row()
                                            .gap(px(8.))
                                            .child(diamond(px(5.), alpha(gold(), 0.95)))
                                            .child(bold(active_realm.kicker(active), px(11.5)).text_color(gold())),
                                    )
                                    .child(bold(title(active), px(44.)).text_color(snow_hi()).truncate()),
                            ),
                    )
                    .when(stats_bar.is_some(), |d| d.child(brass_rule()))
                    .children(stats_bar)
                    .when(self.show_hidden && !hidden_queues.is_empty(), |d| {
                        d.child(
                            row()
                                .flex_none()
                                .flex_wrap()
                                .px(px(14.))
                                .py(px(10.))
                                .gap(px(8.))
                                .rounded(RADIUS)
                                .bg(alpha(ink1(), 0.92))
                                .border_1()
                                .border_color(brass_line())
                                .child(note("已隐藏").pr(px(4.)))
                                .children(hidden_queues.iter().map(|q| {
                                    let id = q.id;
                                    hex_outline(
                                        ("unhide", id as u64),
                                        format!("+ {}", title(q)),
                                        Some(Box::new(cx.listener(move |this, _, _, cx| this.unhide_mode(id, cx)))),
                                    )
                                    .h(px(28.))
                                    .px(px(10.))
                                }))
                                .child(div().flex_1())
                                .child(
                                    button(
                                        "unhide-all",
                                        "全部显示",
                                        Tone::Quiet,
                                        Some(Box::new(cx.listener(|this, _, _, cx| this.restore_all_modes(cx)))),
                                    )
                                    .h(px(28.)),
                                ),
                        )
                    }),
            )
            // 底部 76px 精工命令坞
            .child(
                row()
                    .flex_none()
                    .h(px(76.))
                    .px(px(32.))
                    .gap(px(16.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(alpha(ink2(), 0.94), 0.),
                        linear_color_stop(alpha(ink0(), 0.98), 1.),
                    ))
                    .border_t_1()
                    .border_color(brass_line())
                    .child(self.toggles())
                    .when(!hidden_queues.is_empty(), |d| {
                        let label = format!("已隐藏 {}", hidden_queues.len());
                        let click = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                            this.show_hidden = !this.show_hidden;
                            cx.notify();
                        });
                        d.child(hex_pill("toggle-hidden", label, self.show_hidden, Box::new(click)))
                    })
                    .child(div().flex_1())
                    .child(hex_cta("create-room", "创建房间", open(Intent::CreateQueue(active.id)))),
            );

        div().id("modes").flex().size_full().child(rail).child(stage).into_any_element()
    }

    fn member(&self, lobby: &Lobby, m: &LobbyMember, entering: bool, max: usize, cx: &Context<Self>) -> Stateful<Div> {
        let store = self.store.read(cx);
        let model = &store.model;
        let config = &lobby.game_config;
        let me = m.summoner_id == lobby.local_member.summoner_id && !m.is_bot;
        let known = model.summoners.get(&m.summoner_id);
        let name = match known.map(|s| s.name()).filter(|n| !n.is_empty()) {
            Some(n) => n.to_string(),
            None if m.is_bot => "电脑".into(),
            None => m.summoner_name.clone(),
        };
        let places = [&m.first_position_preference, &m.second_position_preference]
            .into_iter()
            .filter(|p| !text::position(p).is_empty())
            .cloned()
            .collect::<Vec<_>>();
        let id = m.summoner_id;
        let kick = lobby.local_member.is_leader && !me && !m.is_bot;
        let promote = kick && id > 0;
        let remove_bot = lobby.local_member.is_leader && m.is_bot && !m.summoner_internal_name.is_empty();
        let bot_name = m.summoner_internal_name.clone();
        let label = if m.is_bot {
            match model.champion_name(m.bot_champion_id) {
                "" => name.clone(),
                c => format!("{c} · 电脑"),
            }
        } else {
            name.clone()
        };
        let compact = max >= 4;
        let av_size = if compact {
            px(62.)
        } else if max == 3 {
            px(76.)
        } else {
            px(86.)
        };
        let avatar = if m.is_bot && m.bot_champion_id > 0 {
            face(store, m.bot_champion_id, av_size, av_size * 0.5)
        } else {
            pic(store.profile_icon(m.summoner_icon_id), &label, av_size, av_size * 0.5)
        };
        let kind = text::rank_queue(config.queue_id);
        let my_rank = (me && !kind.is_empty())
            .then(|| model.ranked.queues.iter().find(|r| r.queue_type == kind))
            .flatten()
            .filter(|r| !matches!(r.tier.as_str(), "" | "NONE"));
        let tft = flow::room::is_tft_config(config);
        let tft_comp = (me && tft).then(|| model.tft.equipped(TftSlot::Companion)).flatten();
        let accent = if me { gold_hi() } else { ally() };

        seat_box(max)
            .id(("member", if m.is_bot { m.bot_champion_id as u64 + 10_000 } else { id as u64 }))
            .group("member")
            .bg(linear_gradient(180., linear_color_stop(alpha(ink2(), 0.93), 0.), linear_color_stop(alpha(ink1(), 0.98), 1.)))
            .border_1()
            .border_color(if me { brass_line_hi() } else { alpha(ally(), 0.42) })
            .shadow_lg()
            .overflow_hidden()
            .py(px(if compact { 18. } else { 24. }))
            .px(px(if compact { 12. } else { 18. }))
            .child(double_bezel())
            .child(top_gold_trim(px(18.)))
            .child(div().absolute().bottom_0().left(px(24.)).right(px(24.)).h(px(2.)).bg(linear_gradient(
                90.,
                linear_color_stop(alpha(accent, 0.), 0.),
                linear_color_stop(alpha(accent, 0.8), 0.5),
            )))
            // 顶部身份标
            .child(
                row().gap(px(5.)).mb(px(if compact { 12. } else { 16. })).child(diamond(px(4.), alpha(accent, 0.9))).child(
                    bold(
                        if m.is_bot {
                            "电脑"
                        } else if m.is_leader {
                            "房主"
                        } else {
                            "队员"
                        },
                        px(11.),
                    )
                    .text_color(if m.is_leader { gold_hi() } else { fog() }),
                ),
            )
            // 双环头像与等级标
            .child(
                div()
                    .relative()
                    .p(px(4.))
                    .rounded_full()
                    .border_1()
                    .border_color(alpha(accent, 0.34))
                    .mb(px(if compact { 12. } else { 16. }))
                    .child(div().p(px(3.)).rounded_full().border_1().border_color(accent).bg(ink0()).child(avatar))
                    .when(!m.is_bot, |d| {
                        d.child(
                            div().absolute().left_0().right_0().bottom(px(-8.)).flex().justify_center().child(
                                div()
                                    .px(px(8.))
                                    .py(px(1.))
                                    .rounded(RADIUS_S)
                                    .bg(ink1())
                                    .border_1()
                                    .border_color(alpha(accent, 0.65))
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(gold_hi())
                                    .child(format!("{}", m.summoner_level)),
                            ),
                        )
                    }),
            )
            // 召唤师名
            .child(bold(label, px(if compact { 15. } else { 18. })).w_full().text_center().truncate().text_color(snow_hi()))
            // 段位或副标
            .child(row().mt(px(4.)).gap(px(5.)).justify_center().map(|d| match my_rank {
                Some(r) => d.child(crest(store, &r.tier, px(14.))).child(
                    note(format!("{} · {}", text::rank(&r.tier, &r.division), r.league_points)).text_color(tier_color(&r.tier)),
                ),
                None if m.is_bot => d.child(note("中等")),
                None => d.child(note(format!("{} 级", m.summoner_level))),
            }))
            .child(div().flex_1())
            // 分隔线
            .child(div().w(relative(0.68)).h(px(1.)).mb(px(12.)).bg(linear_gradient(
                90.,
                linear_color_stop(alpha(gold(), 0.), 0.),
                linear_color_stop(brass_line_mid(), 0.5),
            )))
            // 底部：分路芯片 或 云顶小小英雄芯片
            .when(config.show_position_selector, |d| {
                d.child(
                    row()
                        .h(px(30.))
                        .px(px(12.))
                        .gap(px(10.))
                        .rounded(RADIUS_S)
                        .bg(alpha(ink0(), 0.72))
                        .border_1()
                        .border_color(brass_line())
                        .map(|d| match places.is_empty() {
                            true if entering => d,
                            true => d.child(note("未选位置").text_color(warn())),
                            false => d.children(places.iter().enumerate().map(|(pi, p)| {
                                row()
                                    .gap(px(5.))
                                    .when(pi > 0, |d| d.pl(px(8.)).border_l_1().border_color(brass_line()))
                                    .child(lane(p, px(15.), if pi == 0 && me { gold_hi() } else { snow() }))
                                    .when(!compact, |d| {
                                        d.child(note(text::position(p)).text_color(if pi == 0 && me {
                                            gold_hi()
                                        } else {
                                            snow()
                                        }))
                                    })
                            })),
                        }),
                )
            })
            .when_some(tft_comp, |d, c| {
                let comp_name = if c.name.is_empty() { "默认" } else { c.name.as_str() };
                d.child(
                    row()
                        .h(px(30.))
                        .px(px(10.))
                        .gap(px(7.))
                        .rounded(RADIUS_S)
                        .bg(alpha(ink0(), 0.72))
                        .border_1()
                        .border_color(brass_line())
                        .child(pic(store.thumb(&c.loadouts_icon), comp_name, px(20.), RADIUS_S))
                        .child(note(comp_name.to_string()).text_color(gold_hi()).truncate())
                        .when(c.level > 0, |d| d.child(note(format!("★{}", c.level)).text_color(gold()))),
                )
            })
            .when(kick, |d| {
                let busy_promote = model.ops.busy(OpKey::Promote(id));
                d.child(
                    row()
                        .absolute()
                        .top(px(8.))
                        .right(px(8.))
                        .gap(px(4.))
                        .invisible()
                        .group_hover("member", |s| s.visible())
                        .when(promote, |r| {
                            r.child(
                                hex_outline(
                                    ("promote", id as u64),
                                    "转房主",
                                    (!busy_promote).then(|| self.act(Intent::Promote(id))),
                                )
                                .h(px(24.))
                                .px(px(8.))
                                .text_size(px(11.))
                                .text_color(gold_hi()),
                            )
                        })
                        .child(
                            hex_outline(("kick", id as u64), "移出", Some(self.act(Intent::Kick(id))))
                                .h(px(24.))
                                .px(px(8.))
                                .text_size(px(11.)),
                        ),
                )
            })
            .when(remove_bot, |d| {
                d.child(
                    div().absolute().top(px(8.)).right(px(8.)).invisible().group_hover("member", |s| s.visible()).child(
                        hex_outline(
                            SharedString::from(format!("rm-bot-{bot_name}")),
                            "移除",
                            Some(self.act(Intent::RemoveBot(bot_name))),
                        )
                        .h(px(24.))
                        .px(px(8.))
                        .text_size(px(11.)),
                    ),
                )
            })
    }

    /// 紧凑图标式首选 / 次选分路选择器（替代两排网页表单）。
    fn positions(&self, lobby: &Lobby, locked: bool) -> impl IntoElement {
        let me = &lobby.local_member;
        let (first, second) = (me.first_position_preference.clone(), me.second_position_preference.clone());
        let group = |label: &'static str, slot: usize| {
            let (first, second) = (first.clone(), second.clone());
            row().gap(px(8.)).child(note(label).text_color(fog())).child(
                row()
                    .p(px(2.))
                    .gap(px(2.))
                    .rounded(RADIUS_S)
                    .bg(alpha(ink0(), 0.88))
                    .border_1()
                    .border_color(brass_line())
                    .children(POSITIONS.map(|p| {
                        let on = if slot == 0 { p == first } else { p == second };
                        let (a, b) = match slot {
                            0 if p == second => (p.to_string(), first.clone()),
                            0 => (p.to_string(), second.clone()),
                            _ if p == first => (second.clone(), p.to_string()),
                            _ => (first.clone(), p.to_string()),
                        };
                        let btn = row()
                            .id((label, POSITIONS.iter().position(|x| *x == p).unwrap_or(0)))
                            .size(px(32.))
                            .justify_center()
                            .rounded(RADIUS_S)
                            .border_1()
                            .border_color(if on { brass_line_mid() } else { alpha(gold(), 0.) })
                            .bg(if on { alpha(gold(), 0.2) } else { alpha(ink0(), 0.) })
                            .child(lane(p, px(16.), if on { gold_hi() } else { fog() }))
                            .when(!locked, |d| {
                                d.cursor_pointer()
                                    .when(!on, |d| d.hover(|s| s.bg(alpha(snow_hi(), 0.06))))
                                    .on_click(self.act(Intent::Positions(a, b)))
                            });
                        named(btn, text::position(p))
                    })),
            )
        };
        row()
            .flex_none()
            .gap(px(18.))
            .when(locked, |d| d.opacity(0.5))
            .child(group("首选", 0))
            .child(group("次选", 1).when(first == "FILL", |d| d.opacity(0.35)))
    }

    fn tft_slots(&self, store: &Store, cx: &Context<Self>) -> impl IntoElement {
        let tft = &store.model.tft;
        row().flex_none().gap(px(8.)).children(TftSlot::ALL.map(|slot| {
            let open = self.tft_picker == Some(slot);
            let item = tft.equipped(slot);
            let name = item.map(|c| c.name.as_str()).filter(|n| !n.is_empty()).unwrap_or("默认");
            let stars = item.map(|c| c.level).filter(|&l| l > 0);
            let icon_look = item.map_or(Look::Missing, |c| store.thumb(&c.loadouts_icon));
            row()
                .id(("tft-slot", slot.index()))
                .w(px(148.))
                .h(px(50.))
                .px(px(8.))
                .gap(px(8.))
                .rounded(RADIUS_S)
                .cursor_pointer()
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(alpha(if open { ink3() } else { ink2() }, 0.92), 0.),
                    linear_color_stop(alpha(ink1(), 0.96), 1.),
                ))
                .border_1()
                .border_color(if open { brass_line_hi() } else { brass_line() })
                .hover(|s| s.bg(ink3()).border_color(gold_hi()))
                .child(div().p(px(1.)).rounded(RADIUS_S).border_1().border_color(alpha(gold(), 0.35)).child(pic(
                    icon_look,
                    name,
                    px(32.),
                    px(1.),
                )))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(
                            row()
                                .gap(px(5.))
                                .child(note(slot.label()).text_size(px(10.5)))
                                .children(stars.map(|l| div().text_size(px(10.5)).text_color(gold_hi()).child(format!("★{l}")))),
                        )
                        .child(bold(name.to_string(), px(12.5)).truncate().text_color(snow_hi())),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    crate::sound::play(crate::sound::Sound::Click);
                    this.tft_picker = if this.tft_picker == Some(slot) { None } else { Some(slot) };
                    cx.notify();
                }))
        }))
    }

    fn tft_drawer(&self, store: &Store, slot: TftSlot, cx: &Context<Self>) -> impl IntoElement {
        let tft = &store.model.tft;
        let items = tft.owned_items(slot);
        let selected = tft.selected(slot);
        let busy = store.model.ops.busy(OpKey::TftCosmetic(slot));
        let loading = tft.loading(slot);
        col()
            .id("tft-drawer")
            .occlude()
            .absolute()
            .left(EDGE)
            .right(EDGE)
            .bottom(px(88.))
            .max_h(px(320.))
            .p(px(16.))
            .gap(px(12.))
            .rounded(RADIUS)
            .bg(alpha(ink1(), 0.96))
            .border_1()
            .border_color(brass_line_mid())
            .shadow_lg()
            .child(top_gold_trim(px(24.)))
            .child(
                row()
                    .flex_none()
                    .gap(px(6.))
                    .children(TftSlot::ALL.map(|which| {
                        let click = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                            crate::sound::play(crate::sound::Sound::Click);
                            this.tft_picker = Some(which);
                            cx.notify();
                        });
                        hex_pill(("tft-tab", which.index()), which.label(), which == slot, Box::new(click)).h(px(30.))
                    }))
                    .child(note(format!("{}", items.len())).pl(px(4.)))
                    .child(div().flex_1())
                    .child(
                        hex_outline(
                            "tft-close",
                            "×",
                            Some(Box::new(cx.listener(|this, _, _, cx| {
                                this.tft_picker = None;
                                cx.notify();
                            }))),
                        )
                        .h(px(28.))
                        .px(px(10.)),
                    ),
            )
            .child(div().id("tft-grid").flex_1().min_h(px(110.)).overflow_y_scroll().child(if items.is_empty() {
                row().h(px(110.)).justify_center().child(note(if loading { "正在读取…" } else { "暂无装扮" }))
            } else {
                row().flex_wrap().items_start().gap(px(10.)).children(items.into_iter().map(|item| {
                    let id = item.item_id;
                    let on = selected == Some(id);
                    let clickable = !on && !busy;
                    let image = match store.thumb(&item.loadouts_icon) {
                        Look::Ready(i) => Some(i),
                        _ => None,
                    };
                    col()
                        .id(("tft-item", id as u64))
                        .w(px(132.))
                        .p(px(6.))
                        .gap(px(6.))
                        .rounded(RADIUS_S)
                        .bg(if on { ink3() } else { ink2() })
                        .border_1()
                        .border_color(if on { gold_hi().into() } else { soft_line() })
                        .when(clickable, |d| {
                            d.cursor_pointer()
                                .hover(|s| s.bg(ink3()).border_color(brass_line_mid()))
                                .on_click(self.act(Intent::EquipTft { slot, item_id: id }))
                        })
                        .child(
                            div()
                                .relative()
                                .w_full()
                                .h(px(72.))
                                .rounded(RADIUS_S)
                                .bg(ink1())
                                .overflow_hidden()
                                .when(image.is_none(), |d| {
                                    d.flex().items_center().justify_center().child(stone(&item.name, px(34.), fog()))
                                })
                                .children(image.map(|i| cover(i).rounded(RADIUS_S)))
                                .when(item.level > 0, |d| {
                                    d.child(
                                        div()
                                            .absolute()
                                            .right(px(5.))
                                            .bottom(px(5.))
                                            .px(px(5.))
                                            .py(px(1.))
                                            .rounded(RADIUS_S)
                                            .bg(alpha(ink0(), 0.85))
                                            .text_size(px(11.))
                                            .text_color(gold_hi())
                                            .child(format!("★{}", item.level)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(if on { gold_hi() } else { snow() })
                                .child(item.name.clone()),
                        )
                }))
            }))
    }

    fn party(&self, lobby: &Lobby, entering: bool, cx: &Context<Self>) -> AnyElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let config = &lobby.game_config;
        let searching = model.phase == Phase::Matchmaking;
        let punished = model.penalty(store.now()).filter(|p| p.1 > 0).is_some();
        let queue = model.queues.iter().find(|q| q.id == config.queue_id);
        let name = match () {
            _ if config.game_mode == "PRACTICETOOL" => "训练模式".to_string(),
            _ if config.is_custom && config.game_mode == "ARAM" => "自定义大乱斗".to_string(),
            _ if config.is_custom => "自定义房间".to_string(),
            _ => queue.map_or(text::queue(config.queue_id).to_string(), title),
        };
        let members: Vec<&LobbyMember> = if config.is_custom {
            config.custom_team100.iter().chain(&config.custom_team200).collect()
        } else {
            lobby.members.iter().collect()
        };
        let max = if config.is_custom { 5 } else { config.max_lobby_size.clamp(1, 8) as usize };
        let waiting: Vec<String> = lobby
            .invitations
            .iter()
            .filter(|i| i.state == "Pending")
            .map(|i| {
                model
                    .friends
                    .iter()
                    .find(|f| f.summoner_id == i.to_summoner_id)
                    .map_or(i.to_summoner_name.clone(), |f| f.display_name().to_string())
            })
            .collect();
        let blocked = lobby.restrictions.first().map(|r| text::restriction(&r.restriction_code));
        let leader = lobby.local_member.is_leader;
        let kind = text::rank_queue(config.queue_id);
        let rank = model.ranked.queues.iter().find(|r| r.queue_type == kind);

        let start = {
            let ready = !entering
                && leader
                && !punished
                && !model.ops.busy(OpKey::StartSearch)
                && (config.is_custom || lobby.can_start_activity);
            let intent = if config.is_custom { Intent::StartCustom } else { Intent::StartSearch };
            let label = match () {
                _ if entering => "正在进入…",
                _ if !leader => "等待房主",
                _ if config.game_mode == "PRACTICETOOL" => "开始训练",
                _ if config.is_custom => "进入选人",
                _ => "开始匹配",
            };
            hex_cta("start", label, ready.then(|| self.act(intent)))
        };
        let tft = flow::room::is_tft_config(config);
        let drawer = self.tft_picker.filter(|_| tft && !searching && !entering);

        let deck = row()
            .relative()
            .flex_none()
            .h(px(76.))
            .px(px(20.))
            .gap(px(14.))
            .bg(linear_gradient(180., linear_color_stop(alpha(ink2(), 0.94), 0.), linear_color_stop(alpha(ink0(), 0.98), 1.)))
            .border_t_1()
            .border_color(brass_line())
            .when(entering, |d| d.child(glide()))
            .map(|d| {
                if searching {
                    let estimate = model.search.as_ref().map_or(0, |s| s.estimated_queue_time as u64);
                    d.child(self.timer.clone())
                        .child(
                            col()
                                .flex_1()
                                .gap(px(2.))
                                .child(bold("正在匹配", px(16.)).text_color(snow_hi()))
                                .child(note(format!("预计 {}", text::clock(estimate)))),
                        )
                        .child(
                            hex_outline(
                                "cancel",
                                "取消匹配",
                                (!model.ops.busy(OpKey::CancelSearch)).then(|| self.act(Intent::CancelSearch)),
                            )
                            .h(px(44.))
                            .min_w(px(168.))
                            .text_size(px(14.5)),
                        )
                } else {
                    d.when(config.show_position_selector, |d| d.child(self.positions(lobby, searching || entering)))
                        .when(tft && !entering, |d| d.child(self.tft_slots(store, cx)))
                        .when(config.is_custom && !entering, |d| {
                            let used: Vec<i64> = members.iter().map(|m| m.bot_champion_id).collect();
                            let next_bot = BOT_CHAMPIONS.iter().copied().find(|c| !used.contains(c)).unwrap_or(1);
                            let busy_bot = model.ops.busy(OpKey::AddBot);
                            let busy_swap = model.ops.busy(OpKey::SwitchTeams);
                            let team1_full = config.custom_team100.len() >= 5;
                            let team2_full = config.custom_team200.len() >= 5;
                            d.child(
                                row()
                                    .gap(px(8.))
                                    .child(hex_outline(
                                        "switch-teams",
                                        "换边",
                                        (!busy_swap).then(|| self.act(Intent::SwitchTeams)),
                                    ))
                                    .when(leader, |d| {
                                        d.child(hex_outline(
                                            "add-bot-blue",
                                            "+ 蓝队电脑",
                                            (!busy_bot && !team1_full)
                                                .then(|| self.act(Intent::AddBot { team: 100, champion: next_bot })),
                                        ))
                                        .child(hex_outline(
                                            "add-bot-red",
                                            "+ 红队电脑",
                                            (!busy_bot && !team2_full)
                                                .then(|| self.act(Intent::AddBot { team: 200, champion: next_bot })),
                                        ))
                                    }),
                            )
                        })
                        .child(div().flex_1().min_w_0().flex().justify_end().text_right().map(|d| match blocked {
                            _ if punished => d.child(self.penalty.clone()),
                            Some(why) => d.child(note(why).text_color(warn())),
                            None => d,
                        }))
                        .child(start)
                }
            });

        // 组队席位区：居中陈列双层暗金席位卡 + 精密 L 形角标空位卡（消灭虚线上传框）
        let roster: AnyElement = if config.is_custom {
            let team_row = |label: &'static str, tint, list: &[LobbyMember]| {
                col()
                    .flex_1()
                    .min_w_0()
                    .p(px(16.))
                    .gap(px(8.))
                    .rounded(RADIUS)
                    .bg(alpha(ink1(), 0.88))
                    .border_1()
                    .border_color(brass_line())
                    .child(
                        row()
                            .gap(px(8.))
                            .pb(px(6.))
                            .border_b_1()
                            .border_color(soft_line())
                            .child(bold(label, px(14.)).text_color(tint))
                            .child(note(format!("{} / 5", list.len()))),
                    )
                    .child(
                        col()
                            .gap(px(6.))
                            .children(list.iter().enumerate().map(|(i, m)| {
                                let me = m.summoner_id == lobby.local_member.summoner_id && !m.is_bot;
                                let known = model.summoners.get(&m.summoner_id);
                                let who = if m.is_bot {
                                    match model.champion_name(m.bot_champion_id) {
                                        "" => "电脑".into(),
                                        c => format!("{c} · 电脑"),
                                    }
                                } else {
                                    known
                                        .map(|s| s.name().to_string())
                                        .filter(|n| !n.is_empty())
                                        .unwrap_or_else(|| m.summoner_name.clone())
                                };
                                let remove_bot = leader && m.is_bot && !m.summoner_internal_name.is_empty();
                                let bot_key = m.summoner_internal_name.clone();
                                let kick = leader && !me && !m.is_bot;
                                let sid = m.summoner_id;
                                row()
                                    .id((label, i))
                                    .h(px(46.))
                                    .px(px(12.))
                                    .gap(px(10.))
                                    .rounded(RADIUS_S)
                                    .bg(alpha(ink2(), 0.9))
                                    .border_1()
                                    .border_color(if me { brass_line_mid() } else { soft_line() })
                                    .child(if m.is_bot && m.bot_champion_id > 0 {
                                        face(store, m.bot_champion_id, px(30.), RADIUS_S)
                                    } else {
                                        pic(store.profile_icon(m.summoner_icon_id), &who, px(30.), RADIUS_S)
                                    })
                                    .child(
                                        col()
                                            .flex_1()
                                            .min_w_0()
                                            .child(bold(who, px(13.5)).truncate().text_color(if me { gold_hi() } else { snow() }))
                                            .child(note(if m.is_bot {
                                                "中等".into()
                                            } else if m.is_leader {
                                                format!("{} 级 · 房主", m.summoner_level)
                                            } else {
                                                format!("{} 级", m.summoner_level)
                                            })),
                                    )
                                    .when(remove_bot, |d| {
                                        d.child(
                                            hex_outline(
                                                SharedString::from(format!("rm-{label}-{i}")),
                                                "移除",
                                                Some(self.act(Intent::RemoveBot(bot_key))),
                                            )
                                            .h(px(24.))
                                            .px(px(8.))
                                            .text_size(px(11.)),
                                        )
                                    })
                                    .when(kick, |d| {
                                        let busy_promote = model.ops.busy(OpKey::Promote(sid));
                                        d.when(sid > 0, |d| {
                                            d.child(
                                                hex_outline(
                                                    ("promote-c", sid as u64),
                                                    "转房主",
                                                    (!busy_promote).then(|| self.act(Intent::Promote(sid))),
                                                )
                                                .h(px(24.))
                                                .px(px(8.))
                                                .text_size(px(11.))
                                                .text_color(gold_hi()),
                                            )
                                        })
                                        .child(
                                            hex_outline(("kick-c", sid as u64), "移出", Some(self.act(Intent::Kick(sid))))
                                                .h(px(24.))
                                                .px(px(8.))
                                                .text_size(px(11.)),
                                        )
                                    })
                            }))
                            .children((list.len()..5).map(|_| {
                                row()
                                    .h(px(46.))
                                    .px(px(12.))
                                    .rounded(RADIUS_S)
                                    .bg(alpha(ink0(), 0.42))
                                    .border_1()
                                    .border_color(soft_line())
                                    .child(note("空位").text_color(mist()))
                            })),
                    )
            };
            row()
                .flex_1()
                .px(px(20.))
                .gap(px(14.))
                .items_center()
                .child(team_row("蓝队", ally(), &config.custom_team100))
                .child(team_row("红队", foe(), &config.custom_team200))
                .into_any_element()
        } else {
            let show_slots = if tft { max.min(3).max(members.len()) } else { max };
            let gap = if show_slots >= 4 {
                px(10.)
            } else if show_slots == 3 {
                px(14.)
            } else {
                px(20.)
            };
            row()
                .flex_1()
                .w_full()
                .px(if show_slots >= 4 { px(16.) } else { px(24.) })
                .justify_center()
                .items_center()
                .gap(gap)
                .children(
                    members
                        .iter()
                        .take(show_slots)
                        .enumerate()
                        .map(|(i, m)| rise("seat", i, self.member(lobby, m, entering, show_slots, cx))),
                )
                .children((members.len()..show_slots).map(|i| {
                    let store = self.store.clone();
                    let hole = seat_box(show_slots)
                        .id(("empty", i))
                        .cursor_pointer()
                        .justify_center()
                        .gap(px(14.))
                        .bg(alpha(ink1(), 0.56))
                        .border_1()
                        .border_color(alpha(gold(), 0.22))
                        .hover(|s| s.bg(alpha(ink2(), 0.78)).border_color(gold()))
                        .on_click(move |_, _, cx| store.update(cx, |s, cx| s.seek_friend(cx)))
                        .child(corners(px(5.), px(9.), alpha(gold(), 0.45)))
                        .child(empty_diamond_plus(px(46.)))
                        .child(note("邀请好友").text_color(fog()));
                    rise("hole", i, hole)
                }))
                .into_any_element()
        };

        let chat_room = (!entering).then(|| model.lobby_chat_id()).flatten();
        let chat_count = chat_room.and_then(|id| model.messages.get(id)).map_or(0, |list| {
            list.iter().filter(|m| matches!(m.kind.as_str(), "chat" | "groupchat") && !m.body.is_empty()).count()
        });
        let chat_drawer = (self.chat_open && chat_room.is_some()).then(|| {
            col()
                .id("lobby-chat-drawer")
                .occlude()
                .absolute()
                .left(EDGE)
                .bottom(px(88.))
                .w(px(340.))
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
                        .child(bold("队内聊天", px(13.)).text_color(snow_hi()).flex_1())
                        .child(
                            hex_outline(
                                "lobby-chat-close",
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
                .child(div().flex_1().min_h_0().child(self.lobby_chat.clone()))
        });

        // 顶部 64px 单行集成大厅顶栏（1240px 与 1440px 均不折行不拥挤）
        let show_voice = model.voice_available || model.voice_active;
        let mic_muted = model.voice_mic_muted;
        let header = row()
            .flex_none()
            .h(px(64.))
            .px(px(20.))
            .gap(px(10.))
            .bg(alpha(ink0(), 0.68))
            .border_b_1()
            .border_color(brass_line())
            .when(!kind.is_empty(), |d| d.child(crest(store, rank.map_or("", |r| &r.tier), px(26.))))
            .child(bold(name, px(18.5)).flex_none().text_color(snow_hi()))
            .when(!kind.is_empty(), |d| {
                d.child(div().w(px(1.)).h(px(14.)).bg(brass_line())).child(
                    match rank.filter(|r| !matches!(r.tier.as_str(), "" | "NONE")) {
                        Some(r) => row()
                            .flex_none()
                            .gap(px(6.))
                            .child(bold(short_rank(&r.tier, &r.division), px(12.5)).text_color(tier_color(&r.tier)))
                            .child(bold(format!("{} 胜点", r.league_points), px(12.5)).text_color(snow_hi())),
                        None => row().child(note("未定级")),
                    },
                )
            })
            .child(div().flex_1().min_w(px(8.)))
            .when(show_voice, |d| {
                let click = self.act(Intent::SetVoiceMicMuted(!mic_muted));
                d.child(
                    row()
                        .id("lobby-voice-mic")
                        .h(px(30.))
                        .px(px(9.))
                        .gap(px(5.))
                        .rounded(RADIUS_S)
                        .bg(if mic_muted { alpha(foe(), 0.16) } else { alpha(ink2(), 0.85) })
                        .border_1()
                        .border_color(if mic_muted { alpha(foe(), 0.5) } else { brass_line() })
                        .cursor_pointer()
                        .hover(|s| s.border_color(gold()))
                        .text_size(px(12.))
                        .text_color(if mic_muted { foe_hi() } else { gold_hi() })
                        .child(icon(
                            if mic_muted { Icon::MicOff } else { Icon::MicOn },
                            px(14.),
                            if mic_muted { foe_hi() } else { gold_hi() },
                        ))
                        .child(if mic_muted { "闭麦" } else { "开麦" })
                        .on_click(click),
                )
            })
            .when(chat_room.is_some(), |d| {
                let label = if chat_count > 0 { format!("队聊 {chat_count}") } else { "队聊".into() };
                let click = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                    crate::sound::play(crate::sound::Sound::Click);
                    this.chat_open = !this.chat_open;
                    cx.notify();
                });
                d.child(hex_pill("lobby-chat-toggle", label, self.chat_open, Box::new(click)).h(px(30.)))
            })
            .child(self.toggles())
            .child(
                hex_outline("leave", "退房", (!searching && !entering).then(|| self.act(Intent::LeaveLobby)))
                    .h(px(30.))
                    .px(px(10.)),
            );

        let (queues, _) = self.visible_queues(model);
        let active_queue = (!config.is_custom).then_some(config.queue_id);
        let active_custom = if config.game_mode == "PRACTICETOOL" {
            Some("practice")
        } else if config.is_custom && (config.map_id == 12 || config.game_mode == "ARAM") {
            Some("custom-aram")
        } else if config.is_custom {
            Some("draft")
        } else {
            None
        };
        let left_rail: AnyElement = if self.rail_collapsed {
            col()
                .w(px(34.))
                .h_full()
                .flex_none()
                .items_center()
                .pt(px(14.))
                .bg(alpha(ink1(), 0.92))
                .border_r_1()
                .border_color(brass_line())
                .child(named(
                    row()
                        .id("rail-expand")
                        .size(px(24.))
                        .justify_center()
                        .rounded(RADIUS_S)
                        .cursor_pointer()
                        .hover(|s| s.bg(ink3()))
                        .child(icon(Icon::After, px(13.), gold_hi()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.rail_collapsed = false;
                            cx.notify();
                        })),
                    "展开模式",
                ))
                .into_any_element()
        } else {
            self.mode_rail(px(222.), &queues, active_queue, active_custom, true, searching || entering, cx).into_any_element()
        };

        let body = col()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(rise("title", 0, header))
            .child(roster)
            .when(!waiting.is_empty(), |d| {
                d.child(
                    row().justify_center().pb(px(10.)).child(note(format!("已邀请：{}", waiting.join("、"))).text_color(warn())),
                )
            })
            .child(rise("deck", 0, deck))
            .children(drawer.map(|slot| self.tft_drawer(store, slot, cx)))
            .children(chat_drawer);

        div().id("party").flex().size_full().child(left_rail).child(body).into_any_element()
    }
}

fn switches(insight: &Insight) -> [bool; 2] {
    let mut settings = insight.auto.settings;
    Switch::ALL.map(|s| *s.of(&mut settings))
}

fn short_rank(tier: &str, division: &str) -> String {
    let short = match tier {
        "IRON" => "黑铁",
        "BRONZE" => "黄铜",
        "SILVER" => "白银",
        "GOLD" => "黄金",
        "PLATINUM" => "铂金",
        "EMERALD" => "翡翠",
        "DIAMOND" => "钻石",
        "MASTER" => "大师",
        "GRANDMASTER" => "宗师",
        "CHALLENGER" => "王者",
        _ => return String::new(),
    };
    if matches!(tier, "MASTER" | "GRANDMASTER" | "CHALLENGER") || division.is_empty() || division == "NA" {
        short.into()
    } else {
        format!("{short} {division}")
    }
}

fn custom_seg(id: &'static str, label: &'static str, active: bool, click: Option<Click>) -> Stateful<Div> {
    let base = row()
        .id(id)
        .flex_1()
        .h_full()
        .justify_center()
        .text_size(px(11.5))
        .when(active, |d| d.bg(alpha(gold(), 0.2)).text_color(gold_hi()))
        .when(!active, |d| d.text_color(fog()).hover(|s| s.bg(ink3()).text_color(gold_hi())));
    match click.filter(|_| !active) {
        Some(f) => base.cursor_pointer().on_click(move |e, w, cx| {
            crate::sound::play(crate::sound::Sound::Click);
            f(e, w, cx);
        }),
        None => base.when(!active, |d| d.opacity(0.45)),
    }
    .child(label)
}

/// 房间席位基础容器：按席位数量自适应，确保 1240×760 含左侧模式栏时 2/3/5 人席位均不溢出不重叠。
fn seat_box(max: usize) -> Div {
    let base = col().relative().items_center().rounded(RADIUS_S);
    if max <= 2 {
        base.flex_1().max_w(px(236.)).min_w(px(176.)).h(px(344.))
    } else if max == 3 {
        base.flex_1().max_w(px(208.)).min_w(px(156.)).h(px(320.))
    } else {
        base.flex_1().max_w(px(196.)).min_w(px(116.)).h(px(296.))
    }
}

/// 空位卡中央的暗金菱形 + 号徽标（零虚线上传框感）。
fn empty_diamond_plus(side: Pixels) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let cx = b.left() + b.size.width * 0.5;
            let cy = b.top() + b.size.height * 0.5;
            let r = b.size.width * 0.46;
            let mut box_path = PathBuilder::stroke(px(1.2));
            box_path.move_to(point(cx, cy - r));
            box_path.line_to(point(cx + r, cy));
            box_path.line_to(point(cx, cy + r));
            box_path.line_to(point(cx - r, cy));
            box_path.close();
            if let Ok(p) = box_path.build() {
                window.paint_path(p, alpha(gold(), 0.42));
            }
            let arm = b.size.width * 0.16;
            let mut plus = PathBuilder::stroke(px(1.6));
            plus.move_to(point(cx - arm, cy));
            plus.line_to(point(cx + arm, cy));
            plus.move_to(point(cx, cy - arm));
            plus.line_to(point(cx, cy + arm));
            if let Ok(p) = plus.build() {
                window.paint_path(p, gold());
            }
        },
    )
    .size(side)
    .flex_none()
}

fn hidden_file() -> std::path::PathBuf {
    crate::diag::path().with_file_name(crate::diag::HIDDEN_MODES)
}

static HIDDEN_CACHE: OnceLock<Mutex<BTreeSet<i64>>> = OnceLock::new();

fn load_hidden() -> BTreeSet<i64> {
    if cfg!(test) || cfg!(feature = "shots") {
        return BTreeSet::new();
    }
    HIDDEN_CACHE
        .get_or_init(|| {
            let set = std::fs::read(hidden_file())
                .ok()
                .and_then(|bytes| serde_json::from_slice::<BTreeSet<i64>>(&bytes).ok())
                .unwrap_or_default();
            Mutex::new(set)
        })
        .lock()
        .unwrap()
        .clone()
}

fn save_hidden(hidden: &BTreeSet<i64>) {
    if cfg!(test) || cfg!(feature = "shots") {
        return;
    }
    if let Some(cache) = HIDDEN_CACHE.get() {
        *cache.lock().unwrap() = hidden.clone();
    }
    if let Ok(text) = serde_json::to_string(hidden) {
        let _ = std::fs::write(hidden_file(), text);
    }
}

/// 排位队列对应的段位类型：已知队列走固定映射，新赛季云顶排位兜底映射为 `RANKED_TFT`。
fn queue_rank_type(q: &Queue) -> &'static str {
    let known = text::rank_queue(q.id);
    if !known.is_empty() {
        known
    } else if flow::room::is_tft_queue(q) && q.is_ranked {
        "RANKED_TFT"
    } else {
        ""
    }
}

/// 后台给的名字各区不一，常见模式用固定叫法。
fn title(q: &lcu::types::Queue) -> String {
    match text::queue(q.id) {
        "其他模式" => {
            if q.short_name.trim().is_empty() {
                q.name.clone()
            } else {
                q.short_name.clone()
            }
        }
        known => known.into(),
    }
}

/// 换页时依次升上来，第 `nth` 个晚一点到。只播一次。
fn rise<E: Styled + IntoElement + 'static>(id: &'static str, nth: usize, element: E) -> impl IntoElement {
    let total = 240. + 40. * nth as f32;
    let late = 40. * nth as f32 / total;
    element.with_animation((id, nth), Animation::new(Duration::from_millis(total as u64)).with_max_fps(60.), move |e, t| {
        let t = ease_out_quint()(((t - late) / (1. - late)).clamp(0., 1.));
        e.opacity(t).top(px((1. - t) * 20.))
    })
}

/// 房间还在建：底栏上方一道来回走的金线。真房间一到就撤掉。
fn glide() -> impl IntoElement {
    div().absolute().top_0().left_0().right_0().h(px(2.)).overflow_hidden().child(
        div()
            .absolute()
            .top_0()
            .h_full()
            .w(relative(0.3))
            .bg(linear_gradient(90., linear_color_stop(alpha(gold(), 0.), 0.), linear_color_stop(gold_hi(), 1.)))
            .with_animation("entering", Animation::new(Duration::from_millis(1_100)).repeat().with_max_fps(30.), |d, t| {
                d.left(relative(t * 1.3 - 0.3))
            }),
    )
}

impl Render for LobbyView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = &self.store.read(cx).model;
        match (model.hall(), &model.lobby) {
            (Hall::Entering(sketch), _) => self.party(&sketch, true, cx),
            (Hall::Party, Some(lobby)) => self.party(lobby, false, cx),
            _ => self.modes(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realm_and_rank_type_support_dynamic_tft_season_queues() {
        let s19_ranked = Queue {
            id: 6210,
            name: "云顶之弈 S19 排位赛".into(),
            short_name: "云顶S19排位".into(),
            game_mode: "TFT".into(),
            map_id: 22,
            is_ranked: true,
            is_visible: true,
            queue_availability: "Available".into(),
            game_select_mode_group: "kTeamfightTactics".into(),
            ..Default::default()
        };
        assert_eq!(Realm::of(&s19_ranked), Realm::Tft);
        assert_eq!(queue_rank_type(&s19_ranked), "RANKED_TFT");
        assert_eq!(title(&s19_ranked), "云顶S19排位");
        assert!(flow::room::is_lobby_selectable_queue(&s19_ranked));

        let mut hidden_s19 = s19_ranked.clone();
        hidden_s19.is_visible = false;
        assert!(!flow::room::is_lobby_selectable_queue(&hidden_s19));
    }
}
