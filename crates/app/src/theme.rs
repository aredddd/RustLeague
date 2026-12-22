//! 视觉规范，见 docs/design.md。颜色只表达含义：
//! 纸色 = 你自己 / 可以行动；青瓷 = 己方 / 顺利；朱砂 = 敌方 / 禁用 / 危险；赭石 = 提醒。

use gpui::{Hsla, Pixels, Rgba, px, rgb};

pub const DISPLAY: &str = "Qingduan Display";
#[cfg(target_os = "windows")]
pub const BODY: &str = "Microsoft YaHei UI";
#[cfg(not(target_os = "windows"))]
pub const BODY: &str = "PingFang SC";

macro_rules! palette {
    ($($name:ident = $hex:expr;)*) => { $(pub fn $name() -> Rgba { rgb($hex) })* };
}

palette! {
    ink0 = 0x131417;      // 窗口底
    ink1 = 0x1b1c20;      // 面板
    ink2 = 0x25262b;      // 抬起、悬停
    ink3 = 0x34353b;      // 描边、分隔
    paper = 0xece5d5;     // 主文字与主操作
    paper_hi = 0xf8f3e8;
    fog = 0xa29e95;       // 次要文字
    mist = 0x6c6a66;      // 最弱文字
    celadon = 0x86c0aa;
    cinnabar = 0xe45b42;
    cinnabar_hi = 0xf0705a;
    ochre = 0xd9a850;
    rgb_blue = 0x8fb4d9;  // 只用于蓝色精萃的数字
}

pub fn alpha(color: Rgba, a: f32) -> Hsla {
    Hsla::from(color).opacity(a)
}

/// 间距以 4 为单位。
pub const TOP_BAR: Pixels = px(46.);
pub const GAP: Pixels = px(12.);
pub const PAD: Pixels = px(20.);
pub const RADIUS: Pixels = px(8.);
pub const RADIUS_S: Pixels = px(5.);

pub mod size {
    use gpui::{Pixels, px};
    pub const TINY: Pixels = px(12.);
    pub const BODY: Pixels = px(14.);
    pub const LEAD: Pixels = px(17.);
    pub const TITLE: Pixels = px(24.);
    pub const HERO: Pixels = px(40.);
}
