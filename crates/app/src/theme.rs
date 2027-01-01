//! 视觉规范：方案 A+ 精雕暗金端游体系（深海五阶黑蓝底色 + 极细哑光暗金结构线）。
//! 颜色只表达含义：金 = 主操作 / 选中焦点；蓝 = 己方 / 胜；红 = 敌方 / 负 / 危险；橙 = 提醒 / 点券。

use gpui::{Hsla, Pixels, Rgba, px, rgb};

/// 只用在少数时刻：倒计时、胜负、找到对局、选人锁定英雄名。其余一律正文字体。
pub const LOUD: &str = "RustLeague Display";
#[cfg(target_os = "windows")]
pub const BODY: &str = "Microsoft YaHei UI";
#[cfg(not(target_os = "windows"))]
pub const BODY: &str = "PingFang SC";

macro_rules! palette {
    ($($name:ident = $hex:expr;)*) => { $(pub fn $name() -> Rgba { rgb($hex) })* };
}

palette! {
    ink0 = 0x05090f;       // 最深海蓝黑底
    ink1 = 0x090f18;       // 侧栏与面板底
    ink2 = 0x0e1622;       // 抬起卡片与次级面
    ink3 = 0x182334;       // 悬停与浅分隔
    ink4 = 0x223146;       // 激活态微抬
    snow = 0xd5dce4;       // 主正文
    snow_hi = 0xf3f5f8;    // 高亮标题与数值
    fog = 0x8b98a7;        // 次要文字
    mist = 0x5a6776;       // 最弱辅助文字
    gold = 0xc8aa6e;       // 哑光暗金主色
    gold_hi = 0xe8d2a0;    // 香槟暗金高光
    gold_soft = 0x9e8149;  // 克制暗金线
    gold_deep = 0x6b5226;  // 深暗金
    gold_ink = 0x120d05;   // 金底深墨字
    ally = 0x4fb3d9;
    foe = 0xd4545c;
    foe_hi = 0xec757d;
    warn = 0xdf924c;
    essence = 0x78c2ff;    // 蓝色精粹
    emerald = 0x38c48f;    // 在线 / 翡翠段位
    mythic = 0xb88ef6;     // 神话精粹
}

pub fn alpha(color: Rgba, a: f32) -> Hsla {
    Hsla::from(color).opacity(a)
}

/// 压在原画上的深海暗面。
pub fn glass() -> Hsla {
    alpha(ink1(), 0.88)
}

/// 极细哑光暗金结构线（常规）。
pub fn brass_line() -> Hsla {
    alpha(gold(), 0.18)
}

/// 极细哑光暗金结构线（中强，用于详情卡与悬停）。
pub fn brass_line_mid() -> Hsla {
    alpha(gold(), 0.36)
}

/// 极细哑光暗金结构线（高亮，用于选中与主席位）。
pub fn brass_line_hi() -> Hsla {
    alpha(gold_hi(), 0.58)
}

/// 极弱冰白分隔线。
pub fn soft_line() -> Hsla {
    alpha(snow_hi(), 0.08)
}

/// 间距以 4 为单位。
pub const TOP_BAR: Pixels = px(52.);
pub const EDGE: Pixels = px(28.);
pub const GAP: Pixels = px(12.);
pub const PAD: Pixels = px(20.);
pub const RADIUS: Pixels = px(3.);
pub const RADIUS_S: Pixels = px(2.);

pub mod size {
    use gpui::{Pixels, px};
    pub const TINY: Pixels = px(12.);
    pub const BODY: Pixels = px(14.);
    pub const LEAD: Pixels = px(17.);
    pub const TITLE: Pixels = px(24.);
}
