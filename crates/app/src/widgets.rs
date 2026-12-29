//! 全部自绘的小控件，不用任何默认控件外观。

use std::{sync::Arc, time::Duration};

use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, Div, ElementId, FontWeight, IntoElement, ObjectFit, PathBuilder,
    Pixels, RenderImage, Rgba, SharedString, Stateful, Window, canvas, div, ease_out_quint, img, linear_color_stop,
    linear_gradient, point, prelude::*, px, relative, rgb,
};

use crate::{
    art,
    store::{Look, Store},
    theme::*,
};

pub fn row() -> Div {
    div().flex().items_center()
}

pub fn col() -> Div {
    div().flex().flex_col()
}

/// 标题、名字、数字：正文字体加粗。
pub fn bold(text: impl Into<SharedString>, size: Pixels) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).text_size(size).line_height(relative(1.25)).child(text.into())
}

/// 斜体大字，一屏最多出现一两处。用在哪些地方见 docs/design.md。
pub fn loud(text: impl Into<SharedString>, size: Pixels) -> Div {
    div().font_family(LOUD).text_size(size).line_height(relative(1.1)).child(text.into())
}

pub fn note(text: impl Into<SharedString>) -> Div {
    div().text_size(size::TINY).text_color(fog()).child(text.into())
}

pub fn panel() -> Div {
    div().bg(glass()).rounded(RADIUS)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// 主操作：金色实底
    Gold,
    /// 危险操作：红色实底
    Danger,
    /// 有人在等你回应：橙色实底
    Warn,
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
        (Tone::Gold, true) => base
            .bg(gold())
            .text_color(gold_ink())
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|s| s.bg(gold_hi()))
            .active(|s| s.opacity(0.8)),
        (Tone::Warn, true) => base.bg(warn()).text_color(gold_ink()).active(|s| s.opacity(0.8)),
        (Tone::Danger, true) => base.bg(foe()).text_color(snow_hi()).hover(|s| s.bg(foe_hi())).active(|s| s.opacity(0.8)),
        (Tone::Outline, true) => base
            .border_1()
            .border_color(alpha(fog(), 0.35))
            .text_color(snow())
            .hover(|s| s.bg(ink2()).border_color(fog()))
            .active(|s| s.opacity(0.8)),
        (Tone::Quiet, true) => base.text_color(fog()).hover(|s| s.bg(ink2()).text_color(snow())),
        (Tone::Quiet, false) => base.text_color(mist()),
        (_, false) => base.bg(ink2()).text_color(mist()),
    };
    match click {
        Some(f) => base.cursor_pointer().on_click(move |e, w, cx| {
            crate::sound::play(crate::sound::Sound::Click);
            f(e, w, cx);
        }),
        None => base.cursor_default(),
    }
}

/// 斜切的实底，和斜体大字同一个倾角。只给一屏里最重要的那个按钮用。
fn slab(from: Rgba, to: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let lean = b.size.height * 0.2;
            let mut path = PathBuilder::fill();
            path.move_to(point(b.left() + lean, b.top()));
            path.line_to(point(b.right(), b.top()));
            path.line_to(point(b.right() - lean, b.bottom()));
            path.line_to(point(b.left(), b.bottom()));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, linear_gradient(180., linear_color_stop(from, 0.), linear_color_stop(to, 1.)));
            }
        },
    )
    .absolute()
    .inset_0()
}

/// 一屏只有一个的大按钮：开始匹配、锁定、接受对局。
pub fn hero_button(id: impl Into<ElementId>, label: impl Into<SharedString>, tone: Tone, click: Option<Click>) -> Stateful<Div> {
    let (from, to, bright, text) = match (tone, click.is_some()) {
        (_, false) => (ink2(), ink2(), ink2(), mist()),
        (Tone::Danger, _) => (foe(), rgb(0xb8323d), foe_hi(), snow_hi()),
        (Tone::Gold, _) => (gold_hi(), rgb(0xdfa93e), rgb(0xffe6a6), gold_ink()),
        _ => (ink3(), ink2(), rgb(0x4a5d6b), snow()),
    };
    let on = click.is_some();
    div()
        .id(id.into())
        .group("hero")
        .relative()
        .flex_none()
        .h(px(60.))
        .px(px(40.))
        .flex()
        .items_center()
        .justify_center()
        .whitespace_nowrap()
        .font_family(LOUD)
        .text_size(px(27.))
        .text_color(text)
        .child(slab(from, to))
        .when(on, |d| {
            d.child(div().absolute().inset_0().invisible().group_hover("hero", |s| s.visible()).child(slab(bright, from)))
        })
        .child(div().relative().child(label.into()))
        .map(|d| match click {
            Some(f) => d.cursor_pointer().active(|s| s.opacity(0.8)).on_click(move |e, w, cx| {
                crate::sound::play(crate::sound::Sound::Click);
                f(e, w, cx);
            }),
            None => d.cursor_default(),
        })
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
                    d.bg(ink3()).text_color(snow_hi())
                } else {
                    d.text_color(fog()).hover(|s| s.bg(ink2()).text_color(snow()))
                }
            },
        )
        .on_click(move |e, w, cx| {
            crate::sound::play(crate::sound::Sound::Click);
            click(e, w, cx);
        })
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
            .font_family(LOUD)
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
pub fn wing(image: Arc<RenderImage>, bg: Rgba, width: Pixels, right: bool, dim: f32) -> Div {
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
    spell_face(store, id, size, RADIUS_S)
}

pub fn spell_face(store: &Store, id: i64, size: Pixels, radius: Pixels) -> Div {
    let found = store.model.spells.get(&id);
    pic(store.look(found.map_or("", |s| &s.icon_path)), found.map_or("技", |s| &s.name), size, radius)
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
    face(store, id, size, RADIUS_S)
}

/// 圆角可调的英雄头像，圆角取边长一半就是圆形。
pub fn face(store: &Store, id: i64, size: Pixels, radius: Pixels) -> Div {
    if id <= 0 {
        return tile(None, size, radius);
    }
    let look = store.look(store.model.champions.get(&id).map_or("", |c| &c.square_portrait_path));
    let ready = matches!(look, Look::Ready(_));
    // 头像不透明，图到了就不用再垫底色：一屏几十个，少画一层是一层
    pic(look, store.model.champion_name(id), size, radius).when(ready, |d| d.bg(gpui::transparent_black()))
}

/// 把一块画面放进同一个绘制层：里面的方块和图标共用一个叠放次序，倒计时每次重画时只登记一次，不用逐个算。
/// 同一层里先画方块、再画单色图形和字、最后画图片，所以只能用在图片上面不再压东西的画面；要压的东西自己再套一层，套在里面的总在外面的上方。
pub fn flat(inner: impl IntoElement) -> impl IntoElement {
    Flat(inner.into_any_element())
}

struct Flat(AnyElement);

impl gpui::Element for Flat {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> (gpui::LayoutId, ()) {
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        self.0.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<gpui::Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        window.paint_layer(|window| self.0.paint(window, cx));
    }
}

/// 被禁用的英雄头上一道斜杠。
pub fn strike(side: Pixels) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let gap = side * 0.06;
            let mut p = PathBuilder::stroke((side * 0.055).max(px(2.)));
            p.move_to(point(b.left() + gap, b.bottom() - gap));
            p.line_to(point(b.right() - gap, b.top() + gap));
            if let Ok(p) = p.build() {
                // 自成一层，才能压在同层的头像上
                window.paint_layer(|window| window.paint_path(p, foe()));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size(side)
}

/// 段位色，也用作没有徽章时的占位。
pub fn tier_color(tier: &str) -> Rgba {
    rgb(match tier {
        "IRON" => 0x9a908c,
        "BRONZE" => 0xc08256,
        "SILVER" => 0xb4c3ce,
        "GOLD" => 0xe6b75a,
        "PLATINUM" => 0x62c4bd,
        "EMERALD" => 0x3fce8a,
        "DIAMOND" => 0x86a4f0,
        "MASTER" => 0xc07be6,
        "GRANDMASTER" => 0xe8605c,
        "CHALLENGER" => 0xf3dc94,
        _ => 0x74828f,
    })
}

/// 段位徽章：客户端自带的真图；取不到时画一枚同色的盾牌轮廓。
pub fn crest(store: &Store, tier: &str, side: Pixels) -> Div {
    let base = div().relative().size(side).flex_none();
    // 图里主体只占中间一块，放大后裁掉四周的空白
    let part = |i: Arc<RenderImage>, w: f32, h: f32, x: f32, y: f32| {
        div().size_full().overflow_hidden().child(img(i).absolute().left(side * x).top(side * y).w(side * w).h(side * h))
    };
    let blank = || shield(tier_color(tier)).size_full();
    // 二十来像素时真图只剩一团暗色，用同色的盾牌轮廓更认得出
    if side < px(30.) {
        return base.child(blank());
    }
    match art::crest(tier) {
        art::Crest::Mask(path) => match store.look(&path) {
            Look::Ready(i) => base.child(part(i, 1.36, 1.55, -0.18, -0.36)),
            Look::Loading => base,
            Look::Missing => base.child(blank()),
        },
        art::Crest::None => base.child(blank()),
    }
}

/// 自己画的段位盾：翡翠没有现成的图，未定级和取不到图时也用它。左亮右暗两个面，中间一枚菱形。
fn shield(color: Rgba) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let at = |x: f32, y: f32| point(b.left() + b.size.width * x, b.top() + b.size.height * y);
            let mut face = |points: &[(f32, f32)], from: gpui::Hsla, to: gpui::Hsla| {
                let mut p = PathBuilder::fill();
                p.move_to(at(points[0].0, points[0].1));
                points[1..].iter().for_each(|&(x, y)| p.line_to(at(x, y)));
                p.close();
                if let Ok(p) = p.build() {
                    window.paint_path(p, linear_gradient(180., linear_color_stop(from, 0.), linear_color_stop(to, 1.)));
                }
            };
            let full = alpha(color, 1.);
            let dark = gpui::Hsla { l: full.l * 0.45, ..full };
            let deep = gpui::Hsla { l: full.l * 0.2, s: full.s * 0.7, ..full };
            // 两翼
            face(&[(0.02, 0.2), (0.24, 0.32), (0.26, 0.66), (0.12, 0.5)], full, dark);
            face(&[(0.98, 0.2), (0.76, 0.32), (0.74, 0.66), (0.88, 0.5)], dark, deep);
            // 盾身：外沿、内面
            face(&[(0.5, 0.06), (0.18, 0.2), (0.22, 0.68), (0.5, 0.96)], full, dark);
            face(&[(0.5, 0.06), (0.82, 0.2), (0.78, 0.68), (0.5, 0.96)], dark, dark);
            face(&[(0.5, 0.15), (0.26, 0.26), (0.29, 0.64), (0.5, 0.86)], dark, deep);
            face(&[(0.5, 0.15), (0.74, 0.26), (0.71, 0.64), (0.5, 0.86)], deep, deep);
            // 菱形
            face(&[(0.5, 0.28), (0.36, 0.48), (0.5, 0.7)], gpui::Hsla { l: (full.l * 1.35).min(0.92), ..full }, full);
            face(&[(0.5, 0.28), (0.64, 0.48), (0.5, 0.7)], full, dark);
        },
    )
}

/// 分路图标：一张小小的峡谷示意图，亮起来的那条线就是你要去的地方。
/// 客户端自带的分路图标在 `/fe/` 下，用接口取不到，所以自己画，也不去仿它的样子。
pub fn lane(position: &str, side: Pixels, on: Rgba) -> impl IntoElement {
    let position = position.to_ascii_uppercase();
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let at = |x: f32, y: f32| point(b.left() + b.size.width * x, b.top() + b.size.height * y);
            let width = b.size.width / 20.;
            let mut line = |points: &[(f32, f32)], color: gpui::Hsla, w: f32| {
                let mut p = PathBuilder::stroke(width * w);
                p.move_to(at(points[0].0, points[0].1));
                points[1..].iter().for_each(|&(x, y)| p.line_to(at(x, y)));
                if let Ok(p) = p.build() {
                    window.paint_path(p, color);
                }
            };
            let top: &[(f32, f32)] = &[(0.12, 0.72), (0.12, 0.12), (0.72, 0.12)];
            let mid: &[(f32, f32)] = &[(0.2, 0.8), (0.8, 0.2)];
            let bottom: &[(f32, f32)] = &[(0.28, 0.88), (0.88, 0.88), (0.88, 0.28)];
            let all = position == "FILL";
            let faint = alpha(on, on.a * 0.3);
            for (name, points) in [("TOP", top), ("MIDDLE", mid), ("BOTTOM", bottom)] {
                let mine = all || position == name;
                line(points, if mine { on.into() } else { faint }, if mine { 3.4 } else { 1.4 });
            }
            let mut dot = |x: f32, y: f32, r: f32| {
                let mut p = PathBuilder::fill();
                p.move_to(at(x, y - r));
                p.line_to(at(x + r, y));
                p.line_to(at(x, y + r));
                p.line_to(at(x - r, y));
                p.close();
                if let Ok(p) = p.build() {
                    window.paint_path(p, on);
                }
            };
            match position.as_str() {
                "JUNGLE" => {
                    dot(0.36, 0.36, 0.15);
                    dot(0.64, 0.64, 0.15);
                }
                "UTILITY" => dot(0.76, 0.76, 0.2),
                _ => {}
            }
        },
    )
    .size(side)
    .flex_none()
}

/// 入场：轻微上移加淡入，180 毫秒，只播一次。
pub fn enter(id: impl Into<ElementId>, element: Div) -> AnyElement {
    element
        .relative()
        .with_animation(id, Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint()).with_max_fps(60.), |e, t| {
            e.opacity(t).top(px((1.0 - t) * 10.0))
        })
        .into_any_element()
}

/// 数据页统一的外框：左边和顶栏对齐。
pub fn page() -> Div {
    col().size_full().px(EDGE).pt(px(24.)).pb(px(20.)).gap(px(18.))
}

/// 左侧网格放几列、每张多宽：窗口宽减去好友栏、右侧详情和边距，余下的平分，不留空条。
pub fn grid(window: &Window, side: f32, least: f32) -> (usize, f32) {
    let room = f32::from(window.viewport_size().width) - crate::social::WIDTH - side - f32::from(EDGE) * 2. - 20.;
    let columns = (((room + 8.) / (least + 8.)) as usize).max(2);
    (columns, (room + 8.) / columns as f32 - 8.)
}

/// 整块内容读失败时的说明与重试。
pub fn failed(why: &str, retry: Click) -> AnyElement {
    col()
        .gap(px(10.))
        .child(div().text_color(foe_hi()).child("读取失败"))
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
