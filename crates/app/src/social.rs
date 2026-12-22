//! 右侧好友栏：邀请、好友列表、私聊。

use flow::{Intent, OpKey};
use gpui::{AnyElement, Context, Entity, Focusable, IntoElement, Render, Window, div, prelude::*, px};
use lcu::types::Friend;

use crate::{
    chat::ChatBox,
    icons::{Icon, icon_button},
    input::TextInput,
    store::Store,
    text,
    theme::*,
    widgets::*,
};

pub const WIDTH: f32 = 284.;

pub struct Social {
    store: Entity<Store>,
    filter: Entity<TextInput>,
    pub chat: Option<(String, Entity<ChatBox>)>,
    show_offline: bool,
}

impl Social {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| TextInput::new("找好友", cx));
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        cx.observe(&filter, |_, _, cx| cx.notify()).detach();
        Self { store, filter, chat: None, show_offline: false }
    }

    fn act(&self, intent: Intent) -> Click {
        let store = self.store.clone();
        Box::new(move |_, _, cx| {
            cx.stop_propagation();
            store.update(cx, |s, cx| s.act(intent.clone(), cx))
        })
    }

    pub fn open(&mut self, id: String, cx: &mut Context<Self>) {
        let chat = cx.new(|cx| ChatBox::direct(self.store.clone(), id.clone(), cx));
        self.store.update(cx, |s, cx| s.act(Intent::OpenChat(id.clone()), cx));
        self.chat = Some((id, chat));
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.chat = None;
        self.store.update(cx, |s, cx| s.act(Intent::CloseChat, cx));
        cx.notify();
    }

    fn friend(&self, f: &Friend, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let (state, free) = text::presence(&f.availability, f.lol("gameStatus"));
        let offline = f.availability == "offline" || f.availability == "mobile";
        let unread = model.unread.get(&f.id).copied().unwrap_or(0);
        let champion_id: i64 = f.lol("championId").parse().unwrap_or(0);
        let state = match model.champion_name(champion_id) {
            c if state == "游戏中" && !c.is_empty() => format!("{state}，{c}"),
            _ => state.to_string(),
        };
        let invited = model.lobby.as_ref().is_some_and(|l| {
            l.members.iter().any(|m| m.summoner_id == f.summoner_id)
                || l.invitations.iter().any(|i| i.to_summoner_id == f.summoner_id && i.state == "Pending")
        });
        let can_invite =
            free && !invited && f.summoner_id > 0 && model.lobby.as_ref().is_some_and(|l| l.local_member.allowed_invite_others);
        let (id, summoner) = (f.id.clone(), f.summoner_id);
        row()
            .id(gpui::SharedString::from(format!("friend-{id}")))
            .group("friend")
            .h(px(46.))
            .flex_none()
            .px(px(8.))
            .gap(px(10.))
            .rounded(RADIUS_S)
            .cursor_pointer()
            .hover(|s| s.bg(ink2()))
            .when(offline, |d| d.opacity(0.45))
            .child(div().relative().child(pic(store.profile_icon(f.icon), f.display_name(), px(32.), px(16.))).when(
                !offline,
                |d| {
                    d.child(
                        div()
                            .absolute()
                            .right_0()
                            .bottom_0()
                            .size(px(10.))
                            .rounded_full()
                            .border_2()
                            .border_color(ink1())
                            .bg(if free { ally() } else { warn() }),
                    )
                },
            ))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_size(px(13.)).child(if f.note.is_empty() {
                        f.display_name().to_string()
                    } else {
                        format!("{}（{}）", f.display_name(), f.note)
                    }))
                    .child(note(state).text_size(px(11.)).truncate()),
            )
            .when(unread > 0, |d| {
                d.child(
                    row()
                        .justify_center()
                        .min_w(px(18.))
                        .h(px(18.))
                        .px(px(5.))
                        .rounded_full()
                        .bg(foe())
                        .text_size(px(11.))
                        .text_color(snow_hi())
                        .child(unread.to_string()),
                )
            })
            .when(can_invite, |d| {
                let click = (!model.ops.busy(OpKey::Invite(summoner))).then(|| self.act(Intent::InviteFriend(summoner)));
                d.child(div().invisible().group_hover("friend", |s| s.visible()).child(
                    button(("invite", summoner as u64), "邀请", Tone::Gold, click).h(px(24.)).px(px(9.)).text_size(size::TINY),
                ))
            })
            .on_click(cx.listener(move |this, _, _, cx| this.open(id.clone(), cx)))
    }

    fn invites(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let model = &self.store.read(cx).model;
        let busy = model.ops.busy(OpKey::AnswerInvite);
        model
            .invites
            .iter()
            .map(|i| {
                let name = model
                    .friends
                    .iter()
                    .find(|f| f.summoner_id == i.from_summoner_id)
                    .map(|f| f.display_name().to_string())
                    .or_else(|| model.summoners.get(&i.from_summoner_id).map(|s| s.name().to_string()))
                    .unwrap_or(i.from_summoner_name.clone());
                let answer =
                    |accept: bool| (!busy).then(|| self.act(Intent::AnswerInvite { id: i.invitation_id.clone(), accept }));
                enter(
                    gpui::SharedString::from(format!("invite-{}", i.invitation_id)),
                    col()
                        .p(px(14.))
                        .gap(px(10.))
                        .rounded(RADIUS)
                        .bg(ink2())
                        .border_1()
                        .border_color(alpha(warn(), 0.6))
                        .child(
                            col()
                                .gap(px(2.))
                                .child(bold(name, px(18.)).truncate())
                                .child(note(format!("邀请你玩{}", text::queue(i.game_config.queue_id)))),
                        )
                        .child(
                            row()
                                .gap(px(8.))
                                .child(
                                    icon_button(
                                        gpui::SharedString::from(format!("yes-{}", i.invitation_id)),
                                        Icon::Yes,
                                        "加入",
                                        Tone::Gold,
                                        px(44.),
                                        answer(true).filter(|_| i.can_accept_invitation),
                                    )
                                    .flex_1(),
                                )
                                .child(
                                    icon_button(
                                        gpui::SharedString::from(format!("no-{}", i.invitation_id)),
                                        Icon::No,
                                        "拒绝",
                                        Tone::Outline,
                                        px(44.),
                                        answer(false),
                                    )
                                    .flex_1(),
                                ),
                        ),
                )
            })
            .collect()
    }
}

impl Render for Social {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.store.read(cx).seeking {
            self.store.update(cx, |s, _| s.seeking = false);
            let focus = self.filter.focus_handle(cx);
            window.focus(&focus, cx);
        }
        let query = self.filter.read(cx).text().trim().to_lowercase();
        let model = &self.store.read(cx).model;
        let mut friends: Vec<&Friend> = model
            .friends
            .iter()
            .filter(|f| {
                query.is_empty() || f.display_name().to_lowercase().contains(&query) || f.note.to_lowercase().contains(&query)
            })
            .collect();
        let order = |f: &Friend| match f.availability.as_str() {
            "offline" => 3,
            "mobile" => 2,
            _ if text::presence(&f.availability, f.lol("gameStatus")).1 => 0,
            _ => 1,
        };
        friends.sort_by(|a, b| order(a).cmp(&order(b)).then_with(|| a.display_name().cmp(b.display_name())));
        let split = friends.iter().position(|f| order(f) >= 2).unwrap_or(friends.len());
        let (online, offline) = friends.split_at(split);
        let show_offline = self.show_offline || !query.is_empty();
        let online_count = online.len();
        let online: Vec<_> = online.iter().map(|f| self.friend(f, cx)).collect();
        let hidden = offline.len();
        let offline: Vec<_> = if show_offline { offline.iter().map(|f| self.friend(f, cx)).collect() } else { Vec::new() };
        let chat = self.chat.as_ref().map(|(id, chat)| {
            let name = model.friends.iter().find(|f| f.id == *id).map_or("好友".to_string(), |f| f.display_name().to_string());
            // 放在好友栏内部：不遮住大厅，也不会跟着列表滚走
            col()
                .h(px((f32::from(window.viewport_size().height) * 0.42).clamp(240., 420.)))
                .flex_none()
                .p(px(12.))
                .gap(px(8.))
                .rounded(RADIUS)
                .bg(ink0())
                .child(
                    row().child(bold(name, px(18.)).flex_1().truncate()).child(
                        button("close-chat", "收起", Tone::Quiet, Some(Box::new(cx.listener(|this, _, _, cx| this.close(cx)))))
                            .h(px(24.))
                            .px(px(8.))
                            .text_size(size::TINY),
                    ),
                )
                .child(div().flex_1().min_h_0().child(chat.clone()))
        });
        col()
            .w(px(WIDTH))
            .h_full()
            .flex_none()
            .bg(glass())
            .p(px(12.))
            .gap(px(10.))
            .children(self.invites(cx))
            .child(row().px(px(8.)).pt(px(4.)).child(bold("好友", px(19.)).flex_1()).child(note(format!("{online_count} 在线"))))
            .child(
                row()
                    .h(px(32.))
                    .flex_none()
                    .px(px(10.))
                    .rounded(RADIUS_S)
                    .bg(ink2())
                    .text_size(px(13.))
                    .child(self.filter.clone()),
            )
            .child(col().id("friends").flex_1().min_h_0().overflow_y_scroll().children(online).when(hidden > 0, |d| {
                d.child(
                    div()
                        .id("offline")
                        .px(px(8.))
                        .py(px(10.))
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.7))
                        .child(note(format!("{} 离线 {hidden}", if show_offline { "▾" } else { "▸" })))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_offline = !this.show_offline;
                            cx.notify();
                        })),
                )
                .children(offline)
            }))
            .children(chat)
    }
}
