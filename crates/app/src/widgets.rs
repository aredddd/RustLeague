//! 全部自绘的小控件，不用任何默认控件外观。

use std::{sync::Arc, time::Duration};

use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, Div, ElementId, FontWeight, IntoElement, ObjectFit, Pixels,
    RenderImage, Rgba, SharedString, Stateful, Window, div, ease_out_quint, img, linear_color_stop, linear_gradient, prelude::*,
    px, relative,
};

use crate::{store::Store, theme::*};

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
    let path = store.model.spells.get(&id).map_or("", |s| s.icon_path.as_str());
    tile(store.picture(path), size, RADIUS_S)
}

pub fn item(store: &Store, id: i64, size: Pixels) -> Div {
    let path = store.model.items.get(&id).map_or("", |s| s.icon_path.as_str());
    tile(store.picture(path), size, px(4.)).when(id == 0, |d| d.bg(alpha(ink0(), 0.6)))
}

pub fn perk(store: &Store, id: i64, size: Pixels) -> Div {
    let path = store.model.perks.get(&id).map_or("", |s| s.icon_path.as_str());
    div().size(size).flex_none().children(store.picture(path).map(|i| img(i).size_full()))
}

pub fn champion(store: &Store, id: i64, size: Pixels) -> Div {
    tile(store.champion_icon(id), size, RADIUS_S)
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
