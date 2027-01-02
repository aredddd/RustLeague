//! 自己画的线条图标：24 格见方、圆头、同一个粗细。只给老玩家一看就懂的操作用，悬停时显示名称。

use std::time::Duration;

use gpui::{
    App, Context, ElementId, IntoElement, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Render, Rgba, SharedString,
    Stateful, StrokeOptions, Window, canvas, div, point, prelude::*, px,
};

use crate::{theme::*, widgets::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// 编辑符文
    Edit,
    /// 新建
    Add,
    /// 换英雄：人像加左右箭头
    SwapChampion,
    /// 换楼层：几行名单加上下箭头
    SwapOrder,
    /// 换位置：地图两角加对角箭头
    SwapPosition,
    Yes,
    No,
    /// 收回自己发出的请求
    Undo,
    /// 退出选人：门和向外的箭头
    Leave,
    /// 切回官方界面：窗口和返回箭头
    Official,
    /// 关掉官方界面：窗口里一个叉
    CloseOfficial,
    Random,
    Up,
    Down,
    /// 换一页
    Before,
    After,
    /// 提示音开启
    SoundOn,
    /// 静音
    SoundOff,
    /// 隐藏模式
    Hide,
    /// 基础设置
    Settings,
    /// 彻底退出电源图标
    Power,
    /// 队内语音开麦
    MicOn,
    /// 队内语音闭麦
    MicOff,
}

impl Icon {
    pub fn swap(kind: flow::SwapKind) -> Self {
        match kind {
            flow::SwapKind::Champion => Icon::SwapChampion,
            flow::SwapKind::Order => Icon::SwapOrder,
            flow::SwapKind::Position => Icon::SwapPosition,
        }
    }
}

type Line = &'static [(f32, f32)];

/// 线条、圆（圆心与半径）、实心多边形或圆点。
struct Drawing {
    lines: &'static [Line],
    rings: &'static [(f32, f32, f32)],
    dots: &'static [(f32, f32, f32)],
}

const fn lines(lines: &'static [Line]) -> Drawing {
    Drawing { lines, rings: &[], dots: &[] }
}

const WINDOW: Line = &[(3., 5.), (21., 5.), (21., 19.), (3., 19.), (3., 5.)];

fn drawing(icon: Icon) -> Drawing {
    match icon {
        Icon::Edit => {
            lines(&[&[(4., 20.), (5., 15.5), (16.2, 4.3), (19.7, 7.8), (8.5, 19.), (4., 20.)], &[(13.6, 6.9), (17.1, 10.4)]])
        }
        Icon::Add => lines(&[&[(12., 5.), (12., 19.)], &[(5., 12.), (19., 12.)]]),
        Icon::SwapChampion => Drawing {
            lines: &[
                &[(6.5, 14.), (7.2, 11.6), (9.2, 10.3), (14.8, 10.3), (16.8, 11.6), (17.5, 14.)],
                &[(3., 19.5), (21., 19.5)],
                &[(5.6, 16.9), (3., 19.5), (5.6, 22.1)],
                &[(18.4, 16.9), (21., 19.5), (18.4, 22.1)],
            ],
            rings: &[(12., 5., 3.1)],
            dots: &[],
        },
        Icon::SwapOrder => lines(&[
            &[(3., 5.5), (11., 5.5)],
            &[(3., 12.), (11., 12.)],
            &[(3., 18.5), (11., 18.5)],
            &[(17.5, 3.5), (17.5, 20.5)],
            &[(14.4, 6.6), (17.5, 3.5), (20.6, 6.6)],
            &[(14.4, 17.4), (17.5, 20.5), (20.6, 17.4)],
        ]),
        Icon::SwapPosition => lines(&[
            &[(3., 14.), (3., 3.), (14., 3.)],
            &[(10., 21.), (21., 21.), (21., 10.)],
            &[(7.5, 16.5), (16.5, 7.5)],
            &[(7.5, 12.), (7.5, 16.5), (12., 16.5)],
            &[(12., 7.5), (16.5, 7.5), (16.5, 12.)],
        ]),
        Icon::Yes => lines(&[&[(4.5, 12.5), (10., 18.), (20., 6.5)]]),
        Icon::No => lines(&[&[(6., 6.), (18., 18.)], &[(18., 6.), (6., 18.)]]),
        Icon::Undo => lines(&[
            &[(9., 4.), (4., 9.), (9., 14.)],
            &[(4., 9.), (14.5, 9.), (17.8, 10.1), (19.7, 12.7), (19.7, 15.8), (17.8, 18.4), (14.5, 19.5), (9., 19.5)],
        ]),
        Icon::Leave => lines(&[
            &[(13., 3.5), (4., 3.5), (4., 20.5), (13., 20.5)],
            &[(9.5, 12.), (21., 12.)],
            &[(16.8, 7.8), (21., 12.), (16.8, 16.2)],
        ]),
        Icon::Official => {
            lines(&[WINDOW, &[(3., 9.), (21., 9.)], &[(16.5, 14.), (8., 14.)], &[(10.4, 11.6), (8., 14.), (10.4, 16.4)]])
        }
        Icon::CloseOfficial => {
            lines(&[WINDOW, &[(3., 9.), (21., 9.)], &[(9.8, 11.8), (14.2, 16.2)], &[(14.2, 11.8), (9.8, 16.2)]])
        }
        Icon::Random => Drawing {
            lines: &[&[
                (5.5, 4.),
                (18.5, 4.),
                (20., 5.5),
                (20., 18.5),
                (18.5, 20.),
                (5.5, 20.),
                (4., 18.5),
                (4., 5.5),
                (5.5, 4.),
            ]],
            rings: &[],
            dots: &[(8.4, 8.4, 1.5), (15.6, 8.4, 1.5), (12., 12., 1.5), (8.4, 15.6, 1.5), (15.6, 15.6, 1.5)],
        },
        Icon::Up => lines(&[&[(5., 15.), (12., 8.), (19., 15.)]]),
        Icon::Down => lines(&[&[(5., 9.), (12., 16.), (19., 9.)]]),
        Icon::Before => lines(&[&[(15., 5.), (8., 12.), (15., 19.)]]),
        Icon::After => lines(&[&[(9., 5.), (16., 12.), (9., 19.)]]),
        Icon::SoundOn => lines(&[
            &[(4., 9.5), (8.5, 9.5), (13.5, 5.), (13.5, 19.), (8.5, 14.5), (4., 14.5), (4., 9.5)],
            &[(17., 8.5), (18.8, 10.2), (18.8, 13.8), (17., 15.5)],
            &[(19.5, 6.), (21.5, 8.8), (21.5, 15.2), (19.5, 18.)],
        ]),
        Icon::SoundOff => lines(&[
            &[(4., 9.5), (8.5, 9.5), (13.5, 5.), (13.5, 19.), (8.5, 14.5), (4., 14.5), (4., 9.5)],
            &[(17., 9.), (21.5, 15.)],
            &[(21.5, 9.), (17., 15.)],
        ]),
        Icon::Hide => lines(&[&[(6., 12.), (18., 12.)]]),
        Icon::Settings => Drawing {
            lines: &[
                &[(4., 6.5), (11., 6.5)],
                &[(15., 6.5), (20., 6.5)],
                &[(4., 12.), (7., 12.)],
                &[(11., 12.), (20., 12.)],
                &[(4., 17.5), (14., 17.5)],
                &[(18., 17.5), (20., 17.5)],
            ],
            rings: &[(13., 6.5, 2.0), (9., 12., 2.0), (16., 17.5, 2.0)],
            dots: &[],
        },
        Icon::Power => lines(&[
            &[(12., 3.5), (12., 12.)],
            &[
                (7.8, 6.2),
                (5.2, 8.6),
                (4.2, 12.2),
                (5.2, 16.0),
                (8.0, 18.8),
                (12., 19.8),
                (16., 18.8),
                (18.8, 16.0),
                (19.8, 12.2),
                (18.8, 8.6),
                (16.2, 6.2),
            ],
        ]),
        Icon::MicOn => lines(&[
            &[
                (9., 5.5),
                (9., 11.5),
                (10., 13.5),
                (12., 14.3),
                (14., 13.5),
                (15., 11.5),
                (15., 5.5),
                (14., 3.8),
                (12., 3.2),
                (10., 3.8),
                (9., 5.5),
            ],
            &[(6., 11.), (6.8, 14.8), (9.2, 17.1), (12., 17.8), (14.8, 17.1), (17.2, 14.8), (18., 11.)],
            &[(12., 17.8), (12., 21.)],
            &[(8.5, 21.), (15.5, 21.)],
        ]),
        Icon::MicOff => lines(&[
            &[
                (9., 5.5),
                (9., 11.5),
                (10., 13.5),
                (12., 14.3),
                (14., 13.5),
                (15., 11.5),
                (15., 5.5),
                (14., 3.8),
                (12., 3.2),
                (10., 3.8),
                (9., 5.5),
            ],
            &[(6., 11.), (6.8, 14.8), (9.2, 17.1), (12., 17.8), (14.8, 17.1), (17.2, 14.8), (18., 11.)],
            &[(12., 17.8), (12., 21.)],
            &[(8.5, 21.), (15.5, 21.)],
            &[(4.5, 4.5), (19.5, 19.5)],
        ]),
    }
}

pub fn icon(which: Icon, side: Pixels, color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let unit = b.size.width / 24.;
            let at = |x: f32, y: f32| point(b.left() + unit * x, b.top() + unit * y);
            let circle = |p: &mut PathBuilder, (x, y, r): (f32, f32, f32)| {
                for i in 0..=24 {
                    let (sin, cos) = (i as f32 / 24. * std::f32::consts::TAU).sin_cos();
                    let to = at(x + r * cos, y + r * sin);
                    if i == 0 { p.move_to(to) } else { p.line_to(to) }
                }
                p.close();
            };
            let drawing = drawing(which);
            let mut pen = PathBuilder::stroke(unit * 1.9).with_style(PathStyle::Stroke(StrokeOptions {
                line_width: (unit * 1.9).into(),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            }));
            for line in drawing.lines {
                pen.move_to(at(line[0].0, line[0].1));
                line[1..].iter().for_each(|&(x, y)| pen.line_to(at(x, y)));
            }
            drawing.rings.iter().for_each(|&r| circle(&mut pen, r));
            if let Ok(path) = pen.build() {
                window.paint_path(path, color);
            }
            for &dot in drawing.dots {
                let mut fill = PathBuilder::fill();
                circle(&mut fill, dot);
                if let Ok(path) = fill.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size(side)
    .flex_none()
}

/// 悬停时冒出来的名称，只有名称。
struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(RADIUS)
            .bg(ink3())
            .shadow_md()
            .font_family(BODY)
            .text_size(px(13.))
            .text_color(snow_hi())
            .child(self.0.clone())
    }
}

/// 给任何可悬停的元素加上名称。
pub fn named<E: StatefulInteractiveElement>(element: E, name: impl Into<SharedString>) -> E {
    let name = name.into();
    element
        .tooltip(move |_, cx: &mut App| {
            let name = name.clone();
            cx.new(|_| Tip(name)).into()
        })
        .tooltip_show_delay(Duration::from_millis(250))
}

/// 图标按钮，点击区域至少 40 见方。`click` 为空即不可点，会变灰。
pub fn icon_button(
    id: impl Into<ElementId>,
    which: Icon,
    name: impl Into<SharedString>,
    tone: Tone,
    side: Pixels,
    click: Option<Click>,
) -> Stateful<gpui::Div> {
    let side = side.max(px(40.));
    let on = click.is_some();
    let (bg, bright, ink) = match tone {
        _ if !on => (ink2(), ink2(), mist()),
        Tone::Gold => (gold(), gold_hi(), gold_ink()),
        Tone::Warn => (warn(), rgb_mix(warn(), 0.18), gold_ink()),
        Tone::Danger => (foe(), foe_hi(), snow_hi()),
        _ => (ink3(), rgb_mix(ink3(), 0.16), snow_hi()),
    };
    let base = row().id(id.into()).occlude().flex_none().justify_center().size(side).rounded(px(8.)).bg(bg).child(icon(
        which,
        side * 0.54,
        ink,
    ));
    let base = named(base, name);
    match click {
        Some(f) => base.cursor_pointer().hover(move |s| s.bg(bright)).active(|s| s.opacity(0.8)).on_click(f),
        None => base.cursor_default(),
    }
}

/// 往白里兑一点，用作悬停色。
fn rgb_mix(c: Rgba, by: f32) -> Rgba {
    Rgba { r: c.r + (1. - c.r) * by, g: c.g + (1. - c.g) * by, b: c.b + (1. - c.b) * by, a: c.a }
}
