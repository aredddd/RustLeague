//! 聊天框：选人房间和好友私聊共用。

use flow::{Intent, OpKey, OpState};
use gpui::{Context, Entity, IntoElement, Render, ScrollHandle, SharedString, Subscription, Window, div, prelude::*, px};

use crate::{
    input::{InputEvent, TextInput},
    store::Store,
    theme::*,
    widgets::*,
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum ChatTarget {
    Direct(String),
    ChampSelect,
    Lobby,
    PostGame,
}

pub struct ChatBox {
    store: Entity<Store>,
    pub input: Entity<TextInput>,
    target: ChatTarget,
    scroll: ScrollHandle,
    seen: usize,
    lines: Vec<(bool, SharedString, SharedString)>,
    /// 已发出、还没有结果的那句
    sending: Option<(OpKey, String)>,
    _watch: [Subscription; 2],
}

impl ChatBox {
    pub fn room(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        Self::new(store, ChatTarget::ChampSelect, "发消息", cx)
    }

    pub fn lobby(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        Self::new(store, ChatTarget::Lobby, "队内发言", cx)
    }

    pub fn postgame(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        Self::new(store, ChatTarget::PostGame, "赛后发言", cx)
    }

    pub fn direct(store: Entity<Store>, target: String, cx: &mut Context<Self>) -> Self {
        Self::new(store, ChatTarget::Direct(target), "发消息", cx)
    }

    fn new(store: Entity<Store>, target: ChatTarget, hint: &'static str, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new(hint, cx));
        let watch = [
            // 选人时后台每秒都有消息，对话没变就不用重画
            cx.observe(&store, |this: &mut Self, _, cx| {
                this.settle(cx);
                let now = this.gather(cx);
                if now != this.lines {
                    this.lines = now;
                    cx.notify();
                }
            }),
            cx.subscribe(&input, |this: &mut Self, _, event, cx| {
                if *event == InputEvent::Submit {
                    this.send(cx);
                }
            }),
        ];
        let mut this =
            Self { store, input, target, scroll: ScrollHandle::new(), seen: 0, lines: vec![], sending: None, _watch: watch };
        this.lines = this.gather(cx);
        this
    }

    /// 要显示的每一句：是不是我说的、谁说的、内容。
    fn gather(&self, cx: &Context<Self>) -> Vec<(bool, SharedString, SharedString)> {
        let conversation = self.conversation(cx);
        let model = &self.store.read(cx).model;
        let Some(messages) = conversation.and_then(|c| model.messages.get(&c)) else { return vec![] };
        let name = |id: i64| -> String {
            let ally = model
                .board
                .iter()
                .flat_map(|b| &b.allies)
                .zip(model.session.iter().flat_map(|s| &s.my_team))
                .find(|(_, m)| m.summoner_id == id && id != 0);
            if let Some((seat, _)) = ally {
                return if seat.name.is_empty() { format!("{} 楼", seat.floor) } else { seat.name.clone() };
            }
            if id > 0
                && let Some(s) = model.summoners.get(&id).map(|s| s.name()).filter(|n| !n.is_empty())
            {
                return s.to_string();
            }
            if id > 0
                && let Some(m) = model
                    .lobby
                    .iter()
                    .flat_map(|l| l.members.iter().chain(&l.game_config.custom_team100).chain(&l.game_config.custom_team200))
                    .find(|m| m.summoner_id == id && !m.summoner_name.is_empty())
            {
                return m.summoner_name.clone();
            }
            if id > 0
                && let Some(p) = model
                    .eog
                    .iter()
                    .flat_map(|e| &e.teams)
                    .flat_map(|t| &t.players)
                    .find(|p| p.summoner_id == id && !p.display_name().is_empty())
            {
                return p.display_name().to_string();
            }
            model.friends.iter().find(|f| f.summoner_id == id).map_or("队友".into(), |f| f.display_name().to_string())
        };
        messages
            .iter()
            .filter(|m| matches!(m.kind.as_str(), "chat" | "groupchat") && !m.body.is_empty())
            .map(|m| {
                let mine = model.is_mine(m);
                (mine, if mine { "我".into() } else { name(m.from_summoner_id).into() }, m.body.clone().into())
            })
            .collect()
    }

    fn conversation(&self, cx: &Context<Self>) -> Option<String> {
        let model = &self.store.read(cx).model;
        match &self.target {
            ChatTarget::Direct(id) => Some(id.clone()),
            ChatTarget::ChampSelect => model.room_id().cloned(),
            ChatTarget::Lobby => model.lobby_chat_id().cloned(),
            ChatTarget::PostGame => model.postgame_chat_id().cloned(),
        }
    }

    pub fn send(&mut self, cx: &mut Context<Self>) {
        let body = self.input.read(cx).text().trim().to_string();
        let Some(conversation) = self.conversation(cx).filter(|_| !body.is_empty() && self.sending.is_none()) else { return };
        self.store.update(cx, |s, cx| s.act(Intent::Chat { conversation, body: body.clone() }, cx));
        let model = &self.store.read(cx).model;
        // 没连上时根本不会发，字留着
        if model.ops.busy(model.last_chat()) {
            self.sending = Some((model.last_chat(), body));
        }
    }

    /// 后台收下了才清空输入框；没发成就让字留着。
    fn settle(&mut self, cx: &mut Context<Self>) {
        let ops = &self.store.read(cx).model.ops;
        let Some((key, body)) = self.sending.take_if(|(key, _)| !ops.busy(*key)) else { return };
        if ops.state(key) == Some(&OpState::Done)
            && let Some(rest) = after_sent(&body, self.input.read(cx).text()).map(String::from)
        {
            self.input.update(cx, |i, cx| i.set_text(rest, cx));
        }
    }
}

/// 发成之后输入框该剩什么。等结果时又接着打的字要留下；整句改过就不动。
fn after_sent<'a>(sent: &str, now: &'a str) -> Option<&'a str> {
    now.trim_start().strip_prefix(sent).map(str::trim_start)
}

impl Render for ChatBox {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let room = self.target == ChatTarget::ChampSelect;
        let lines: Vec<_> = self
            .lines
            .iter()
            .map(|(mine, name, body)| {
                let (mine, name, body) = (*mine, name.clone(), body.clone());
                div()
                    .text_size(px(if room { 14. } else { 13. }))
                    .line_height(px(if room { 22. } else { 20. }))
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(
                        div().flex_none().max_w(px(110.)).truncate().text_color(if mine { snow() } else { ally() }).child(name),
                    )
                    .child(div().flex_1().min_w_0().text_color(if mine { snow() } else { fog() }).child(body))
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
                // 话少时贴着输入框，多了再滚动
                col().flex_1().min_h_0().when(room, |d| d.justify_end()).child(
                    col().id("messages").max_h_full().gap(px(3.)).overflow_y_scroll().track_scroll(&self.scroll).children(lines),
                ),
            )
            .child(
                row()
                    .h(px(if room { 42. } else { 32. }))
                    .flex_none()
                    .px(px(if room { 14. } else { 10. }))
                    .rounded(px(if room { 8. } else { 3. }))
                    .bg(ink2())
                    // 选人时压在原画上，要更沉一点
                    .when(room, |d| d.bg(alpha(ink0(), 0.8)).border_1().border_color(ink3()))
                    .text_size(px(if room { 14. } else { 13. }))
                    .child(self.input.clone()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_sent_part_is_cleared() {
        assert_eq!(after_sent("来一把", " 来一把 "), Some(""));
        assert_eq!(after_sent("来一把", "来一把 我打野"), Some("我打野"));
        assert_eq!(after_sent("来一把", "算了"), None);
    }
}
