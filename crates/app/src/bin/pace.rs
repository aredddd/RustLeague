//! 真实窗口的滚动测量：在选人格子上匀速来回滚，记下起止时刻和每帧绘制耗时。
//! 真正上屏的时刻由 tools/pace/present.m 记，用法见 tools/pace/run.py。
//! 用法：pace <输出文件> <front|back|app|focus> [每秒滚动次数，默认 120；0 是停在大厅不动]
//! front 等同窗口在前台，back 是图形库对后台窗口的默认限制，app 用程序自己的窗口设置，focus 真的拿到焦点。
//! 窗口默认放在最宽的屏上，环境变量 PACE_MAIN 放到主屏。
//!
//! 滚动事件由另一个线程定时发出，不跟着出帧走，和真鼠标一样。

use std::{cell::RefCell, fmt::Write as _, rc::Rc, sync::Arc, time::Duration};

use app::{frames, root::Root, store::Store};
use gpui::{
    AnyWindowHandle, AppContext, Bounds, Modifiers, PlatformInput, QuitMode, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase,
    WindowBounds, WindowOptions, point, px, size,
};
use lcu::{Engine, discover::DirSource, engine::EngineConfig};
use mock_lcu::{Mock, Script};

const SIZE: (f32, f32) = (1440., 810.);
const SECONDS: f64 = 6.;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (out, mode) = (args.next().unwrap_or("pace.csv".into()), args.next().unwrap_or("app".into()));
    let rate: f64 = args.next().and_then(|a| a.parse().ok()).unwrap_or(120.);
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let dir = std::env::temp_dir().join(format!("lol-pace-{}", std::process::id()));
    let mock = runtime.block_on(Mock::start(&dir, Script { dodges: 0, rebounds: 0, ..Script::default() }))?;
    gpui_platform::application().with_quit_mode(QuitMode::Explicit).run(move |cx| {
        app::init(cx);
        let source = Arc::new(DirSource(dir.clone()));
        let feed = app::insight::feed(source.clone(), None, Some(&dir));
        let (engine, events) = Engine::spawn(EngineConfig { source, wanted: flow::model::wanted, on_credentials: feed.hook });
        let store = cx.new(|cx| Store::new(engine, events, cx));
        let insight = cx.new(|cx| app::insight::Insight::new(store.clone(), feed.insights, feed.updates, None, cx));
        // 放在 60 赫兹的外接屏底边，离边两点，不跨屏
        let display = match std::env::var_os("PACE_MAIN") {
            Some(_) => cx.primary_display(),
            None => cx.displays().into_iter().max_by(|a, b| a.bounds().size.width.partial_cmp(&b.bounds().size.width).unwrap()),
        };
        let area = display.as_ref().map(|d| d.bounds()).unwrap_or_default();
        let origin = point(area.left() + (area.size.width - px(SIZE.0)) / 2., area.bottom() - px(SIZE.1 + 4.));
        let bounds = Some(WindowBounds::Windowed(Bounds { origin, size: size(px(SIZE.0), px(SIZE.1)) }));
        let base = match mode.as_str() {
            "app" | "focus" => app::shell::window_options(None, cx),
            _ => WindowOptions::default(),
        };
        let mut options = WindowOptions {
            window_bounds: bounds,
            display_id: display.map(|d| d.id()),
            titlebar: None,
            focus: mode == "focus",
            ..base
        };
        if mode == "front" {
            // 前台和后台在出帧上只差这一个限制，这样测不用抢键盘焦点
            options.inactive_frame_interval = None;
        }
        let s = store.clone();
        let opened = cx.open_window(options, move |_, cx| cx.new(|cx| Root::new(s, insight, cx)));
        cx.spawn(async move |cx| {
            let window: AnyWindowHandle = opened.await.expect("窗口打开失败").into();
            match mode == "focus" {
                true => cx.update(|cx| cx.activate(true)),
                false => send_back(),
            }
            let timer = cx.background_executor().clone();
            let sleep = move |ms| timer.timer(Duration::from_millis(ms));
            sleep(2_000).await;
            if rate > 0. {
                mock.jump("pick", true);
            }
            sleep(3_000).await;
            let scroll = |step: f32, cx: &mut gpui::AsyncApp| {
                let event = PlatformInput::Scroll(ScrollEvent {
                    position: point(px(720.), px(400.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(step))),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                    source: ScrollSource::Pointer,
                });
                let _ = cx.update(|cx| window.update(cx, |_, w, cx| w.dispatch_event(event, cx)));
            };
            // 先停在中间，来回滚都碰不到头
            scroll(-600., cx);
            sleep(1_500).await;
            let (tx, rx) = async_channel::unbounded();
            std::thread::spawn(move || {
                if rate <= 0. {
                    std::thread::sleep(Duration::from_secs_f64(SECONDS));
                    return;
                }
                let (start, step) = (clock(), (1200. / rate) as f32);
                for i in 0.. {
                    let due = start + i as f64 / rate;
                    std::thread::sleep(Duration::from_secs_f64((due - clock()).max(0.)));
                    // 每秒滚 1200 点，每 1 秒掉头
                    let step = if ((due - start) as u32).is_multiple_of(2) { -step } else { step };
                    if clock() - start > SECONDS || tx.send_blocking((clock(), step)).is_err() {
                        break;
                    }
                }
            });
            frames::collect();
            frames::drain();
            let log = Rc::new(RefCell::new(String::new()));
            let _ = cx.update(|cx| window.update(cx, |_, w, _| watch(log.clone(), w)));
            let start = clock();
            while let Ok((sent, step)) = rx.recv().await {
                let _ = writeln!(log.borrow_mut(), "event,{sent:.6},{:.6}", clock());
                scroll(step, cx);
            }
            let (end, active) = (clock(), cx.update(|cx| window.update(cx, |_, w, _| w.is_window_active())).unwrap_or(false));
            let text = format!("span,{start:.6},{end:.6},{}\n{}", active as u8, log.borrow());
            std::fs::write(&out, text).expect("写不了结果");
            sleep(200).await;
            cx.update(|cx| {
                store.read(cx).shutdown();
                cx.quit();
            });
            let _ = std::fs::remove_dir_all(&dir);
        })
        .detach();
    });
    Ok(())
}

/// 每次刷新记一笔：时刻、主线程到此刻用掉的处理器毫秒数，以及上一次刷新里画了多久（没画就是空的）。
fn watch(log: Rc<RefCell<String>>, window: &mut gpui::Window) {
    window.on_next_frame(move |w, _| {
        let took: Vec<String> = frames::drain().0.iter().map(|d| format!("{:.3}", d.as_secs_f64() * 1e3)).collect();
        let _ = writeln!(log.borrow_mut(), "tick,{:.6},{},{:.3}", clock(), took.join("+"), cpu());
        watch(log, w);
    });
}

/// 和录屏时间戳同一个时钟，秒。
fn clock() -> f64 {
    read_clock(8) / 1e9 // CLOCK_UPTIME_RAW
}

/// 这个线程真正占用处理器的时间，毫秒。
fn cpu() -> f64 {
    read_clock(16) / 1e6 // CLOCK_THREAD_CPUTIME_ID
}

#[cfg(target_os = "macos")]
fn read_clock(id: i32) -> f64 {
    unsafe extern "C" {
        fn clock_gettime_nsec_np(clock: i32) -> u64;
    }
    (unsafe { clock_gettime_nsec_np(id) }) as f64
}

#[cfg(not(target_os = "macos"))]
fn read_clock(_: i32) -> f64 {
    0.
}

/// 把窗口放到别的程序后面，不挡着人用电脑。录屏录的是窗口本身，被挡住也完整；
/// 但要露出一点边，全被挡住系统就不让它画了。
#[cfg(target_os = "macos")]
fn send_back() {
    use std::ffi::{CStr, c_char, c_void};
    type Id = *mut c_void;
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn objc_msgSend();
    }
    let get = |to: Id, name: &CStr| unsafe {
        let call: extern "C" fn(Id, Id) -> Id = std::mem::transmute(objc_msgSend as *const ());
        call(to, sel_registerName(name.as_ptr()))
    };
    unsafe {
        let app = get(objc_getClass(c"NSApplication".as_ptr()), c"sharedApplication");
        let window = get(get(app, c"windows"), c"firstObject");
        let call: extern "C" fn(Id, Id, Id) = std::mem::transmute(objc_msgSend as *const ());
        call(window, sel_registerName(c"orderBack:".as_ptr()), std::ptr::null_mut());
    }
}

#[cfg(not(target_os = "macos"))]
fn send_back() {}
