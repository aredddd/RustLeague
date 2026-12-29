//! 舞台：铺满整个窗口的真实原画，其余界面都压在它上面。
//! 单独成一个视图，换画时只有它自己在动，别的部分不用跟着重画。

use std::{sync::Arc, time::Duration};

use flow::{Form, Phase};
use gpui::{
    Animation, AnimationExt, Context, Entity, IntoElement, PathBuilder, Render, RenderImage, Window, canvas, div, ease_out_quint,
    linear_color_stop, linear_gradient, point, prelude::*, relative,
};

use crate::{
    art,
    store::{Look, Store},
    theme::*,
    widgets::cover,
};

pub struct Stage {
    store: Entity<Store>,
    /// 大厅房间里让画面亮出来，数据页只留一点底色
    pub quiet: bool,
    shown: Option<(String, Arc<RenderImage>)>,
    before: Option<Arc<RenderImage>>,
    turn: usize,
    /// 已经锁定的英雄；从没有变成有的那一刻扫一道光
    locked: bool,
    sweeps: usize,
    /// 上次画的是什么样
    seen: (usize, bool, bool, bool),
}

impl Stage {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |this: &mut Self, _, cx| {
            this.refresh(cx);
            let now = this.mood(cx);
            if now != this.seen {
                this.seen = now;
                cx.notify();
            }
        })
        .detach();
        let seen = (0, false, false, false);
        Self { store, quiet: false, shown: None, before: None, turn: 0, locked: false, sweeps: 0, seen }
    }

    /// 第几张画、是否在选人、是否在结算、是否已锁定。这些不变，画面就不变。
    fn mood(&self, cx: &Context<Self>) -> (usize, bool, bool, bool) {
        let model = &self.store.read(cx).model;
        let locked = model.board.as_ref().is_some_and(|b| crate::champ::locked(b).is_some());
        (self.turn, model.board.is_some(), model.eog.is_some(), locked)
    }

    /// 想放的画，按优先顺序。
    fn wanted(store: &Store) -> Vec<String> {
        let model = &store.model;
        let mut list = Vec::new();
        if !model.connected || model.me.is_none() {
            return list;
        }
        if let Some(board) = &model.board {
            // 只跟着选中的走，鼠标扫过不换画；优先采用选人皮肤列表自带的原画（支持臻彩独立原画）
            match crate::champ::locked(board) {
                Some(m) => {
                    let chosen = m.skin.max(m.champion * 1000);
                    if let Some(path) = carousel_splash(&model.skins, chosen) {
                        list.push(path);
                    }
                    list.push(art::splash(model, chosen));
                }
                None if board.form == Form::Grid => list.extend(model.selected().map(|c| art::splash(model, c * 1000))),
                None => {}
            }
            list.push(art::map(model.session.as_ref().map_or(11, |_| if model.game_mode() == "CLASSIC" { 11 } else { 12 })));
        } else {
            let mine = model.eog.as_ref().filter(|_| model.phase == Phase::EndOfGame).map(|e| e.local_player.champion_id);
            if let Some(champion) = mine.filter(|&c| c > 0) {
                list.push(art::splash(model, champion * 1000));
            }
            list.push(art::splash(model, model.backdrop));
            list.push(art::map(11));
        }
        list.retain(|p| !p.is_empty());
        list
    }

    fn refresh(&mut self, cx: &Context<Self>) {
        let store = self.store.read(cx);
        for path in Self::wanted(store) {
            match store.look(&path) {
                Look::Ready(image) => {
                    if self.shown.as_ref().is_none_or(|s| s.0 != path) {
                        self.before = self.shown.take().map(|s| s.1);
                        store.pin(path.clone());
                        self.shown = Some((path, image));
                        self.turn += 1;
                    }
                    return;
                }
                // 还在取：先留着现在这张，不闪黑
                Look::Loading => return,
                Look::Missing => {}
            }
        }
    }
}

/// 从选人皮肤列表里找原画路径：优先匹配炫彩/臻彩自带的独立原画，没有再退回母皮肤。
fn carousel_splash(skins: &[lcu::types::CarouselSkin], selected: i64) -> Option<String> {
    for skin in skins {
        if skin.id == selected {
            return (!skin.splash_path.is_empty()).then(|| skin.splash_path.clone());
        }
        if let Some(child) = skin.child_skins.iter().find(|c| c.id == selected) {
            if !child.splash_path.is_empty() {
                return Some(child.splash_path.clone());
            }
            if !skin.splash_path.is_empty() {
                return Some(skin.splash_path.clone());
            }
        }
    }
    None
}

/// 自下而上（0 度）等方向的一层暗部。
fn shade(angle: f32, strong: f32, reach: f32) -> impl IntoElement {
    div().absolute().inset_0().bg(linear_gradient(
        angle,
        linear_color_stop(alpha(ink0(), strong), 0.),
        linear_color_stop(alpha(ink0(), 0.), reach),
    ))
}

/// 选人时两侧名单底下的暗部。
fn flank(right: bool) -> impl IntoElement {
    let base = div().absolute().top_0().bottom_0().w(relative(0.36));
    let base = if right { base.right_0() } else { base.left_0() };
    base.bg(linear_gradient(
        if right { 270. } else { 90. },
        linear_color_stop(alpha(ink0(), 0.9), 0.25),
        linear_color_stop(alpha(ink0(), 0.), 1.),
    ))
}

/// 锁定英雄时的一道斜光，半秒，只播一次。
fn sweep(turn: usize) -> impl IntoElement {
    div().absolute().inset_0().with_animation(
        ("sweep", turn),
        Animation::new(Duration::from_millis(520)).with_easing(ease_out_quint()).with_max_fps(60.),
        |d, t| {
            if t >= 1. {
                return d;
            }
            d.child(
                canvas(
                    |_, _, _| (),
                    move |b, _, window, _| {
                        let wide = b.size.width * 0.3;
                        let lean = b.size.height * 0.2;
                        let x = b.left() - wide - lean + (b.size.width + wide + lean) * t;
                        let mut p = PathBuilder::fill();
                        p.move_to(point(x + lean, b.top()));
                        p.line_to(point(x + lean + wide, b.top()));
                        p.line_to(point(x + wide, b.bottom()));
                        p.line_to(point(x, b.bottom()));
                        p.close();
                        if let Ok(p) = p.build() {
                            let edge = alpha(gold_hi(), 0.55 * (1. - t));
                            window.paint_path(
                                p,
                                linear_gradient(90., linear_color_stop(alpha(gold(), 0.), 0.), linear_color_stop(edge, 1.)),
                            );
                        }
                    },
                )
                .size_full(),
            )
        },
    )
}

impl Render for Stage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(cx);
        // 结算页上面压着整张数据表
        let (_, selecting, dim, locked) = self.mood(cx);
        if locked && !self.locked {
            self.sweeps += 1;
        }
        self.locked = locked;
        let base = div().absolute().inset_0().overflow_hidden().bg(linear_gradient(
            200.,
            linear_color_stop(ink2(), 0.),
            linear_color_stop(ink0(), 0.7),
        ));
        let Some((_, image)) = &self.shown else { return base.into_any_element() };
        let frame = || div().absolute().inset_0();
        base.children(self.before.clone().map(|i| frame().child(cover(i))))
            .child(frame().child(cover(image.clone())).with_animation(
                ("stage", self.turn),
                Animation::new(Duration::from_millis(260)).with_easing(ease_out_quint()).with_max_fps(60.),
                |d, t| d.opacity(t),
            ))
            .map(|d| match () {
                // 格子和卡片是主角，画面压得很暗；锁定后只压四边，两侧要看得清名字
                _ if selecting && !locked => d.child(div().absolute().inset_0().bg(alpha(ink0(), 0.84))),
                _ if selecting => {
                    d.child(shade(180., 0.9, 0.24)).child(shade(0., 0.96, 0.5)).child(flank(false)).child(flank(true))
                }
                _ if dim => d.child(div().absolute().inset_0().bg(alpha(ink0(), 0.35))).child(shade(180., 0.8, 0.35)),
                _ if self.quiet => d.child(div().absolute().inset_0().bg(alpha(ink0(), 0.9))),
                _ => d.child(shade(180., 0.7, 0.2)).child(shade(0., 0.96, 0.62)).child(shade(90., 0.6, 0.5)),
            })
            .when(locked, |d| d.child(sweep(self.sweeps)))
            .into_any_element()
    }
}
