//! 全部自绘的小控件，不用任何默认控件外观。

use std::{sync::Arc, time::Duration};

use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, Div, ElementId, FontWeight, IntoElement, ObjectFit, Pixels,
    RenderImage, Rgba, SharedString, Stateful, Window, div, ease_out_quint, img, linear_color_stop, linear_gradient, prelude::*,
    px, relative, rgb,
};

use crate::{
    store::{Look, Store},
    theme::*,
};

pub fn row() -> Div {
    div().flex().items_center()
}

pub fn col() -> Div {
    div().flex().flex_col()
}

/// 显示字体，用于标题、英雄名和数字。
pub fn display(text: impl Into<SharedString>, size: Pixels) -> Div {
    div().font_family(DISPLAY).text_size(size).line_height(relative(1.15)).child(text.into())
}

pub fn note(text: impl Into<SharedString>) -> Div {
    div().text_size(size::TINY).text_color(fog()).child(text.into())
}

pub fn panel() -> Div {
    div().bg(ink1()).rounded(RADIUS)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// 主操作：纸色实底
    Paper,
    /// 危险操作：朱砂实底
    Danger,
    /// 次要：描边
    Outline,
    /// 最弱：只有文字
    Quiet,
}

pub type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// 按钮。`click` 为空即不可点，会明显变灰。
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, tone: Tone, click: Option<Click>) -> Stateful<Div> {
    let on = click.is_some();
    let base = row()
        .id(id.into())
        .justify_center()
        .flex_none()
        .h(px(34.))
        .px(px(16.))
        .rounded(RADIUS_S)
        .text_size(size::BODY)
        .whitespace_nowrap()
        .child(label.into());
    let base = match (tone, on) {
        (Tone::Paper, true) => base.bg(paper()).text_color(ink0()).hover(|s| s.bg(paper_hi())).active(|s| s.opacity(0.8)),
        (Tone::Danger, true) => {
            base.bg(cinnabar()).text_color(paper_hi()).hover(|s| s.bg(cinnabar_hi())).active(|s| s.opacity(0.8))
        }
        (Tone::Outline, true) => base
            .border_1()
            .border_color(ink3())
            .text_color(paper())
            .hover(|s| s.bg(ink2()).border_color(mist()))
            .active(|s| s.opacity(0.8)),
        (Tone::Quiet, true) => base.text_color(fog()).hover(|s| s.bg(ink2()).text_color(paper())),
        (Tone::Quiet, false) => base.text_color(mist()),
        (_, false) => base.bg(ink2()).text_color(mist()),
    };
    match click {
        Some(f) => base.cursor_pointer().on_click(f),
        None => base.cursor_default(),
    }
}

/// 大号主按钮，用显示字体。
pub fn hero_button(id: impl Into<ElementId>, label: impl Into<SharedString>, tone: Tone, click: Option<Click>) -> Stateful<Div> {
    button(id, label, tone, click).h(px(56.)).px(px(34.)).rounded(RADIUS).font_family(DISPLAY).text_size(px(23.))
}

/// 可选中的小标签。
pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool, click: Click) -> Stateful<Div> {
    row()
        .id(id.into())
        .justify_center()
        .h(px(28.))
        .px(px(11.))
        .rounded(RADIUS_S)
        .text_size(px(13.))
        .whitespace_nowrap()
        .cursor_pointer()
        .map(
            |d| {
                if on {
                    d.bg(paper()).text_color(ink0())
                } else {
                    d.text_color(fog()).hover(|s| s.bg(ink2()).text_color(paper()))
                }
            },
        )
        .on_click(click)
        .child(label.into())
}

/// 方图；图没到时用素色占位，尺寸不跳动。
pub fn tile(image: Option<Arc<RenderImage>>, size: Pixels, radius: Pixels) -> Div {
    div()
        .relative()
        .size(size)
        .flex_none()
        .rounded(radius)
        .bg(ink2())
        .overflow_hidden()
        .children(image.map(|i| cover(i).rounded(radius)))
}

/// 缺图时的占位：一枚写着字的棋子，和整体的对弈主题一致，也看得出这里本来是什么。
pub fn stone(label: &str, side: Pixels, color: Rgba) -> Div {
    let letter: String = label.chars().find(|c| c.is_alphabetic()).map(String::from).unwrap_or_default();
    let ring = side * 0.7;
    div().size(side).flex_none().flex().items_center().justify_center().child(
        row()
            .justify_center()
            .size(ring)
            .rounded_full()
            .bg(alpha(ink0(), 0.55))
            .border(px((f32::from(side) / 42.).clamp(1., 2.5)))
            .border_color(alpha(color, 0.45))
            .text_color(alpha(color, 0.9))
            .font_family(DISPLAY)
            .text_size(ring * 0.5)
            .line_height(relative(1.))
            .child(letter),
    )
}

/// 带占位的方图。
pub fn pic(look: Look, label: &str, side: Pixels, radius: Pixels) -> Div {
    match look {
        Look::Ready(image) => tile(Some(image), side, radius),
        Look::Loading => tile(None, side, radius),
        Look::Missing => tile(None, side, radius).child(stone(label, side, fog())),
    }
}

/// 铺满父级（父级须是 `relative` 或 `absolute`）。绝对定位才能保证高度跟父级走，而不是跟图片比例走。
pub fn cover(image: Arc<RenderImage>) -> gpui::Img {
    img(image).absolute().top_0().left_0().size_full().object_fit(ObjectFit::Cover)
}

/// 铺满容器一侧的立绘：图片自己带圆角（父级裁剪只裁直角），再向另一侧淡出到底色。
/// `dim` 是额外压暗的程度，用来表示“只是预选”。
pub fn art(image: Arc<RenderImage>, bg: Rgba, width: Pixels, right: bool, dim: f32) -> Div {
    let picture = cover(image);
    let picture = if right { picture.rounded_r(RADIUS) } else { picture.rounded_l(RADIUS) };
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .w(width)
        .map(|d| if right { d.right_0() } else { d.left_0() })
        .child(picture)
        .child(div().absolute().inset_0().bg(alpha(bg, dim)))
        .child(div().absolute().inset_0().bg(linear_gradient(
            if right { 90. } else { 270. },
            linear_color_stop(bg, 0.0),
            linear_color_stop(alpha(bg, 0.0), 0.9),
        )))
}

pub fn fade_up(color: Rgba, from: f32, to: f32) -> Div {
    div().absolute().inset_0().bg(linear_gradient(0., linear_color_stop(color, from), linear_color_stop(alpha(color, 0.0), to)))
}

pub fn spell(store: &Store, id: i64, size: Pixels) -> Div {
    let found = store.model.spells.get(&id);
    pic(store.look(found.map_or("", |s| &s.icon_path)), found.map_or("技", |s| &s.name), size, RADIUS_S)
}

pub fn item(store: &Store, id: i64, size: Pixels) -> Div {
    if id == 0 {
        return tile(None, size, px(4.)).bg(alpha(ink0(), 0.6));
    }
    let found = store.model.items.get(&id);
    pic(store.look(found.map_or("", |s| &s.icon_path)), found.map_or("装", |s| &s.name), size, px(4.))
}

pub fn perk(store: &Store, id: i64, size: Pixels) -> Div {
    let found = store.model.perks.get(&id);
    let base = div().size(size).flex_none();
    match store.look(found.map_or("", |s| &s.icon_path)) {
        Look::Ready(i) => base.child(img(i).size_full()),
        Look::Loading => base,
        Look::Missing => base.child(stone(found.map_or("符", |s| &s.name), size, fog())),
    }
}

pub fn champion(store: &Store, id: i64, size: Pixels) -> Div {
    if id <= 0 {
        return tile(None, size, RADIUS_S);
    }
    let path = store.model.champions.get(&id).map_or("", |c| &c.square_portrait_path);
    pic(store.look(path), store.model.champion_name(id), size, RADIUS_S)
}

/// 段位徽记。客户端没有稳定的公开取图路径（见 docs/feasibility.md），先试官方图，取不到就用同色棋子。
pub fn emblem(store: &Store, tier: &str, side: Pixels) -> Div {
    let tint = rgb(match tier {
        "IRON" => 0x8b8583,
        "BRONZE" => 0xb07a56,
        "SILVER" => 0xa9b4bc,
        "GOLD" => 0xd9ab55,
        "PLATINUM" => 0x6fb7b0,
        "EMERALD" => 0x5bbd84,
        "DIAMOND" => 0x86a4e0,
        "MASTER" => 0xb583d6,
        "GRANDMASTER" => 0xdc6a5b,
        "CHALLENGER" => 0xe9d08c,
        _ => 0x6c6a66,
    });
    // 徽记取段位名里最有辨识度的那个字
    let letter = crate::text::tier(tier).chars().nth(2).map(String::from).unwrap_or_default();
    let path = match tier {
        "" | "NONE" => String::new(),
        t => format!("/fe/lol-static-assets/images/ranked-emblem/emblem-{}.png", t.to_lowercase()),
    };
    match store.look(&path) {
        // 官方图是 1280×720，徽记只占正中一小块，放大后裁出来
        Look::Ready(i) => {
            let (w, h) = (side * 4.0, side * 2.25);
            div()
                .relative()
                .size(side)
                .flex_none()
                .overflow_hidden()
                .child(img(i).absolute().left((side - w) * 0.5).top((side - h) * 0.5).w(w).h(h).object_fit(ObjectFit::Contain))
        }
        _ => stone(&letter, side, tint),
    }
}

/// 入场：轻微上移加淡入，180 毫秒，只播一次。
pub fn enter(id: impl Into<ElementId>, element: Div) -> AnyElement {
    element
        .relative()
        .with_animation(id, Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()), |e, t| {
            e.opacity(t).top(px((1.0 - t) * 10.0))
        })
        .into_any_element()
}

/// 左侧网格放几列、每张多宽：窗口宽减去好友栏、右侧详情和边距，余下的平分，不留空条。
pub fn grid(window: &Window, side: f32, least: f32) -> (usize, f32) {
    let room = f32::from(window.viewport_size().width) - crate::social::WIDTH - side - 28. * 2. - 20.;
    let columns = (((room + 8.) / (least + 8.)) as usize).max(2);
    (columns, (room + 8.) / columns as f32 - 8.)
}

/// 整块内容读失败时的说明与重试。
pub fn failed(why: &str, retry: Click) -> AnyElement {
    col()
        .gap(px(10.))
        .child(div().text_color(cinnabar_hi()).child("读取失败"))
        .child(note(why.to_string()))
        .child(row().child(button("reload", "再试一次", Tone::Outline, Some(retry))))
        .into_any_element()
}

pub fn strong(d: Div) -> Div {
    d.font_weight(FontWeight::SEMIBOLD)
}

/// 细进度条，`value` 取 0 到 1。
pub fn meter(value: f32, color: Rgba) -> Div {
    div()
        .h(px(4.))
        .w_full()
        .rounded_full()
        .bg(ink3())
        .child(div().h_full().rounded_full().bg(color).w(relative(value.clamp(0., 1.))))
}
