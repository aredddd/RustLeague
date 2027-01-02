//! 外壳：顶栏、按阶段切换屏幕、浮层与提示。

use std::time::Duration;

use flow::{Intent, OpKey, Phase, Section, UxMode, goods::Load, model::ToastKind};
use gpui::{
    Animation, AnimationExt, AnyElement, Bounds, Context, Entity, IntoElement, Pixels, Render, StyleRefinement, Window,
    WindowControlArea, div, prelude::*, px,
};

use crate::{
    after::After,
    champ::{ChampSelect, Countdown, Fit},
    crew::Crew,
    deal::DealView,
    history::History,
    icons::Icon,
    insight::Insight,
    lobby::LobbyView,
    loot::LootView,
    missions::MissionsView,
    ready::ReadyCheck,
    shop::ShopView,
    side::Side,
    social::Social,
    stage::Stage,
    store::Store,
    text,
    theme::*,
    update::{State as UpdateState, Updater},
    widgets::*,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Lobby,
    History,
    Loot,
    Missions,
    Shop,
}

impl Tab {
    fn section(self) -> Option<Section> {
        match self {
            Tab::Loot => Some(Section::Loot),
            Tab::Missions => Some(Section::Missions),
            Tab::Shop => Some(Section::Store),
            _ => None,
        }
    }
}

pub struct Root {
    store: Entity<Store>,
    pub champ: Entity<ChampSelect>,
    pub crew: Entity<Crew>,
    pub side: Entity<Side>,
    pub clock: Entity<Countdown>,
    stage: Entity<Stage>,
    pub social: Entity<Social>,
    pub lobby: Entity<LobbyView>,
    pub history: Entity<History>,
    after: Entity<After>,
    ready: Entity<ReadyCheck>,
    pub loot: Entity<LootView>,
    pub missions: Entity<MissionsView>,
    pub shop: Entity<ShopView>,
    deal: Entity<DealView>,
    tab: Tab,
    /// 格子上一帧在不在，刚出现时把光标放进搜索框
    picking: bool,
    /// 探测到的本机快捷启动方案（WeGame + TCLS / Riot Client）
    launch_plan: crate::launcher::LaunchPlan,
    launcher_probed: bool,
    /// 本次启动是否已触发过一次自动拉起客户端
    auto_launched: bool,
    /// 顶栏基础设置浮层
    settings_open: bool,
    /// 顶栏彻底退出浮层
    quit_open: bool,
    /// 自动更新器（无 Shell 上下文的测试/截图里为空）
    updater: Option<Entity<Updater>>,
    lost: Option<gpui::Subscription>,
}

impl Root {
    pub fn new(store: Entity<Store>, insight: Entity<Insight>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this: &mut Self, store, cx| {
            // 断线重连后内容清空了，停在这一页时自动重新读
            let (client_running, reload) = {
                let model = &store.read(cx).model;
                let reload = this
                    .tab
                    .section()
                    .filter(|&section| model.connected && model.me.is_some() && *model.goods.load(section) == Load::Idle);
                (model.client_running, reload)
            };
            if !client_running && !this.launcher_probed {
                this.probe_launcher(cx);
            }
            if let Some(section) = reload {
                cx.defer(move |cx| store.update(cx, |s, cx| s.act(Intent::Load(section), cx)));
            }
            cx.notify();
        })
        .detach();
        let champ = cx.new(|cx| ChampSelect::new(store.clone(), insight.clone(), cx));
        cx.observe(&champ, |this: &mut Self, champ, cx| {
            let covered = champ.read(cx).runes.is_some();
            this.clock.update(cx, |c, cx| {
                if c.covered != covered {
                    c.covered = covered;
                    cx.notify();
                }
            });
        })
        .detach();
        let updater = crate::shell::updater(cx);
        if let Some(u) = &updater {
            cx.observe(u, |_this: &mut Self, _, cx| cx.notify()).detach();
        }
        let mut root = Self {
            champ,
            crew: cx.new(|cx| Crew::new(store.clone(), insight.clone(), cx)),
            side: cx.new(|cx| Side::new(store.clone(), insight.clone(), cx)),
            clock: cx.new(|cx| Countdown::new(store.clone(), cx)),
            stage: cx.new(|cx| Stage::new(store.clone(), cx)),
            social: cx.new(|cx| Social::new(store.clone(), cx)),
            lobby: cx.new(|cx| LobbyView::new(store.clone(), insight.clone(), cx)),
            history: cx.new(|cx| History::new(store.clone(), insight.clone(), cx)),
            after: cx.new(|cx| After::new(store.clone(), insight.clone(), cx)),
            ready: cx.new(|cx| ReadyCheck::new(store.clone(), insight.clone(), cx)),
            loot: cx.new(|cx| LootView::new(store.clone(), cx)),
            missions: cx.new(|cx| MissionsView::new(store.clone(), cx)),
            shop: cx.new(|cx| ShopView::new(store.clone(), cx)),
            deal: cx.new(|cx| DealView::new(store.clone(), cx)),
            tab: Tab::Lobby,
            picking: false,
            launch_plan: crate::launcher::LaunchPlan::default(),
            launcher_probed: false,
            auto_launched: false,
            settings_open: false,
            quit_open: false,
            updater,
            lost: None,
            store,
        };
        if !root.store.read(cx).model.client_running {
            root.probe_launcher(cx);
        }
        root
    }

    /// 快捷启动入口探测涉及注册表与磁盘检查，放后台线程执行，绝不阻塞建窗与弹窗首帧。
    fn probe_launcher(&mut self, cx: &mut Context<Self>) {
        if self.launcher_probed {
            return;
        }
        self.launcher_probed = true;
        let work = cx.background_spawn(async { crate::launcher::detect_plan() });
        cx.spawn(async move |this, cx| {
            let plan = work.await;
            let _ = this.update(cx, |this, cx| {
                let should_auto = !this.auto_launched
                    && crate::launcher::auto_launch_enabled()
                    && !this.store.read(cx).model.client_running
                    && !this.store.read(cx).model.ever_connected;
                let auto_target = should_auto.then(|| plan.primary().cloned()).flatten();
                this.launch_plan = plan;
                if let Some(target) = auto_target {
                    this.auto_launched = true;
                    this.launch_target(target, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn launch_target(&mut self, target: crate::launcher::LaunchTarget, cx: &mut Context<Self>) {
        self.launch_plan.preferred = Some(target.kind);
        if let Err(e) = crate::launcher::start(&target) {
            self.store.update(cx, |s, cx| {
                let now = s.now();
                s.model.toast(ToastKind::Error, format!("启动客户端失败：{e}"), now);
                cx.notify();
            });
        }
        cx.notify();
    }

    pub fn show(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab != tab {
            crate::sound::play(crate::sound::Sound::Click);
        }
        if self.tab.section().is_some() && self.tab != tab {
            self.store.update(cx, |s, cx| s.release_thumbs(cx));
        }
        self.tab = tab;
        self.stage.update(cx, |s, cx| {
            s.quiet = tab != Tab::Lobby;
            cx.notify();
        });
        if let Some(section) = tab.section() {
            self.store.update(cx, |s, cx| s.act(Intent::Load(section), cx));
        }
        if tab == Tab::History {
            self.history.update(cx, |h, cx| h.refresh(cx));
        }
        cx.notify();
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }

    fn top_bar(&self, tabs: bool, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let model = &self.store.read(cx).model;
        let tab = |label: &'static str, which: Tab| {
            let on = self.tab == which;
            row()
                .id(label)
                // 顶栏是拖动区，可点的东西必须挡住它，否则 Windows 上点击会变成拖窗口
                .occlude()
                .h_full()
                .px(px(16.))
                .relative()
                .cursor_pointer()
                .text_size(px(14.))
                .map(|d| {
                    if on {
                        d.text_color(gold_hi()).font_weight(gpui::FontWeight::SEMIBOLD)
                    } else {
                        d.text_color(fog()).hover(|s| s.text_color(snow_hi()))
                    }
                })
                .child(label)
                .when(on, |d| {
                    d.child(div().absolute().left(px(14.)).right(px(14.)).bottom_0().h(px(2.)).bg(gpui::linear_gradient(
                        90.,
                        gpui::linear_color_stop(alpha(gold_hi(), 0.), 0.),
                        gpui::linear_color_stop(alpha(gold_hi(), 1.), 0.5),
                    )))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom(px(4.))
                            .flex()
                            .justify_center()
                            .child(diamond(px(4.), alpha(gold_hi(), 0.95))),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| this.show(which, cx)))
        };
        let official = matches!(model.ux.mode, UxMode::Official | UxMode::GaveUp);
        let opening = model.ops.busy(OpKey::LaunchUx) || model.ops.busy(OpKey::ShowUx);
        let muted = crate::sound::muted();
        let sound_toggle = hex_icon_btn(
            "sound-toggle",
            if muted { Icon::SoundOff } else { Icon::SoundOn },
            if muted { "已静音" } else { "提示音" },
            muted.then(foe),
            Some(Box::new(cx.listener(|_, _, _, cx| {
                let next = !crate::sound::muted();
                crate::sound::set_muted(next);
                if !next {
                    crate::sound::play(crate::sound::Sound::Click);
                }
                cx.notify();
            }))),
        );
        let hand_back = hex_icon_btn(
            "official",
            Icon::Official,
            "切回官方界面",
            None,
            (model.connected && !opening).then(|| self.act(Intent::HandBack)),
        );
        let settings_btn = hex_icon_btn(
            "settings-toggle",
            Icon::Settings,
            "基础设置",
            self.settings_open.then(gold_hi),
            Some(Box::new(cx.listener(|this, _, _, cx| {
                crate::sound::play(crate::sound::Sound::Click);
                this.settings_open = !this.settings_open;
                this.quit_open = false;
                cx.notify();
            }))),
        );
        let quit_btn = hex_icon_btn(
            "quit-menu-toggle",
            Icon::Power,
            "退出",
            self.quit_open.then(foe_hi),
            Some(Box::new(cx.listener(|this, _, _, cx| {
                crate::sound::play(crate::sound::Sound::Click);
                this.quit_open = !this.quit_open;
                this.settings_open = false;
                cx.notify();
            }))),
        );
        row()
            .h(TOP_BAR)
            .flex_none()
            .relative()
            .bg(gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(gpui::rgb(0x0a1019), 0.),
                gpui::linear_color_stop(gpui::rgb(0x060a11), 1.),
            ))
            .border_b_1()
            .border_color(brass_line())
            .window_control_area(WindowControlArea::Drag)
            // 和下面各页的左边对齐；只有 Mac 预览时要给系统的三个圆点让位
            .pl(if cfg!(target_os = "macos") && !cfg!(feature = "shots") && !window.is_fullscreen() { px(84.) } else { px(24.) })
            .child(
                row()
                    .gap(px(10.))
                    .pr(px(22.))
                    .child(brand_emblem(px(18.)))
                    .child(bold("RUSTLEAGUE", px(15.)).text_color(gold_hi())),
            )
            .child(div().w(px(1.)).h(px(18.)).mr(px(8.)).bg(brass_line_mid()))
            .when(tabs, |d| {
                d.child(tab("大厅", Tab::Lobby))
                    .child(tab("战绩", Tab::History))
                    .child(tab("战利品", Tab::Loot))
                    .child(tab("任务", Tab::Missions).when(model.goods.claimable() > 0, |d| {
                        d.child(div().absolute().top(px(15.)).right(px(8.)).size(px(5.)).rounded_full().bg(warn()))
                    }))
                    .child(tab("商城", Tab::Shop))
            })
            .child(div().flex_1())
            .children(model.me.as_ref().filter(|_| model.connected).map(|m| {
                let store = self.store.read(cx);
                let rank = model.ranked.queues.iter().find(|r| r.queue_type == "RANKED_SOLO_5x5");
                row()
                    .h(px(34.))
                    .pl(px(5.))
                    .pr(px(12.))
                    .mr(px(10.))
                    .gap(px(10.))
                    .rounded(RADIUS_S)
                    .bg(gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(alpha(ink3(), 0.85), 0.),
                        gpui::linear_color_stop(alpha(ink1(), 0.92), 1.),
                    ))
                    .border_1()
                    .border_color(brass_line())
                    .text_size(px(12.5))
                    .child(div().p(px(1.)).rounded(RADIUS_S).border_1().border_color(alpha(gold(), 0.52)).child(pic(
                        store.profile_icon(m.profile_icon_id),
                        m.name(),
                        px(22.),
                        px(1.),
                    )))
                    .child(
                        div()
                            .max_w(px(150.))
                            .truncate()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(snow_hi())
                            .child(m.name().to_string()),
                    )
                    .children(rank.map(|r| {
                        row()
                            .gap(px(6.))
                            .child(div().w(px(1.)).h(px(12.)).bg(brass_line()))
                            .child(crest(store, &r.tier, px(16.)))
                            .child(bold(text::rank(&r.tier, &r.division), px(12.)).text_color(tier_color(&r.tier)))
                            .child(note(format!("{}", r.league_points)))
                    }))
            }))
            .when(official && model.connected, |d| {
                d.child(
                    hex_icon_btn(
                        "take-over",
                        Icon::CloseOfficial,
                        "关掉官方界面",
                        Some(gold_hi()),
                        Some(self.act(Intent::TakeOver)),
                    )
                    .mr(px(6.)),
                )
            })
            .child(sound_toggle.mr(px(6.)))
            .child(hand_back.mr(px(6.)))
            .child(settings_btn.mr(px(6.)))
            .child(quit_btn)
            .child(div().w(px(14.)))
            .when(cfg!(target_os = "windows"), |d| d.children(window_buttons(window)))
    }

    fn settings_popover(&self, cx: &Context<Self>) -> AnyElement {
        let model = &self.store.read(cx).model;
        let auto_launch = crate::launcher::auto_launch_enabled();
        let auto_claim = model.auto_claim_rewards;
        let sound_on = !crate::sound::muted();
        let bgm_on = crate::sound::bgm_enabled();
        let keep_ux = crate::shell::keep_ux_enabled();
        let mic_on = !model.voice_mic_muted;
        let spk_on = !model.voice_speaker_muted;
        let connected = model.connected;

        let line_item = |id: &'static str, label: &'static str, on: bool, click: Click| {
            row()
                .h(px(34.))
                .px(px(10.))
                .rounded(RADIUS_S)
                .hover(|s| s.bg(alpha(ink3(), 0.55)))
                .child(div().flex_1().text_size(px(13.)).text_color(snow()).child(label))
                .child(hex_switch(id, "", on, click))
        };

        let store_claim = self.store.clone();
        let store_mic = self.store.clone();
        let store_spk = self.store.clone();

        div()
            .id("settings-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_open = false;
                cx.notify();
            }))
            .child(
                col()
                    .id("settings-popover")
                    .occlude()
                    .absolute()
                    .top(TOP_BAR + px(6.))
                    .right(px(58.))
                    .w(px(284.))
                    .p(px(12.))
                    .gap(px(4.))
                    .rounded(RADIUS)
                    .bg(alpha(ink1(), 0.98))
                    .border_1()
                    .border_color(brass_line_mid())
                    .shadow_lg()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(top_gold_trim(px(20.)))
                    .child(
                        row()
                            .px(px(8.))
                            .pb(px(6.))
                            .gap(px(8.))
                            .border_b_1()
                            .border_color(soft_line())
                            .child(diamond(px(4.), alpha(gold(), 0.9)))
                            .child(bold("基础设置", px(13.5)).text_color(snow_hi()).flex_1()),
                    )
                    .child(line_item(
                        "set-auto-launch",
                        "启动时自动拉起客户端",
                        auto_launch,
                        Box::new(cx.listener(move |_, _, _, cx| {
                            crate::launcher::set_auto_launch(!auto_launch);
                            cx.notify();
                        })),
                    ))
                    .child(line_item(
                        "set-auto-claim",
                        "自动领奖",
                        auto_claim,
                        Box::new(move |_, _, cx| {
                            let next = !auto_claim;
                            if !cfg!(test) && !cfg!(feature = "shots") {
                                let file = crate::diag::path().with_file_name(crate::diag::AUTO_CLAIM);
                                let _ = if next { std::fs::write(file, "") } else { std::fs::remove_file(file) };
                            }
                            store_claim.update(cx, |s, cx| s.act(Intent::SetAutoClaimRewards(next), cx));
                        }),
                    ))
                    .child(line_item(
                        "set-sound",
                        "提示音",
                        sound_on,
                        Box::new(cx.listener(move |_, _, _, cx| {
                            crate::sound::set_muted(sound_on);
                            if !sound_on {
                                crate::sound::play(crate::sound::Sound::Click);
                            }
                            cx.notify();
                        })),
                    ))
                    .child(line_item(
                        "set-bgm",
                        "大厅 / 排位 BGM",
                        bgm_on,
                        Box::new(cx.listener(move |_, _, _, cx| {
                            crate::sound::set_bgm_enabled(!bgm_on);
                            cx.notify();
                        })),
                    ))
                    .child(line_item(
                        "set-keep-ux",
                        "官方界面只收起不关闭",
                        keep_ux,
                        Box::new(cx.listener(move |_, _, _, cx| {
                            crate::shell::set_keep_ux(!keep_ux, cx);
                            cx.notify();
                        })),
                    ))
                    .when(connected, |d| {
                        d.child(div().h(px(1.)).my(px(4.)).bg(soft_line()))
                            .child(line_item(
                                "set-voice-mic",
                                if mic_on { "队内语音 · 开麦" } else { "队内语音 · 闭麦" },
                                mic_on,
                                Box::new(move |_, _, cx| {
                                    store_mic.update(cx, |s, cx| s.act(Intent::SetVoiceMicMuted(mic_on), cx));
                                }),
                            ))
                            .child(line_item(
                                "set-voice-spk",
                                if spk_on { "队内语音 · 扬声器" } else { "队内语音 · 静音" },
                                spk_on,
                                Box::new(move |_, _, cx| {
                                    store_spk.update(cx, |s, cx| s.act(Intent::SetVoiceSpeakerMuted(spk_on), cx));
                                }),
                            ))
                    }),
            )
            .into_any_element()
    }

    fn quit_popover(&self, cx: &Context<Self>) -> AnyElement {
        let in_game = self.store.read(cx).model.phase.in_game();
        let item = |id: &'static str, label: &'static str, danger: bool, enabled: bool, kind: crate::shell::QuitKind| {
            row()
                .id(id)
                .h(px(36.))
                .px(px(12.))
                .rounded(RADIUS_S)
                .text_size(px(13.))
                .text_color(if !enabled {
                    mist()
                } else if danger {
                    foe_hi()
                } else {
                    snow()
                })
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .hover(move |s| s.bg(if danger { alpha(foe(), 0.22) } else { alpha(ink3(), 0.85) }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.quit_open = false;
                            crate::shell::request_quit(kind, cx);
                        }))
                })
                .child(label)
        };
        div()
            .id("quit-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .on_click(cx.listener(|this, _, _, cx| {
                this.quit_open = false;
                cx.notify();
            }))
            .child(
                col()
                    .id("quit-popover")
                    .occlude()
                    .absolute()
                    .top(TOP_BAR + px(6.))
                    .right(px(18.))
                    .w(px(224.))
                    .p(px(8.))
                    .gap(px(2.))
                    .rounded(RADIUS)
                    .bg(alpha(ink1(), 0.98))
                    .border_1()
                    .border_color(brass_line_mid())
                    .shadow_lg()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(top_gold_trim(px(20.)))
                    .child(item("quit-restore", "退出并恢复官方界面", false, true, crate::shell::QuitKind::RestoreOfficial))
                    .child(item("quit-only", "仅退出 RustLeague", false, true, crate::shell::QuitKind::OnlyRustLeague))
                    .child(div().h(px(1.)).my(px(4.)).bg(soft_line()))
                    .child(item("quit-all", "退出全部（含官方客户端）", true, !in_game, crate::shell::QuitKind::QuitAll)),
            )
            .into_any_element()
    }

    fn connecting(&self, cx: &Context<Self>) -> AnyElement {
        let model = &self.store.read(cx).model;
        let steps = [("打开客户端", model.client_running), ("连上后台", model.connected), ("登录完成", model.me.is_some())];
        let now = steps.iter().position(|s| !s.1).unwrap_or(steps.len());
        let title = match now {
            _ if model.ux_unreadable && !model.connected => "需要管理员权限",
            0 if model.ever_connected => "客户端已退出",
            0 => "等待客户端启动",
            1 => "正在连接",
            _ => "等待登录",
        };
        let elevate = (model.ux_unreadable && !model.connected).then(|| {
            row().pt(px(20.)).child(hero_button(
                "elevate",
                "以管理员身份重新打开",
                Tone::Gold,
                crate::elevate::available()
                    .then(|| Box::new(|_: &_, _: &mut _, cx: &mut gpui::App| crate::elevate::relaunch(cx)) as Click),
            ))
        });
        let launch_direct = (now == 0 && elevate.is_none())
            .then(|| {
                let primary = self.launch_plan.primary().cloned();
                let secondary = self.launch_plan.secondary().cloned();
                let auto_on = crate::launcher::auto_launch_enabled();
                (primary.is_some() || secondary.is_some()).then(|| {
                    col()
                        .pt(px(20.))
                        .gap(px(14.))
                        .child(
                            row()
                                .gap(px(12.))
                                .children(primary.map(|target| {
                                    let label = target.label;
                                    hero_button(
                                        "launch-primary",
                                        label,
                                        Tone::Gold,
                                        Some(Box::new(cx.listener(move |this, _, _, cx| this.launch_target(target.clone(), cx)))),
                                    )
                                }))
                                .children(secondary.map(|target| {
                                    let label = target.label;
                                    hero_button(
                                        "launch-secondary",
                                        label,
                                        Tone::Outline,
                                        Some(Box::new(cx.listener(move |this, _, _, cx| this.launch_target(target.clone(), cx)))),
                                    )
                                })),
                        )
                        .child(hex_switch(
                            "auto-launch-wait",
                            "打开时自动拉起客户端",
                            auto_on,
                            Box::new(cx.listener(move |_, _, _, cx| {
                                crate::launcher::set_auto_launch(!auto_on);
                                cx.notify();
                            })),
                        ))
                })
            })
            .flatten();
        col()
            .size_full()
            .relative()
            .overflow_hidden()
            .justify_end()
            .px(EDGE)
            .pb(px(72.))
            .gap(px(10.))
            // 这时还没有任何美术可用，用字标本身当画面
            .child(
                loud("RustLeague", px(264.))
                    .absolute()
                    .right(EDGE)
                    .top(px(20.))
                    .whitespace_nowrap()
                    .text_color(alpha(gold(), 0.07)),
            )
            .child(loud(title, px(84.)).text_color(snow_hi()))
            .children(elevate)
            .children(launch_direct)
            .child(row().pt(px(36.)).gap(px(20.)).children(steps.iter().enumerate().map(|(i, (label, done))| {
                let tint = if *done {
                    ally()
                } else if i == now {
                    gold()
                } else {
                    mist()
                };
                col()
                    .w(px(180.))
                    .gap(px(10.))
                    .child(div().h(px(3.)).rounded_full().bg(if *done || i == now { tint } else { ink3() }))
                    .child(div().text_size(px(13.)).text_color(tint).child(*label))
            })))
            .into_any_element()
    }

    fn update_banner(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let updater = self.updater.as_ref()?.clone();
        let state = updater.read(cx).state().clone();
        let (title, detail, actions) = match state {
            UpdateState::Available(r) => (
                format!("新版本 v{}", r.version),
                format!("v{} → v{} · {}", env!("CARGO_PKG_VERSION"), r.version, r.source.label()),
                true,
            ),
            UpdateState::Downloading(v) => (format!("正在下载 v{v}…"), String::new(), false),
            UpdateState::Applying(v) => (format!("正在更新 v{v}…"), String::new(), false),
            _ => return None,
        };
        let mut bar = row()
            .flex_none()
            .h(px(44.))
            .px(EDGE)
            .gap(px(12.))
            .bg(alpha(ink1(), 0.92))
            .border_b_1()
            .border_color(alpha(gold(), 0.35))
            .child(div().size(px(7.)).rounded_full().bg(gold()))
            .child(bold(title, px(15.)).text_color(gold_hi()))
            .when(!detail.is_empty(), |d| d.child(div().text_size(px(13.)).text_color(fog()).truncate().child(detail)))
            .child(div().flex_1());
        if actions {
            let install = updater.clone();
            let dismiss = updater;
            bar = bar
                .child(button(
                    "update-install",
                    "立即更新",
                    Tone::Gold,
                    Some(Box::new(move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                        install.update(cx, |u, cx| u.install(cx));
                    })),
                ))
                .child(button(
                    "update-dismiss",
                    "忽略",
                    Tone::Quiet,
                    Some(Box::new(move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                        dismiss.update(cx, |u, cx| u.dismiss(cx));
                    })),
                ));
        }
        Some(bar.into_any_element())
    }

    fn toasts(&self, selecting: Option<Fit>, above: f32, cx: &Context<Self>) -> impl IntoElement {
        let model = &self.store.read(cx).model;
        let place = col().absolute().gap(px(8.));
        // 选人时正中全是要点的东西，提示放到右下的空处
        let place = match selecting {
            Some(fit) => place.right(fit.p(20.)).bottom(fit.p(92.)).w(fit.p(fit.side() - 40.)).items_end(),
            None => place.bottom(px(above)).left_0().right_0().items_center(),
        };
        place.children(model.toasts.iter().map(|t| {
            let bad = t.kind == ToastKind::Error;
            let dismiss = self.act(Intent::DismissToast(t.id));
            enter(
                ("toast", t.id),
                div().child(
                    row()
                        .id(("toast-body", t.id))
                        .max_w(px(640.))
                        .min_h(px(44.))
                        .py(px(10.))
                        .px(px(18.))
                        .gap(px(12.))
                        .rounded(RADIUS)
                        .shadow_lg()
                        .occlude()
                        .cursor_pointer()
                        .bg(ink2())
                        .border_l_4()
                        .border_color(if bad { foe() } else { ally() })
                        .text_color(snow_hi())
                        .child(t.text.clone())
                        .on_click(dismiss),
                ),
            )
        }))
    }
}

impl Root {
    /// 选人铺满整窗，没有顶栏，只留拖动区和窗口按钮。倒计时一直在动，其余部分缓存起来，它动的时候不用跟着重画。
    fn selecting(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let champ = self.champ.read(cx);
        let cards = champ.dealing(cx).then(|| champ.cards.clone());
        let chat = champ.chat.clone();
        let (place, runes, menu, grid) =
            (champ.grid_place(window, cx), champ.runes.clone(), champ.menu.clone(), champ.grid.clone());
        if place.is_some() && !self.picking {
            let this = cx.entity();
            window.defer(cx, move |window, cx| this.update(cx, |this, cx| this.seek(window, cx)));
        }
        self.picking = place.is_some();
        let ready = ReadyCheck::visible(self.store.read(cx));
        let side = self.side.read(cx).place(window);
        div()
            .size_full()
            .relative()
            .bg(ink0())
            .text_color(snow())
            .font_family(BODY)
            .text_size(size::BODY)
            .child(over(self.stage.clone()))
            .child(div().absolute().top_0().left_0().right_0().h(px(36.)).window_control_area(WindowControlArea::Drag))
            .child(flat(over(self.champ.clone())))
            .child(flat(still_at(chat, ChampSelect::chat_place(window))))
            // 数据面板和座位上的小字各自成一层：数据到达时只重画它们
            .child(flat(over(self.crew.clone())))
            .child(flat(still_at(self.side.clone(), side)))
            .children(place.map(|at| flat(still_at(grid, at))))
            .children(cards.map(over))
            .children(menu)
            .children(runes)
            .child(over(self.clock.clone()))
            .when(cfg!(target_os = "windows"), |d| {
                d.child(row().absolute().top_0().right_0().h(px(32.)).children(window_buttons(window)))
            })
            .when(ready, |d| d.child(self.ready.clone()))
            .child(self.toasts(Some(Fit::new(window)), 0., cx))
            .child(crate::frames::end())
            .into_any_element()
    }

    /// 选英雄时没有别的输入框在用，就让搜索框接着键盘：直接打字就能搜，输入法的第一个字母也不会丢。
    fn seek(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let champ = self.champ.read(cx);
        if champ.grid_place(window, cx).is_some() && champ.runes.is_none() && window.focused(cx).is_none() {
            let search = champ.grid.read(cx).search_focus(cx);
            window.focus(&search, cx);
        }
    }
}

/// 切页时盖一层很快散掉的暗幕。页面本身是缓存的，给它加透明度会让缓存失效，盖一层就不会。
fn veil(id: impl Into<gpui::ElementId>) -> impl IntoElement {
    div().absolute().inset_0().with_animation(id, Animation::new(Duration::from_millis(160)).with_max_fps(60.), |d, t| {
        d.bg(alpha(ink0(), 0.7 * (1. - t)))
    })
}

/// 缓存整块画面：别处在动的时候，它不用跟着重画。
fn still<V: Render>(view: Entity<V>) -> impl IntoElement {
    view.cached(StyleRefinement::default().size_full())
}

/// 同上，铺满整个父级，压在前面的兄弟上面。
fn over<V: Render>(view: Entity<V>) -> impl IntoElement {
    view.cached(StyleRefinement::default().absolute().inset_0())
}

/// 同上，摆在指定的位置。
fn still_at<V: Render>(view: Entity<V>, at: Bounds<Pixels>) -> impl IntoElement {
    view.cached(StyleRefinement::default().absolute().left(at.origin.x).top(at.origin.y).w(at.size.width).h(at.size.height))
}

/// Windows 自绘标题栏按钮。图形用两三条线拼出来，不依赖图标字体。
fn window_buttons(window: &Window) -> Vec<AnyElement> {
    let square = |size: f32| div().size(px(size)).border_1().border_color(mist());
    let cell = |area: WindowControlArea, close: bool, inner: gpui::Div| {
        row()
            .id(match area {
                WindowControlArea::Min => "min",
                WindowControlArea::Max => "max",
                _ => "close",
            })
            .window_control_area(area)
            .occlude()
            .w(px(46.))
            .h_full()
            .justify_center()
            .text_color(fog())
            .hover(move |s| if close { s.bg(foe()).text_color(snow_hi()) } else { s.bg(ink2()).text_color(snow()) })
            .child(inner)
            .into_any_element()
    };
    let max = square(if window.is_maximized() { 8. } else { 10. });
    vec![
        cell(WindowControlArea::Min, false, div().w(px(10.)).h(px(1.)).bg(mist())),
        cell(WindowControlArea::Max, false, max),
        cell(WindowControlArea::Close, true, div().text_size(px(20.)).child("×")),
    ]
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.lost.is_none() {
            self.lost = Some(cx.on_focus_lost(window, |this, window, cx| this.seek(window, cx)));
        }
        let model = &self.store.read(cx).model;
        let live = model.connected && model.me.is_some();
        let busy = matches!(
            model.phase,
            Phase::GameStart
                | Phase::InGame
                | Phase::Reconnect
                | Phase::WaitingForStats
                | Phase::PreEndOfGame
                | Phase::EndOfGame
                | Phase::Failed
        );
        let selecting = live && model.board.is_some();
        crate::frames::begin(
            selecting && window.is_window_active() && model.deadline.is_some_and(|d| d > self.store.read(cx).now()),
        );
        let home = live && !selecting && !busy;
        let ready = live && ReadyCheck::visible(self.store.read(cx));
        let body: AnyElement = match () {
            _ if !live => self.connecting(cx),
            // 倒计时一直在动。其余部分缓存起来，它动的时候不用跟着重画
            _ if selecting => return self.selecting(window, cx),
            _ if busy => still(self.after.clone()).into_any_element(),
            _ => div()
                .flex()
                .size_full()
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .map(|d| match self.tab {
                            Tab::Lobby => d.child(still(self.lobby.clone())),
                            Tab::History => d.child(still(self.history.clone())),
                            Tab::Loot => d.child(still(self.loot.clone())),
                            Tab::Missions => d.child(still(self.missions.clone())),
                            Tab::Shop => d.child(still(self.shop.clone())),
                        })
                        .child(veil(("tab", self.tab as usize))),
                )
                .child(self.social.clone().cached(StyleRefinement::default().w(px(crate::social::WIDTH)).h_full().flex_none()))
                .into_any_element(),
        };
        col()
            .size_full()
            .relative()
            .bg(ink0())
            .text_color(snow())
            .font_family(BODY)
            .text_size(size::BODY)
            .child(over(self.stage.clone()))
            .child(self.top_bar(home, window, cx))
            .children(self.update_banner(cx))
            .child(div().flex_1().min_h_0().child(body))
            .when(live && self.store.read(cx).model.deal.is_some(), |d| d.child(self.deal.clone()))
            .when(ready, |d| d.child(self.ready.clone()))
            .when(self.settings_open, |d| d.child(self.settings_popover(cx)))
            .when(self.quit_open, |d| d.child(self.quit_popover(cx)))
            // 不能盖住底部的开始等主操作
            .child(self.toasts(None, if home { 152. } else { 100. }, cx))
            .child(crate::frames::end())
            .into_any_element()
    }
}
