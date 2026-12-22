//! 视觉规范，见 docs/design.md。画面由真实原画撑着，界面自己的颜色只表达含义：
//! 金 = 现在该点的那一个；蓝 = 己方 / 胜；红 = 敌方 / 负 / 危险；橙 = 提醒。

use gpui::{Hsla, Pixels, Rgba, px, rgb};

/// 只用在少数时刻：倒计时、胜负、找到对局、选中的英雄名、模式名。其余一律正文字体。
pub const LOUD: &str = "RustLeague Display";
#[cfg(target_os = "windows")]
pub const BODY: &str = "Microsoft YaHei UI";
#[cfg(not(target_os = "windows"))]
pub const BODY: &str = "PingFang SC";

macro_rules! palette {
    ($($name:ident = $hex:expr;)*) => { $(pub fn $name() -> Rgba { rgb($hex) })* };
}

palette! {
    ink0 = 0x090e14;      // 窗口底，也是压在原画上的暗部
    ink1 = 0x121a23;      // 面板
    ink2 = 0x1d2935;      // 抬起、悬停
    ink3 = 0x33434f;      // 描边、分隔
    snow = 0xe9eef1;      // 主文字
    snow_hi = 0xffffff;
    fog = 0xa9b6c1;       // 次要文字
    mist = 0x74828f;      // 最弱文字
    gold = 0xf0c665;      // 主操作
    gold_hi = 0xffdc8a;
    gold_ink = 0x211704;  // 金底上的字
    ally = 0x57b9e6;
    foe = 0xe2505a;
    foe_hi = 0xff7a80;
    warn = 0xf59a52;
    essence = 0x7fc4ff;   // 只用于蓝色精萃的数字
}

pub fn alpha(color: Rgba, a: f32) -> Hsla {
    Hsla::from(color).opacity(a)
}

/// 压在原画上的面板底色。
pub fn glass() -> Hsla {
    alpha(ink0(), 0.74)
}

/// 间距以 4 为单位。所有页面左边都从 `EDGE` 开始，顶栏也是。
pub const TOP_BAR: Pixels = px(48.);
pub const EDGE: Pixels = px(32.);
pub const GAP: Pixels = px(12.);
pub const PAD: Pixels = px(20.);
pub const RADIUS: Pixels = px(4.);
pub const RADIUS_S: Pixels = px(3.);

pub mod size {
    use gpui::{Pixels, px};
    pub const TINY: Pixels = px(12.);
    pub const BODY: Pixels = px(14.);
    pub const LEAD: Pixels = px(17.);
    pub const TITLE: Pixels = px(24.);
}
