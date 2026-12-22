//! 聊天框：选人房间和好友私聊共用。

use flow::Intent;
use gpui::{Context, Entity, IntoElement, Render, ScrollHandle, Subscription, Window, div, prelude::*, px};

use crate::{
    input::{InputEvent, TextInput},
    store::Store,
    theme::*,
    widgets::*,
};

pub struct ChatBox {
    store: Entity<Store>,
    input: Entity<TextInput>,
    /// 空表示当前选人房间
    target: Option<String>,
    scroll: ScrollHandle,
    seen: usize,
    _watch: [Subscription; 2],
}

impl ChatBox {
    pub fn room(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        Self::new(store, None, "和队友说点什么，回车发送", cx)
    }

    pub fn direct(store: Entity<Store>, target: String, cx: &mut Context<Self>) -> Self {
        Self::new(store, Some(target), "回车发送", cx)
    }

    fn new(store: Entity<Store>, target: Option<String>, hint: &'static str, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new(hint, cx));
        let watch = [
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe(&input, |this: &mut Self, _, event, cx| {
                if *event == InputEvent::Submit {
                    this.send(cx);
                }
            }),
        ];
        Self { store, input, target, scroll: ScrollHandle::new(), seen: 0, _watch: watch }
    }

    fn conversation(&self, cx: &Context<Self>) -> Option<String> {
        self.target.clone().or_else(|| self.store.read(cx).model.room_id().cloned())
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let body = self.input.read(cx).text().trim().to_string();
        let Some(conversation) = self.conversation(cx).filter(|_| !body.is_empty()) else { return };
        self.store.update(cx, |s, cx| s.act(Intent::Chat { conversation, body }, cx));
        self.input.update(cx, |i, cx| i.set_text("", cx));
    }
}

impl Render for ChatBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let conversation = self.conversation(cx);
        let model = &self.store.read(cx).model;
        let empty = Vec::new();
        let messages = conversation.as_ref().and_then(|c| model.messages.get(c)).unwrap_or(&empty);
        let shown: Vec<_> =
            messages.iter().filter(|m| matches!(m.kind.as_str(), "chat" | "groupchat") && !m.body.is_empty()).collect();
        let name = |id: i64| -> String {
            let ally = model
                .board
                .iter()
                .flat_map(|b| &b.allies)
                .zip(model.session.iter().flat_map(|s| &s.my_team))
                .find(|(_, m)| m.summoner_id == id && id != 0);
            match ally {
                Some((seat, _)) if seat.name.is_empty() => format!("{} 楼", seat.floor),
                Some((seat, _)) => seat.name.clone(),
                None => {
                    model.friends.iter().find(|f| f.summoner_id == id).map_or("队友".into(), |f| f.display_name().to_string())
                }
            }
        };
        let lines: Vec<_> = shown
            .iter()
            .map(|m| {
                let mine = model.is_mine(m);
                div()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(110.))
                            .truncate()
                            .text_color(if mine { paper() } else { celadon() })
                            .child(if mine { "我".into() } else { name(m.from_summoner_id) }),
                    )
                    .child(div().flex_1().min_w_0().text_color(if mine { paper() } else { fog() }).child(m.body.clone()))
            })
            .collect();
        if lines.len() != self.seen {
            self.seen = lines.len();
            self.scroll.scroll_to_bottom();
        }
        col()
            .size_full()
            .gap(px(8.))
            .child(
                col()
                    .id("messages")
                    .flex_1()
                    .min_h_0()
                    .gap(px(3.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .when(lines.is_empty(), |d| {
                        d.child(note(if conversation.is_some() { "还没有消息" } else { "正在进入聊天室…" }))
                    })
                    .children(lines),
            )
            .child(
                row()
                    .h(px(32.))
                    .flex_none()
                    .px(px(10.))
                    .rounded(RADIUS_S)
                    .bg(ink2())
                    .text_size(px(13.))
                    .child(self.input.clone()),
            )
    }
}
