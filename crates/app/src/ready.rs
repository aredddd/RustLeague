//! 就位确认浮层。必须由用户自己点，没有任何自动接受。

use std::time::Duration;

use flow::{Intent, OpState};
use gpui::{Animation, AnimationExt, Context, Entity, IntoElement, Render, SharedString, Window, div, prelude::*, px, relative};

use crate::{store::Store, text, theme::*, widgets::*};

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
            ("Accepted", _) => ("已接受，等其他人", celadon()),
            ("Declined", _) => ("已拒绝", mist()),
            (_, Some(OpState::InFlight { .. })) => ("正在发送…", paper()),
            (_, Some(OpState::Checking { .. })) => ("没收到结果，正在核对…", ochre()),
            _ => ("找到对局", paper_hi()),
        };
        let open = ready.player_response == "None"
            && !matches!(state, Some(OpState::InFlight { .. } | OpState::Checking { .. } | OpState::Done));
        let bar = div().h_full().rounded_full().bg(tint).with_animation(
            SharedString::from(format!("ready-{:?}", model.ready_key())),
            Animation::new(Duration::from_millis(left as u64)).with_max_fps(60.),
            move |d, t| d.w(relative((left / WINDOW_MS * (1. - t)).clamp(0., 1.))),
        );
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(alpha(ink0(), 0.92))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(enter(
                "ready",
                col()
                    .items_center()
                    .gap(px(18.))
                    .child(div().text_size(size::LEAD).text_color(fog()).child(queue))
                    .child(display(title, px(88.)).text_color(tint))
                    .child(row().justify_center().w(px(560.)).h(px(4.)).rounded_full().bg(ink2()).child(bar))
                    .child(row().pt(px(26.)).gap(px(16.)).h(px(98.)).when(open, |d| {
                        d.child(
                            hero_button("accept", "接受对局", Tone::Paper, Some(self.act(Intent::Accept)))
                                .h(px(72.))
                                .px(px(72.))
                                .text_size(px(32.)),
                        )
                        .child(hero_button("decline", "拒绝", Tone::Quiet, Some(self.act(Intent::Decline))).h(px(72.)))
                    })),
            ))
            .into_any_element()
    }
}
