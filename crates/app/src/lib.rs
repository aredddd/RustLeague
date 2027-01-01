//! 界面。模块按屏幕划分；`store` 是和后台的唯一连接点。

pub mod after;
pub mod art;
pub mod champ;
pub mod chat;
pub mod crew;
pub mod deal;
pub mod diag;
pub mod elevate;
pub mod frames;
pub mod grid;
pub mod history;
pub mod icons;
pub mod input;
pub mod insight;
pub mod instance;
pub mod launcher;
pub mod lobby;
pub mod loot;
pub mod missions;
pub mod people;
pub mod ready;
pub mod root;
pub mod runes;
pub mod score;
pub mod search;
pub mod shell;
pub mod shop;
pub mod side;
pub mod social;
pub mod sound;
pub mod stage;
pub mod store;
pub mod text;
pub mod theme;
pub mod ticker;
pub mod trace;
pub mod update;
pub mod ux_audio;
pub mod ux_suppress;
pub mod watchdog;
pub mod widgets;

use std::borrow::Cow;

/// 注册内置字体与键盘绑定，任何窗口打开前调用一次。
pub fn init(cx: &mut gpui::App) {
    let font = include_bytes!("../assets/RustLeagueDisplay.otf");
    if let Err(e) = cx.text_system().add_fonts(vec![Cow::Borrowed(font.as_slice())]) {
        eprintln!("内置字体加载失败，将使用系统字体：{e}");
    }
    input::bind_keys(cx);
}
