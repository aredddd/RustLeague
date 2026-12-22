//! 符文页编辑浮层。

use flow::{
    Intent, OpKey, OpState,
    runes::{RuneDraft, main_rows, shard_rows},
};
use gpui::{Context, Entity, EventEmitter, IntoElement, Render, SharedString, Window, div, prelude::*, px};

use crate::{input::TextInput, store::Store, theme::*, widgets::*};

pub struct Closed;

pub struct RuneEditor {
    store: Entity<Store>,
    draft: RuneDraft,
    name: Entity<TextInput>,
    /// 鼠标停在哪个符文上，底部显示它的说明
    hint: Option<i64>,
    saving: bool,
}

impl EventEmitter<Closed> for RuneEditor {}

impl RuneEditor {
    /// `page` 为 0 表示以当前页为模板新建。
    pub fn new(store: Entity<Store>, page: i64, cx: &mut Context<Self>) -> Self {
        let model = &store.read(cx).model;
        let from = model.pages.iter().find(|p| p.id == page).or(model.current_page());
        let mut draft = from.map(RuneDraft::from_page).unwrap_or_default();
        if draft.primary == 0
            && let Some(first) = model.styles.first()
        {
            draft.set_primary(&model.styles, first.id);
        }
        draft.page_id = page;
        if page == 0 {
            draft.name = "新符文页".into();
            draft.dirty = true;
        }
        let name = cx.new(|cx| TextInput::new("符文页名称", cx));
        let text = draft.name.clone();
        name.update(cx, |n, cx| n.set_text(text, cx));
        cx.observe(&store, |this, store, cx| {
            if this.saving {
                match store.read(cx).model.ops.state(OpKey::SavePage) {
                    Some(OpState::Done) => cx.emit(Closed),
                    Some(OpState::Failed(_)) => this.saving = false,
                    _ => {}
                }
            }
            cx.notify();
        })
        .detach();
        Self { store, draft, name, hint: None, saving: false }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.draft.name = self.name.read(cx).text().trim().to_string();
        if self.draft.name.is_empty() {
            self.draft.name = "未命名".into();
        }
        self.saving = true;
        let draft = self.draft.clone();
        self.store.update(cx, |s, cx| s.act(Intent::SavePage(draft), cx));
    }

    fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut RuneDraft, &[lcu::types::PerkStyle])) {
        let store = self.store.read(cx);
        f(&mut self.draft, &store.model.styles);
        cx.notify();
    }

    fn styles(&self, secondary: bool, cx: &Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let model = &store.model;
        let allowed =
            model.styles.iter().find(|s| s.id == self.draft.primary).map(|s| s.allowed_sub_styles.clone()).unwrap_or_default();
        let current = if secondary { self.draft.sub } else { self.draft.primary };
        row().gap(px(6.)).children(model.styles.iter().filter(|s| !secondary || allowed.contains(&s.id)).map(|s| {
            let (id, on) = (s.id, s.id == current);
            row()
                .id((if secondary { "sub" } else { "primary" }, id as u64))
                .h(px(34.))
                .px(px(8.))
                .gap(px(6.))
                .rounded(RADIUS_S)
                .cursor_pointer()
                .when(on, |d| d.bg(ink3()))
                .when(!on, |d| d.opacity(0.55).hover(|s| s.opacity(1.)))
                .child(div().size(px(20.)).children(store.picture(&s.icon_path).map(|i| gpui::img(i).size_full())))
                .when(on, |d| d.child(bold(s.name.clone(), px(16.))))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit(cx, |d, styles| if secondary { d.set_sub(styles, id) } else { d.set_primary(styles, id) })
                }))
        }))
    }

    /// 一行可选符文。
    fn perks(
        &self,
        key: &'static str,
        row_index: usize,
        perks: &[i64],
        size: f32,
        chosen: impl Fn(i64) -> bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let store = self.store.read(cx);
        row().justify_between().children(perks.iter().map(|&id| {
            let on = chosen(id);
            let cell: SharedString = format!("{key}-{row_index}-{id}").into();
            row()
                .id(cell)
                .flex_1()
                .justify_center()
                .cursor_pointer()
                .child(
                    div()
                        .p(px(3.))
                        .rounded_full()
                        .border_2()
                        .border_color(alpha(gold(), if on { 1. } else { 0. }))
                        .when(!on, |d| d.opacity(0.38).hover(|s| s.opacity(0.85)))
                        .child(perk(store, id, px(size)).rounded_full()),
                )
                .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                    this.hint = over.then_some(id);
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit(cx, |d, styles| match key {
                        "main" => d.pick_main(styles, id),
                        "second" => d.pick_second(styles, id),
                        _ => d.pick_shard(row_index, id),
                    })
                }))
        }))
    }
}

/// 客户端给的说明带有 HTML 标签，去掉标签只留文字。
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in text.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

impl Render for RuneEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let model = &self.store.read(cx).model;
        let d = &self.draft;
        let main = main_rows(&model.styles, d.primary);
        let second = main_rows(&model.styles, d.sub);
        let shards = shard_rows(&model.styles, d.primary);
        let focus = self.hint.or(Some(d.main[0]).filter(|&p| p > 0));
        let hint = focus.and_then(|id| model.perks.get(&id)).map(|p| (p.name.clone(), plain(&p.short_desc)));
        let deletable = model.pages.iter().any(|p| p.id == d.page_id && p.is_deletable);
        let left = (4 - d.main.iter().filter(|&&p| p > 0).count())
            + (2 - d.second.len())
            + (3 - d.shards.iter().filter(|&&p| p > 0).count());
        let (complete, page_id) = (d.complete(), d.page_id);

        let head = row()
            .gap(GAP)
            .child(bold(if page_id > 0 { "编辑符文页" } else { "新建符文页" }, size::TITLE))
            .child(row().w(px(260.)).h(px(34.)).px(px(12.)).rounded(RADIUS_S).bg(ink2()).child(self.name.clone()))
            .child(div().flex_1())
            .when(left > 0, |r| r.child(note(format!("还差 {left} 个没选")).text_color(warn())))
            .when(deletable, |r| {
                r.child(button(
                    "delete",
                    "删除",
                    Tone::Quiet,
                    Some(Box::new(cx.listener(move |this, _, _, cx| {
                        this.store.update(cx, |s, cx| s.act(Intent::DeletePage(page_id), cx));
                        cx.emit(Closed);
                    }))),
                ))
            })
            .child(button("cancel", "取消", Tone::Outline, Some(Box::new(cx.listener(|_, _, _, cx| cx.emit(Closed))))))
            .child(button(
                "save",
                if self.saving { "正在保存…" } else { "保存并使用" },
                Tone::Gold,
                (complete && !self.saving).then(|| Box::new(cx.listener(|this, _, _, cx| this.save(cx))) as Click),
            ));

        let main_col =
            col().flex_1().justify_between().child(col().gap(px(8.)).child(note("主系")).child(self.styles(false, cx))).children(
                main.iter().enumerate().map(|(i, r)| {
                    let chosen = d.main.get(i).copied().unwrap_or(0);
                    self.perks("main", i, r, if i == 0 { 62. } else { 44. }, move |p| p == chosen, cx)
                }),
            );
        let second_col = col()
            .flex_1()
            .gap(px(18.))
            .child(col().gap(px(8.)).child(note("副系，从不同行选两个")).child(self.styles(true, cx)))
            .children(
                second.iter().enumerate().skip(1).map(|(i, r)| self.perks("second", i, r, 34., |p| d.second.contains(&p), cx)),
            )
            .child(div().h(px(1.)).bg(ink3()))
            .children(shards.iter().enumerate().map(|(i, r)| {
                let chosen = d.shards[i.min(2)];
                self.perks("shard", i, r, 24., move |p| p == chosen, cx)
            }));

        // 让出倒计时那一行，改符文时也要看得见还剩几秒
        div()
            .absolute()
            .inset_0()
            .pt(crate::champ::HEAD)
            .flex()
            .items_center()
            .justify_center()
            .bg(alpha(ink0(), 0.78))
            .occlude()
            .child(enter(
                "rune-editor",
                col()
                    .w(px(980.))
                    .p(px(28.))
                    .gap(px(22.))
                    .rounded(RADIUS)
                    .bg(ink1())
                    .border_t_2()
                    .border_color(gold())
                    .child(head)
                    .child(div().flex().gap(px(48.)).child(main_col).child(second_col))
                    .child(row().h(px(48.)).gap(px(14.)).items_start().children(hint.map(|(name, text)| {
                        row()
                            .items_start()
                            .gap(px(14.))
                            .child(bold(name, px(17.)).flex_none())
                            .child(div().flex_1().text_size(px(13.)).line_height(px(20.)).text_color(fog()).child(text))
                    }))),
            ))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn strips_markup() {
        assert_eq!(super::plain("造成<font color='#fff'>伤害</font><br>并加速"), "造成伤害并加速");
    }
}
