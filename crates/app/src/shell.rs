//! 应用层：窗口的打开与关闭、托盘、和看门狗的配合。

use std::{path::PathBuf, sync::Arc};

use flow::{Intent, UxMode};
use gpui::{
    App, AppContext, Bounds, Entity, Global, Subscription, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions, point, px,
    size,
};
use lcu::{Engine, discover::ProcessSource, engine::EngineConfig};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

use crate::{
    insight::{self, Feed, Insight},
    root::Root,
    store::{Store, WindowRequest},
    watchdog::Watchdog,
};

struct Shell {
    store: Entity<Store>,
    insight: Entity<Insight>,
    window: Option<WindowHandle<Root>>,
    /// 缩到托盘前的位置，回来时还在原处
    bounds: Option<WindowBounds>,
    _tray: Option<TrayIcon>,
    _watch: Vec<Subscription>,
}

impl Global for Shell {}

enum TrayAction {
    Open,
    Official,
    /// 官方界面只收起、不关闭
    Keep(bool),
    /// 提示音开关
    Sound(bool),
    Quit,
}

/// 这个文件在，就表示用户选了“只收起不关闭”。
fn keep_file() -> std::path::PathBuf {
    crate::diag::path().with_file_name(crate::diag::KEEP)
}

/// `mock` 是模拟后台的目录，真客户端为空。
pub fn launch(source: Arc<dyn ProcessSource>, mock: Option<PathBuf>, cx: &mut App) {
    crate::diag::start();
    crate::sound::load_muted();
    crate::init(cx);
    let dog = Watchdog::spawn();
    let teller = dog.clone();
    let data = crate::diag::path().parent().map(|p| p.to_path_buf());
    let Feed { insights, updates, hook } = insight::feed(source.clone(), data.clone(), mock.as_deref());
    let path_source = source.clone();
    let (engine, events) = Engine::spawn(EngineConfig {
        source,
        wanted: flow::model::wanted,
        on_credentials: Box::new(move |c| {
            if c.is_some()
                && let Some(dir) = path_source.client_dir()
            {
                crate::launcher::remember_client_dir(&dir);
            }
            teller.credentials(c);
            hook(c);
        }),
    });
    let store = cx.new(|cx| Store::new(engine, events, cx));
    let insight = cx.new(|cx| Insight::new(store.clone(), insights, updates, data.map(|d| d.join("auto.json")), cx));
    if keep_file().exists() {
        crate::diag::line(format_args!("设置：官方界面只收起不关闭"));
        store.update(cx, |s, cx| s.act(Intent::KeepUx(true), cx));
    }
    let watch = vec![
        cx.subscribe(&store, |_, request, cx| match request {
            WindowRequest::Show(focus) => show(*focus, cx),
            WindowRequest::Hide => hide(cx),
        }),
        cx.observe(&store, move |store, cx| {
            dog.set_ours(matches!(store.read(cx).model.ux.mode, UxMode::Ours | UxMode::GaveUp));
        }),
    ];
    let tray = tray(cx).inspect_err(|e| eprintln!("托盘图标创建失败：{e}")).ok();
    cx.set_global(Shell { store, insight, window: None, bounds: None, _tray: tray, _watch: watch });
    show(true, cx);
}

/// 主窗口的设置。
pub fn window_options(saved: Option<WindowBounds>, cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(
            saved.unwrap_or_else(|| WindowBounds::Windowed(Bounds::centered(None, size(px(1440.), px(900.)), cx))),
        ),
        window_min_size: Some(size(px(1240.), px(760.))),
        titlebar: Some(TitlebarOptions {
            title: Some("RustLeague".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(16.), px(16.))),
        }),
        // 图形库默认把不在前台的窗口限到每秒 30 帧，滚轮和悬停一眼能看出来卡。
        // 我们静止时本来就不重画，用不着这个限制
        inactive_frame_interval: None,
        // 省电模式默认也是 30 帧，放宽到 60
        low_power_frame_interval: Some(std::time::Duration::from_micros(16_667)),
        ..Default::default()
    }
}

/// 打开窗口；已经开着时，只有 `focus` 为真才提到前台。
pub fn show(focus: bool, cx: &mut App) {
    let shell = cx.global::<Shell>();
    if let Some(window) = shell.window
        && window
            .update(cx, |_, window, _| {
                if focus {
                    window.activate_window();
                }
            })
            .is_ok()
    {
        crate::diag::line(format_args!("{}", if focus { "窗口提到前台" } else { "窗口不抢前台" }));
        if focus {
            cx.activate(true);
        }
        return;
    }
    let shell = cx.global::<Shell>();
    let (store, insight, saved) = (shell.store.clone(), shell.insight.clone(), shell.bounds);
    let options = WindowOptions { focus, ..window_options(saved, cx) };
    let opened = cx.open_window(options, move |window, cx| {
        window.on_window_should_close(cx, |_, cx| {
            // 用户点关闭就是退出；官方界面由看门狗恢复
            cx.quit();
            true
        });
        cx.new(|cx| Root::new(store, insight, cx))
    });
    cx.spawn(async move |cx| match opened.await {
        Ok(window) => cx.update(|cx| {
            cx.global_mut::<Shell>().window = Some(window);
            crate::diag::line(format_args!("窗口已打开"));
            if focus {
                cx.activate(true);
            }
        }),
        Err(e) => {
            crate::diag::line(format_args!("窗口打开失败：{e:#}"));
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

/// 进入对局：窗口整个关掉，图片全部释放，只剩后台连接和托盘图标。
fn hide(cx: &mut App) {
    crate::diag::line(format_args!("进入对局，关闭窗口"));
    #[cfg(target_os = "windows")]
    unsafe {
        // 游戏由后台拉起，提前允许它把自己放到最前面。
        use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    if let Some(window) = cx.global_mut::<Shell>().window.take() {
        let bounds = window
            .update(cx, |_, window, _| {
                let bounds = window.window_bounds();
                window.remove_window();
                bounds
            })
            .ok();
        cx.global_mut::<Shell>().bounds = bounds;
    }
    let store = cx.global::<Shell>().store.clone();
    cx.defer(move |cx| store.update(cx, |s, cx| s.release_pictures(cx)));
}

fn tray(cx: &mut App) -> anyhow::Result<TrayIcon> {
    let menu = Menu::new();
    let open = MenuItem::new("打开 RustLeague", true, None);
    let official = MenuItem::new("切回官方界面", true, None);
    let quit = MenuItem::new("退出并恢复官方界面", true, None);
    let keep = CheckMenuItem::new("官方界面只收起不关闭", true, keep_file().exists(), None);
    let sound = CheckMenuItem::new("提示音", true, !crate::sound::muted(), None);
    menu.append_items(&[&open, &official, &keep, &sound, &PredefinedMenuItem::separator(), &quit])?;

    let (tx, rx) = async_channel::unbounded();
    let from_menu = tx.clone();
    let (open, official, quit, keep_id, sound_id) =
        (open.id().clone(), official.id().clone(), quit.id().clone(), keep.id().clone(), sound.id().clone());
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        let action = match e.id {
            id if id == open => TrayAction::Open,
            id if id == official => TrayAction::Official,
            id if id == quit => TrayAction::Quit,
            // 点一下就反过来，以文件为准，不依赖菜单自己的勾选状态
            id if id == keep_id => TrayAction::Keep(!keep_file().exists()),
            id if id == sound_id => TrayAction::Sound(crate::sound::muted()),
            _ => return,
        };
        let _ = from_menu.try_send(action);
    })));
    TrayIconEvent::set_event_handler(Some(move |e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            let _ = tx.try_send(TrayAction::Open);
        }
    }));
    cx.spawn(async move |cx| {
        while let Ok(action) = rx.recv().await {
            cx.update(|cx| match action {
                TrayAction::Open => show(true, cx),
                TrayAction::Keep(on) => {
                    let _ = if on { std::fs::write(keep_file(), "") } else { std::fs::remove_file(keep_file()) };
                    crate::diag::line(format_args!("设置：官方界面{}", if on { "只收起不关闭" } else { "在大厅里关闭" }));
                    let store = cx.global::<Shell>().store.clone();
                    store.update(cx, |s, cx| s.act(Intent::KeepUx(on), cx));
                }
                TrayAction::Sound(enable) => {
                    crate::sound::set_muted(!enable);
                    if enable {
                        crate::sound::play(crate::sound::Sound::Click);
                    }
                    let store = cx.global::<Shell>().store.clone();
                    store.update(cx, |_, cx| cx.notify());
                }
                TrayAction::Official => {
                    let store = cx.global::<Shell>().store.clone();
                    store.update(cx, |s, cx| s.act(Intent::HandBack, cx));
                }
                TrayAction::Quit => cx.quit(),
            });
        }
    })
    .detach();
    Ok(TrayIconBuilder::new()
        .with_tooltip("RustLeague")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_icon(icon()?)
        .build()?)
}

/// 取 exe 里的 1 号图标，尺寸由系统按缩放比例挑。
#[cfg(windows)]
fn icon() -> anyhow::Result<Icon> {
    Ok(Icon::from_resource(1, None)?)
}

/// 其他系统的程序没有图标资源，用同一张图缩小。
#[cfg(not(windows))]
fn icon() -> anyhow::Result<Icon> {
    const N: u32 = 64;
    let picture = image::load_from_memory(include_bytes!("../assets/icon/icon-512.png"))?;
    let picture = picture.resize(N, N, image::imageops::FilterType::Lanczos3).into_rgba8();
    Ok(Icon::from_rgba(picture.into_raw(), N, N)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn an_unfocused_window_is_not_held_to_thirty_frames(cx: &mut gpui::TestAppContext) {
        let options = cx.update(|cx| window_options(None, cx));
        assert_eq!(options.inactive_frame_interval, None);
        assert!(options.low_power_frame_interval.is_some_and(|i| i.as_millis() <= 17));
    }
    #[cfg(not(windows))]
    #[test]
    fn the_tray_icon_loads() {
        assert!(icon().is_ok());
    }
}
