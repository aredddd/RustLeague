//! 离屏截图：起模拟后台，跳到指定场景，把真实界面渲染成图片。
//! 用法：shots <输出目录> [场景…]，窗口大小可用环境变量 SHOT_SIZE=1240x760 指定

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use app::{root::Root, store::Store};
use flow::Intent;
use gpui::{AppContext, HeadlessAppContext, px, size};
use lcu::{Engine, discover::DirSource, engine::EngineConfig};
use mock_lcu::{Mock, Script};

const SCENES: [&str; 16] = [
    "connect", "modes", "lobby", "queue", "penalty", "history", "ready", "planning", "ban", "pick", "hover", "wait", "final",
    "runes", "eog", "error",
];

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or("docs/screenshots".into()));
    let picked: Vec<String> = args.collect();
    let scenes: Vec<String> = if picked.is_empty() { SCENES.map(String::from).to_vec() } else { picked };
    std::fs::create_dir_all(&out)?;
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    for scene in scenes {
        let start = Instant::now();
        shoot(&runtime, &scene, &out)?;
        println!("{scene} {:?}", start.elapsed());
    }
    Ok(())
}

fn shoot(runtime: &tokio::runtime::Runtime, scene: &str, out: &std::path::Path) -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("lol-shots-{}-{scene}", std::process::id()));
    let mock = runtime.block_on(Mock::start(&dir, Script::default()))?;
    let platform = gpui_platform::current_platform(true);
    let mut cx =
        HeadlessAppContext::with_platform(platform.text_system(), Arc::new(()), gpui_platform::current_headless_renderer);
    cx.allow_parking();
    cx.update(app::init);
    let (engine, events) = Engine::spawn(EngineConfig {
        // 等待页要看“客户端没开”的样子，所以指向一个不存在的目录
        source: Arc::new(DirSource(if scene == "connect" { dir.join("none") } else { dir.clone() })),
        wanted: flow::model::wanted,
        on_credentials: Box::new(|_| {}),
    });
    let store = cx.update(|cx| cx.new(|cx| Store::new(engine, events, cx)));
    let s = store.clone();
    let window = cx.open_window(window_size(), move |_, cx| cx.new(|cx| Root::new(s, cx)))?;
    if scene == "connect" {
        settle(&mut cx, &store, |s| !s.model.connected);
    } else {
        settle(&mut cx, &store, |s| s.model.connected && s.model.me.is_some() && !s.model.items.is_empty());
    }
    // 有些截图是在某个场景里再操作一步
    let base = match scene {
        "hover" => "pick",
        "runes" => "final",
        "error" => "planning",
        s => s,
    };
    if !matches!(base, "connect" | "modes" | "history" | "lobby") {
        mock.jump(base, true);
        settle(&mut cx, &store, |s| s.model.phase != flow::Phase::None && s.model.lobby.is_some());
    }
    match scene {
        "history" => cx.update(|cx| {
            let root = window.entity(cx)?;
            root.update(cx, |r, cx| r.show(app::root::Tab::History, cx));
            anyhow::Ok(())
        })?,
        "lobby" => {
            cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::CreateQueue(420), cx)));
            settle(&mut cx, &store, |s| s.model.lobby.is_some());
            cx.update(|cx| {
                let friend = store.read(cx).model.friends.iter().find(|f| f.availability == "chat").map(|f| f.id.clone());
                let root = window.entity(cx)?;
                if let Some(id) = friend {
                    root.read(cx).social.clone().update(cx, |s, cx| s.open(id, cx));
                }
                anyhow::Ok(())
            })?;
        }
        "error" => {
            mock.fault("actions", mock_lcu::FaultKind::Reject);
            cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::Hover(266), cx)));
            settle(&mut cx, &store, |s| !s.model.toasts.is_empty());
        }
        "hover" => cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::Hover(164), cx))),
        "runes" => cx.update(|cx| {
            let champ = window.read(cx).map(|r| r.champ.clone())?;
            let page = store.read(cx).model.current_page().map_or(0, |p| p.id);
            champ.update(cx, |c, cx| c.open_runes(page, cx));
            anyhow::Ok(())
        })?,
        _ => {}
    }
    // 触发一次绘制以请求图片，再等图片到齐
    for _ in 0..4 {
        cx.capture_screenshot(window.into())?;
        settle(&mut cx, &store, |s| s.pictures_pending() == 0);
    }
    cx.advance_clock(Duration::from_millis(400));
    cx.capture_screenshot(window.into())?.save(out.join(format!("{scene}.png")))?;
    cx.update(|cx| store.read(cx).shutdown());
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

/// 后台线程的消息走真实时间，所以这里边等边驱动界面，直到条件满足。
fn settle(cx: &mut HeadlessAppContext, store: &gpui::Entity<Store>, done: impl Fn(&Store) -> bool) {
    let limit = Instant::now() + Duration::from_secs(8);
    let mut quiet = 0;
    while Instant::now() < limit && quiet < 6 {
        cx.run_until_parked();
        quiet = if cx.update(|cx| done(store.read(cx))) { quiet + 1 } else { 0 };
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn window_size() -> gpui::Size<gpui::Pixels> {
    let given = std::env::var("SHOT_SIZE").ok();
    let parsed = given.as_deref().and_then(|v| v.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    let (w, h): (f32, f32) = parsed.unwrap_or((1440., 900.));
    size(px(w), px(h))
}
