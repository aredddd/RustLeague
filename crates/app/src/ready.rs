//! 就位确认浮层。必须由用户自己点，没有任何自动接受。

use std::time::Duration;

use flow::{Intent, OpState};
use gpui::{
    Animation, AnimationExt, Context, Entity, IntoElement, Render, SharedString, Window, div, ease_out_quint, prelude::*, px,
    relative,
};

use crate::{
    art,
    store::{Look, Store},
    text,
    theme::*,
    widgets::*,
};

/// 官方没有公开确认时长，这里按常见的 12 秒画进度；到点不会禁用按钮，以后台为准。
const WINDOW_MS: f32 = 12_000.;

pub struct ReadyCheck {
    store: Entity<Store>,
}

impl ReadyCheck {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self { store }
    }

    pub fn visible(store: &Store) -> bool {
        store.model.ready.as_ref().is_some_and(|r| r.state == "InProgress")
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| store.update(cx, |s, cx| s.act(intent.clone(), cx)))
    }
}

impl Render for ReadyCheck {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let Some(ready) = model.ready.as_ref().filter(|_| Self::visible(store)) else { return div().into_any_element() };
        let queue = model.lobby.as_ref().map_or("", |l| text::queue(l.game_config.queue_id));
        let passed = ready.timer.max(0.) as f32 * 1000. + store.now().saturating_sub(model.ready_at) as f32;
        let left = (WINDOW_MS - passed).max(1.);
        let state = model.ops.state(model.ready_key());
        let (title, tint) = match (ready.player_response.as_str(), state) {
            ("Accepted", _) => ("已接受，等其他人", ally()),
            ("Declined", _) => ("已拒绝", mist()),
            (_, Some(OpState::InFlight { .. })) => ("正在发送…", snow()),
            (_, Some(OpState::Checking { .. })) => ("没收到结果，正在核对…", warn()),
            _ => ("找到对局", snow_hi()),
        };
        let open = ready.player_response == "None"
            && !matches!(state, Some(OpState::InFlight { .. } | OpState::Checking { .. } | OpState::Done));
        let bar = div().h_full().rounded_full().bg(tint).with_animation(
            SharedString::from(format!("ready-{:?}", model.ready_key())),
            Animation::new(Duration::from_millis(left as u64)).with_max_fps(60.),
            move |d, t| d.w(relative((left / WINDOW_MS * (1. - t)).clamp(0., 1.))),
        );
        let config = model.lobby.as_ref().map(|l| &l.game_config);
        let paths = config.map(|c| art::mode(c.queue_id, &c.game_mode, c.map_id)).unwrap_or_else(|| art::mode(0, "", 11));
        let art = match store.poster(&paths) {
            Look::Ready(image) => Some(image),
            _ => None,
        };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(alpha(ink0(), 0.86))
            .flex()
            .flex_col()
            .justify_center()
            .child(
                // 横贯窗口的一条画面，从中线向上下展开
                div()
                    .relative()
                    .w_full()
                    .overflow_hidden()
                    .border_t_2()
                    .border_b_2()
                    .border_color(alpha(gold(), if open { 0.9 } else { 0.3 }))
                    .bg(ink1())
                    .children(art.map(cover))
                    .child(div().absolute().inset_0().bg(alpha(ink0(), 0.28)))
                    .child(fade_up(ink0(), 0., 0.7))
                    .child(
                        col()
                            .absolute()
                            .inset_0()
                            .items_center()
                            .justify_center()
                            .gap(px(16.))
                            .child(bold(queue, px(18.)))
                            .child(loud(title, px(104.)).text_color(tint))
                            .child(row().justify_center().w(px(560.)).h(px(4.)).rounded_full().bg(alpha(fog(), 0.25)).child(bar))
                            .child(row().pt(px(18.)).gap(px(16.)).h(px(100.)).when(open, |d| {
                                d.child(
                                    hero_button("accept", "接受对局", Tone::Gold, Some(self.act(Intent::Accept)))
                                        .w(px(320.))
                                        .h(px(80.))
                                        .text_size(px(38.)),
                                )
                                .child(
                                    hero_button("decline", "拒绝", Tone::Quiet, Some(self.act(Intent::Decline)))
                                        .w(px(150.))
                                        .h(px(80.)),
                                )
                            })),
                    )
                    .with_animation("ready", Animation::new(Duration::from_millis(280)).with_easing(ease_out_quint()), |d, t| {
                        d.h(px(440. * t))
                    }),
            )
            .into_any_element()
    }
}
