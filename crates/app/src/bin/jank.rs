//! 选人帧耗时测量：模拟后台按真客户端的事件频率推送，真界面离屏绘制，逐帧计时。
//! 用法：jank [真图|画图]
//!
//! 离屏时每处理完一批消息就会画一次，真窗口则是一个刷新周期最多画一次，
//! 所以这里按 60 赫兹把同一周期里的多次绘制折算成一次，并扣掉本来在后台线程做的解码。

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use app::{
    frames,
    root::{Root, Tab},
    store::Store,
};
use flow::model::Intent;
use gpui::{AppContext, HeadlessAppContext, px, size};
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
    let (engine, events) = Engine::spawn(EngineConfig {
        source: Arc::new(DirSource(dir.clone())),
        wanted: flow::model::wanted,
        on_credentials: Box::new(|_| {}),
    });
    let store = cx.update(|cx| cx.new(|cx| Store::new(engine, events, cx)));
    let s = store.clone();
    let window = cx.open_window(size(px(1440.), px(900.)), move |_, cx| cx.new(|cx| Root::new(s, cx)))?;
    frames::collect();
    run(&mut cx, 3.0);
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
    mock.jump("planning", false);
    report("进选人头 3 秒", &run(&mut cx, 3.0));
    report("选人中（稳定后）", &run(&mut cx, 6.0));
    // 鼠标扫过格子，每 0.4 秒换一张全屏原画
    let mut sweep = Run { seconds: 4., frames: vec![], busy: 0., worst: Default::default() };
    for i in 0..10usize {
        cx.update(|cx| {
            store.update(cx, |s, cx| {
                s.preview = Some([103, 64, 157, 222, 412, 86, 99, 11, 25, 53][i]);
                cx.notify();
            })
        });
        let part = run(&mut cx, 0.4);
        sweep.busy += part.busy;
        sweep.frames.extend(part.frames);
        if part.worst.0 > sweep.worst.0 {
            sweep.worst = part.worst;
        }
    }
    report("连续悬停换原画", &sweep);
    cx.update(|cx| store.update(cx, |s, _| s.preview = None));
    mock.jump("final", false);
    report("锁定后换皮肤界面", &run(&mut cx, 5.0));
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

fn run(cx: &mut HeadlessAppContext, seconds: f64) -> Run {
    let start = Instant::now();
    let mut last = start;
    let mut out = Run { seconds, frames: vec![], busy: 0., worst: Default::default() };
    frames::drain();
    while start.elapsed().as_secs_f64() < seconds {
        let begin = Instant::now();
        cx.advance_clock(begin - last);
        last = begin;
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
