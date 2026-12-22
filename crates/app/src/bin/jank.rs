//! 选人帧耗时测量：模拟后台按真客户端的事件频率推送，真界面离屏绘制，逐帧计时。
//! 用法：jank [真图|画图] [专项|格子|重画]，专项只反复测锁定那一下和悬停卡片，格子只反复测悬停和点选，重画只比静止画面每重画一次的成本。
//! 和旧版对比时，卡片的高度不一样，用环境变量 CARD_Y 指定鼠标走的那条线。
//!
//! 离屏时每处理完一批消息就会画一次，真窗口则是一个刷新周期最多画一次，
//! 所以这里按 60 赫兹把同一周期里的多次绘制折算成一次，并扣掉本来在后台线程做的解码。

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use app::{
    frames,
    insight::{self, Insight},
    root::{Root, Tab},
    store::Store,
};
use flow::model::Intent;
use gpui::{
    AnyWindowHandle, AppContext, HeadlessAppContext, MouseMoveEvent, Pixels, PlatformInput, Point, ScrollDelta, ScrollEvent,
    ScrollSource, TouchPhase, point, px, size,
};
use lcu::{Engine, discover::DirSource, engine::EngineConfig};
use mock_lcu::{Mock, Script};

const TICK: Duration = Duration::from_micros(16_667);

fn main() -> anyhow::Result<()> {
    let real_art = std::env::args().nth(1).is_none_or(|a| a != "画图");
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let dir = std::env::temp_dir().join(format!("lol-jank-{}", std::process::id()));
    let script = Script { real_art, social: false, dodges: 0, rebounds: 0, busy: true, room_ms: 1200, ..Script::default() };
    let mock = runtime.block_on(Mock::start(&dir, script))?;
    let platform = gpui_platform::current_platform(true);
    let mut cx =
        HeadlessAppContext::with_platform(platform.text_system(), Arc::new(()), gpui_platform::current_headless_renderer);
    cx.allow_parking();
    cx.update(app::init);
    let feed = insight::feed(Arc::new(DirSource(dir.clone())), None, Some(&dir));
    let (engine, events) = Engine::spawn(EngineConfig {
        source: Arc::new(DirSource(dir.clone())),
        wanted: flow::model::wanted,
        on_credentials: feed.hook,
    });
    let store = cx.update(|cx| cx.new(|cx| Store::new(engine, events, cx)));
    let insight = cx.update(|cx| cx.new(|cx| Insight::new(store.clone(), feed.insights, feed.updates, None, cx)));
    let (s, i) = (store.clone(), insight.clone());
    let window = cx.open_window(size(px(1440.), px(900.)), move |_, cx| cx.new(|cx| Root::new(s, i, cx)))?;
    frames::collect();
    run(&mut cx, 3.0);
    if std::env::args().nth(2).is_some_and(|a| a == "重画") {
        for scene in ["pick", "final", "cards", "bench"] {
            mock.jump(scene, false);
            run(&mut cx, 2.5);
            let clock = cx.update(|cx| window.read(cx).map(|r| r.clock.clone()))?;
            let mut each = |step: &dyn Fn(&mut gpui::App)| {
                frames::drain();
                let start = Instant::now();
                for _ in 0..600 {
                    cx.update(step);
                }
                let whole = start.elapsed().as_secs_f64() * 1e3 / 600.;
                let mut took: Vec<f64> = frames::drain().0.iter().map(|d| d.as_secs_f64() * 1e3).collect();
                took.sort_by(f64::total_cmp);
                (took[took.len() / 2], whole)
            };
            // 倒计时走一步，和后台来一条消息
            let tick = each(&|cx| clock.update(cx, |_, cx| cx.notify()));
            let event = each(&|cx| store.update(cx, |_, cx| cx.notify()));
            println!("{scene}：倒计时一帧 {:.3} 毫秒，来消息一帧 {:.3}（含通知 {:.3}）毫秒", tick.0, event.0, event.1);
        }
        cx.update(|cx| store.read(cx).shutdown());
        let _ = std::fs::remove_dir_all(dir);
        return Ok(());
    }
    println!("图片：{}", if real_art { "真图" } else { "自绘占位图（同尺寸）" });
    println!("{:<18}{:>6}{:>9}{:>9}{:>9}{:>9}{:>12}", "场景", "绘制", "中位", "95分位", "最慢", ">16.7ms", "主线程占用");
    report("大厅静止", &run(&mut cx, 2.0));
    // 来回切页，每半秒一次
    let tabs = [Tab::Loot, Tab::History, Tab::Missions, Tab::Lobby];
    let mut flips = Run { seconds: 4., frames: vec![], busy: 0., worst: Default::default() };
    for i in 0..8 {
        cx.update(|cx| window.update(cx, |r, _, cx| r.show(tabs[i % 4], cx)))?;
        let part = run(&mut cx, 0.5);
        flips.busy += part.busy;
        flips.frames.extend(part.frames);
        if part.worst.0 > flips.worst.0 {
            flips.worst = part.worst;
        }
    }
    report("连续切页", &flips);
    // 换模式：退出和创建各慢 1.2 秒，过渡动画盖住这段等待
    cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::CreateQueue(420), cx)));
    report("换模式：进房间", &run(&mut cx, 2.0));
    report("进房间后静止", &run(&mut cx, 2.0));
    cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::LeaveLobby, cx)));
    report("换模式：回到选模式", &run(&mut cx, 2.0));
    let card_y = std::env::var("CARD_Y").ok().and_then(|v| v.parse().ok()).unwrap_or(430.);
    if std::env::args().nth(2).is_some_and(|a| a == "专项") {
        let mut worst = vec![];
        let mut all = Run { seconds: 0., frames: vec![], busy: 0., worst: Default::default() };
        for _ in 0..10 {
            mock.jump("pick", false);
            run(&mut cx, 1.);
            mock.jump("final", false);
            let one = run(&mut cx, 1.);
            worst.push(one.frames.iter().copied().fold(0., f64::max));
            all.seconds += one.seconds;
            all.busy += one.busy;
            all.frames.extend(one.frames);
        }
        report("锁定后 1 秒", &all);
        // 第一次要读图，单独看
        println!("    每次最慢一帧 {worst:.1?}");
        for _ in 0..3 {
            mock.jump("cards", false);
            run(&mut cx, 1.5);
            report("悬停卡片", &sweep_cards(&mut cx, window.into(), card_y));
        }
        cx.update(|cx| store.read(cx).shutdown());
        let _ = std::fs::remove_dir_all(dir);
        return Ok(());
    }
    mock.jump("planning", false);
    report("进选人头 3 秒", &run(&mut cx, 3.0));
    report("选人中（稳定后）", &run(&mut cx, 6.0));
    // 鼠标真的在格子上来回扫，每帧挪一点
    let area = |cx: &mut HeadlessAppContext| {
        let champ = cx.update(|cx| window.read(cx).map(|r| r.champ.clone())).expect("窗口还在");
        cx.update_window(window.into(), |_, w, cx| champ.read(cx).grid_place(w, cx)).ok().flatten().expect("这时应当有格子")
    };
    let at = area(&mut cx);
    let sweep = |t: f64| {
        let (x, y) = ((t * 0.7).fract() as f32, (t * 0.09).fract() as f32);
        point(at.left() + at.size.width * (0.04 + 0.9 * x), at.top() + px(120.) + (at.size.height - px(160.)) * y)
    };
    let hover = drive(&mut cx, 5.0, |cx, t| send(cx, window.into(), mouse(sweep(t))));
    report("连续悬停格子", &hover);
    if std::env::args().nth(2).is_some_and(|a| a == "格子") {
        let (mut hovers, mut picks) = (vec![], vec![]);
        for i in 0..5 {
            hovers.push(drive(&mut cx, 4.0, |cx, t| send(cx, window.into(), mouse(sweep(t)))));
            let mut step = 0;
            picks.push(drive(&mut cx, 4.0, |cx, t| {
                if t >= step as f64 * 0.4 {
                    let id = [103, 64, 157, 222, 412, 86, 99, 11, 25, 53][(step + i) % 10];
                    step += 1;
                    cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::Hover(id), cx)));
                }
            }));
        }
        for (name, all) in [("反复悬停格子", hovers), ("反复点选英雄", picks)] {
            let mut sum = Run { seconds: 0., frames: vec![], busy: 0., worst: Default::default() };
            for one in all {
                sum.seconds += one.seconds;
                sum.busy += one.busy;
                sum.frames.extend(one.frames);
            }
            report(name, &sum);
        }
        cx.update(|cx| store.read(cx).shutdown());
        let _ = std::fs::remove_dir_all(dir);
        return Ok(());
    }
    let mut dir_down = 0;
    let scroll = drive(&mut cx, 4.0, |cx, _| {
        dir_down += 1;
        let step = if dir_down / 60 % 2 == 0 { -28. } else { 28. };
        let event = ScrollEvent {
            position: at.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(step))),
            modifiers: Default::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        };
        send(cx, window.into(), PlatformInput::Scroll(event));
    });
    report("滚动格子", &scroll);
    // 每 0.4 秒点选一个英雄，背景原画跟着换
    let mut step = 0;
    let pick = drive(&mut cx, 4.0, |cx, t| {
        if t >= step as f64 * 0.4 {
            let id = [103, 64, 157, 222, 412, 86, 99, 11, 25, 53][step % 10];
            step += 1;
            cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::Hover(id), cx)));
        }
    });
    report("连续点选英雄", &pick);
    // 边悬停边让数据不停地变：每 0.4 秒换一个队友看、改一次对面分路，战绩和出装随之陆续到达
    mock.remote().slow(150);
    let mut step = 0;
    let arriving = drive(&mut cx, 5.0, |cx, t| {
        if t >= step as f64 * 0.4 {
            step += 1;
            cx.update(|cx| {
                insight.update(cx, |i, cx| {
                    i.look([0, 1, 3, 4][step % 4], cx);
                    if let Some(e) = i.draft.enemies.first() {
                        i.lane(e.cell, Some(insights::Lane::ALL[step % 5]));
                    }
                })
            });
        }
        send(cx, window.into(), mouse(sweep(t)));
    });
    report("数据到达时悬停", &arriving);
    mock.remote().slow(0);
    send(&mut cx, window.into(), mouse(point(px(4.), px(4.))));
    mock.jump("final", false);
    report("锁定后（稳定）", &run(&mut cx, 4.0));
    let mut step = 0;
    let skins = drive(&mut cx, 4.0, |cx, t| {
        if t >= step as f64 * 0.5 {
            step += 1;
            cx.update(|cx| {
                store.update(cx, |s, cx| {
                    let ids: Vec<i64> = s.model.skins.iter().filter(|s| s.unlocked).map(|s| s.id).collect();
                    if let Some(&id) = ids.get(step % ids.len().max(1)) {
                        s.act(Intent::Skin(id), cx);
                    }
                })
            });
        }
    });
    report("连续换皮肤", &skins);
    mock.jump("cards", false);
    report("海斗发牌 3 秒", &run(&mut cx, 3.0));
    let cards = sweep_cards(&mut cx, window.into(), card_y);
    report("海斗悬停卡片", &cards);
    mock.jump("bench", false);
    report("海斗备战席", &run(&mut cx, 5.0));
    cx.update(|cx| store.read(cx).shutdown());
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

struct Run {
    seconds: f64,
    frames: Vec<f64>,
    busy: f64,
    /// 最慢一帧：总计、绘制以外、各次绘制
    worst: (f64, f64, Vec<f64>),
}

fn mouse(position: Point<Pixels>) -> PlatformInput {
    PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers: Default::default() })
}

fn send(cx: &mut HeadlessAppContext, window: AnyWindowHandle, event: PlatformInput) {
    let _ = cx.update_window(window, |_, w, cx| w.dispatch_event(event, cx));
}

/// 鼠标在卡片上左右来回，每帧挪一点。
fn sweep_cards(cx: &mut HeadlessAppContext, window: AnyWindowHandle, y: f32) -> Run {
    drive(cx, 4.0, |cx, t| {
        let x = (t * 0.7).fract() as f32;
        send(cx, window, mouse(point(px(360. + 720. * x), px(y))));
    })
}

fn run(cx: &mut HeadlessAppContext, seconds: f64) -> Run {
    drive(cx, seconds, |_, _| ())
}

/// 跑一段时间，每帧先做一次 `each`（模拟用户操作），它的耗时也算在这一帧里。
fn drive(cx: &mut HeadlessAppContext, seconds: f64, mut each: impl FnMut(&mut HeadlessAppContext, f64)) -> Run {
    let start = Instant::now();
    let mut last = start;
    let mut out = Run { seconds, frames: vec![], busy: 0., worst: Default::default() };
    frames::drain();
    while start.elapsed().as_secs_f64() < seconds {
        let begin = Instant::now();
        cx.advance_clock(begin - last);
        last = begin;
        each(cx, start.elapsed().as_secs_f64());
        cx.run_until_parked();
        let total = begin.elapsed().as_secs_f64() * 1e3;
        let (draws, offloaded) = frames::drain();
        let draws: Vec<f64> = draws.iter().map(|d| d.as_secs_f64() * 1e3).collect();
        let sum: f64 = draws.iter().sum();
        let most = draws.iter().copied().fold(0., f64::max);
        let other = (total - sum - offloaded.as_secs_f64() * 1e3).max(0.);
        // 同一周期里的几次绘制只算最贵的一次
        out.busy += other + most;
        if !draws.is_empty() {
            out.frames.push(other + most);
            if other + most > out.worst.0 {
                out.worst = (other + most, other, draws);
            }
        }
        std::thread::sleep(TICK.saturating_sub(begin.elapsed()));
    }
    out
}

fn report(name: &str, run: &Run) {
    let mut f = run.frames.clone();
    f.sort_by(f64::total_cmp);
    let at = |q: f64| f.get(((f.len() as f64 - 1.) * q).round() as usize).copied().unwrap_or(0.);
    println!(
        "{name:<18}{:>6}{:>9.2}{:>9.2}{:>9.2}{:>9}{:>9.1} ms/s",
        f.len(),
        at(0.5),
        at(0.95),
        at(1.),
        f.iter().filter(|&&v| v > 16.7).count(),
        run.busy / run.seconds
    );
    if std::env::var_os("JANK_DETAIL").is_some() {
        println!("    最慢一帧：绘制以外 {:.1}，各次绘制 {:.1?}", run.worst.1, run.worst.2);
    }
}
