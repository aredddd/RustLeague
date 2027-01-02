//! 应用层：单实例唤醒、单窗口防重、进对局彻底释放 GPU/VSync、原生音频静音同步、托盘与干净退出。

use std::{path::PathBuf, sync::Arc, time::Duration};

use flow::{Intent, UxMode};
use gpui::{
    App, AppContext, Bounds, Entity, Global, GraphicalEnvironment, Subscription, TitlebarOptions, WindowBounds, WindowHandle,
    WindowOptions, WindowingRequest, point, px, size,
};
use lcu::{Engine, discover::ProcessSource, engine::EngineConfig};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

use crate::{
    insight::{self, Feed, Insight},
    instance::SingleInstance,
    root::Root,
    store::{Store, WindowRequest},
    update::Updater,
    ux_suppress::{RestoreMode, UxSuppressor},
    watchdog::Watchdog,
};

struct Shell {
    store: Entity<Store>,
    insight: Entity<Insight>,
    updater: Option<Entity<Updater>>,
    dog: Watchdog,
    window: Option<WindowHandle<Root>>,
    /// 异步建窗进行中：防止短时间内多次 `Show` 打开多个窗口导致任务栏残留无法关闭的窗口
    opening: bool,
    pending_focus: bool,
    /// 当前是否要求处于隐藏态（例如对局中）：若建窗异步完成时已进入隐藏态，立刻关闭之
    want_hidden: bool,
    /// 是否正在退出
    quitting: bool,
    /// 上一次设定的原生客户端静音目标态与 ux_running（仅在 ux_running 为真时开启 0.5s 补扫，大厅空闲零开销）
    ux_audio_state: (bool, bool),
    /// 静音补扫任务的代次：状态切换即自增，旧任务看到代次不符即自行退出
    ux_mute_gen: u64,
    /// Windows 事件驱动原生窗口毫秒级压制器（零 DLL 注入，100% 可逆还原）
    suppressor: UxSuppressor,
    /// 本次接管周期是否已温和最小化过 WeGame 主窗口
    wegame_minimized: bool,
    /// 缩到托盘前的位置，回来时还在原处
    bounds: Option<WindowBounds>,
    tray: Option<TrayIcon>,
    tray_update: Option<MenuItem>,
    instance: Option<SingleInstance>,
    _watch: Vec<Subscription>,
}

impl Global for Shell {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuitKind {
    /// 默认退出：若在局外且由我们接管，由看门狗恢复官方界面
    RestoreOfficial,
    /// 仅退出 RustLeague，不拉起官方界面
    OnlyRustLeague,
    /// 正常请求官方客户端后台与界面一同退出（仅对局外生效，不碰游戏本体）
    QuitAll,
    /// 自动更新后重启：不恢复官方界面，由新进程接管
    Restart,
}

enum TrayAction {
    Open,
    Official,
    /// 官方界面只收起、不关闭
    Keep(bool),
    /// 提示音开关
    Sound(bool),
    /// 检查更新 / 安装已发现的新版本
    UpdateClick,
    Quit(QuitKind),
}

/// 这个文件在，就表示用户选了“只收起不关闭”。
fn keep_file() -> std::path::PathBuf {
    crate::diag::path().with_file_name(crate::diag::KEEP)
}

pub(crate) fn keep_ux_enabled() -> bool {
    if cfg!(test) || cfg!(feature = "shots") {
        return false;
    }
    keep_file().exists()
}

pub(crate) fn set_keep_ux(on: bool, cx: &mut App) {
    if !cfg!(test) && !cfg!(feature = "shots") {
        let _ = if on { std::fs::write(keep_file(), "") } else { std::fs::remove_file(keep_file()) };
    }
    crate::diag::line(format_args!("设置：官方界面{}", if on { "只收起不关闭" } else { "在大厅里关闭" }));
    if cx.has_global::<Shell>() {
        let store = cx.global::<Shell>().store.clone();
        store.update(cx, |s, cx| s.act(Intent::KeepUx(on), cx));
    }
}

/// 顶栏退出菜单调用，与托盘三档退出行为完全一致。
pub(crate) fn request_quit(kind: QuitKind, cx: &mut App) {
    if cx.has_global::<Shell>() {
        quit(kind, cx);
    }
}

/// `mock` 是模拟后台的目录，真客户端为空。
pub fn launch(source: Arc<dyn ProcessSource>, mock: Option<PathBuf>, instance: Option<SingleInstance>, cx: &mut App) {
    crate::diag::start();
    crate::sound::load_muted();
    crate::sound::load_bgm();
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
    let updater = cx.new(|cx| Updater::new(store.clone(), mock.is_none(), cx));
    if keep_file().exists() {
        crate::diag::line(format_args!("设置：官方界面只收起不关闭"));
        store.update(cx, |s, cx| s.act(Intent::KeepUx(true), cx));
    }
    let watch_dog = dog.clone();
    let watch = vec![
        cx.subscribe(&store, |_, request, cx| match request {
            WindowRequest::Show(focus) => show(*focus, cx),
            WindowRequest::Hide => hide(cx),
        }),
        cx.observe(&store, move |store, cx| {
            let (ours, want_mute, ux_running, want_suppress, restore_mode, connected, in_game) = {
                let model = &store.read(cx).model;
                // 对局中绝不让看门狗把官方界面拉回前台盖住游戏
                let ours = matches!(model.ux.mode, UxMode::Ours | UxMode::GaveUp) && !model.phase.in_game();
                let want_mute = model.connected && model.ux.mode == UxMode::Ours && !model.ux.yielded;
                let want_suppress = model.should_suppress_ux();
                let restore_mode = if model.ux.mode == UxMode::Official
                    || (model.connected && !model.phase.in_game() && (model.ux.mode == UxMode::GaveUp || model.ux.yielded))
                {
                    RestoreMode::Foreground
                } else {
                    RestoreMode::None
                };
                (ours, want_mute, model.ux_running, want_suppress, restore_mode, model.connected, model.phase.in_game())
            };
            watch_dog.set_ours(ours);
            sync_ux_audio(want_mute, ux_running, cx);
            if cx.has_global::<Shell>() {
                let shell = cx.global_mut::<Shell>();
                shell.suppressor.sync(want_suppress, ux_running, restore_mode);
                if !connected {
                    shell.wegame_minimized = false;
                } else if ours && !in_game && !shell.wegame_minimized {
                    shell.wegame_minimized = true;
                    cx.background_spawn(async {
                        crate::launcher::minimize_wegame_window();
                    })
                    .detach();
                }
            }
        }),
    ];
    // 二次启动唤醒已有实例
    if let Some(guard) = &instance {
        let (wake_tx, wake_rx) = async_channel::bounded::<()>(4);
        guard.on_wake(wake_tx);
        cx.spawn(async move |cx| {
            while wake_rx.recv().await.is_ok() {
                cx.update(|cx| show(true, cx));
            }
        })
        .detach();
    }
    let (tray, tray_update) = tray(cx).inspect_err(|e| eprintln!("托盘图标创建失败：{e}")).ok().unzip();
    cx.set_global(Shell {
        store,
        insight,
        updater: Some(updater.clone()),
        dog,
        window: None,
        opening: false,
        pending_focus: false,
        want_hidden: false,
        quitting: false,
        ux_audio_state: (false, false),
        ux_mute_gen: 0,
        suppressor: UxSuppressor::spawn(),
        wegame_minimized: false,
        bounds: None,
        tray,
        tray_update,
        instance,
        _watch: watch,
    });
    cx.observe(&updater, |updater, cx| {
        let (label, enabled) = (updater.read(cx).tray_label(), updater.read(cx).tray_enabled());
        if let Some(item) = &cx.global::<Shell>().tray_update {
            item.set_text(label);
            item.set_enabled(enabled);
        }
    })
    .detach();
    show(true, cx);
}

/// 界面层拿更新器实体（未初始化时为空）。
pub(crate) fn updater(cx: &App) -> Option<Entity<Updater>> {
    cx.try_global::<Shell>().and_then(|s| s.updater.clone())
}

/// 自动更新替换完 exe 后，以“重启”方式退出，让新进程接管。
pub(crate) fn quit_for_update(cx: &mut App) {
    if cx.has_global::<Shell>() {
        quit(QuitKind::Restart, cx);
    }
}

/// 同步原生客户端（`LeagueClientUx` / `LeagueClientUxRender`）的 Windows 音量合成器静音态：
/// 接管期间（含选人、进对局和对局中）在原生界面进程存活时持续静音，切回官方、让出或退出时立即恢复。
/// 大厅关闭原生界面进程后自动停掉 0.5 秒补扫，保持空闲零 CPU 占用；原生界面一旦拉起立刻静音并补扫新会话。
fn sync_ux_audio(want_mute: bool, ux_running: bool, cx: &mut App) {
    const TICK: Duration = Duration::from_millis(500);
    if !cx.has_global::<Shell>() {
        return;
    }
    let shell = cx.global_mut::<Shell>();
    let target = (want_mute, ux_running);
    if shell.ux_audio_state == target {
        return;
    }
    let prev_mute = shell.ux_audio_state.0;
    shell.ux_audio_state = target;
    shell.ux_mute_gen = shell.ux_mute_gen.wrapping_add(1);
    let epoch = shell.ux_mute_gen;
    let need_immediate = (want_mute && ux_running) || (!want_mute && prev_mute);
    if need_immediate {
        cx.background_spawn(async move {
            crate::ux_audio::set_ux_muted(want_mute);
        })
        .detach();
    }
    if want_mute && ux_running {
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let keep = cx.update(|cx| {
                    cx.has_global::<Shell>()
                        && cx.global::<Shell>().ux_audio_state == (true, true)
                        && cx.global::<Shell>().ux_mute_gen == epoch
                        && !cx.global::<Shell>().quitting
                });
                if !keep {
                    break;
                }
                cx.background_spawn(async {
                    crate::ux_audio::rescan_ux_muted();
                })
                .detach();
            }
        })
        .detach();
    }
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
        low_power_frame_interval: Some(Duration::from_micros(16_667)),
        ..Default::default()
    }
}

/// 打开窗口；已经开着时，只有 `focus` 为真且窗口不在前台才提到前台，避免与原生客户端互抢焦点。
pub fn show(focus: bool, cx: &mut App) {
    if cx.global::<Shell>().quitting {
        return;
    }
    cx.global_mut::<Shell>().want_hidden = false;
    if let Some(window) = cx.global::<Shell>().window {
        let ok = window.update(cx, |_, window, _| {
            if focus && !window.is_window_active() {
                window.activate_window();
            }
        });
        if ok.is_ok() {
            crate::diag::line(format_args!("{}", if focus { "窗口提到前台" } else { "窗口不抢前台" }));
            if focus {
                cx.activate(true);
            }
            return;
        }
        cx.global_mut::<Shell>().window = None;
    }
    // 防止已有窗口存在但句柄未同步时重复创建第二个任务栏图标
    if let Some(any) = cx.windows().into_iter().next() {
        let _ = any.update(cx, |_, window, _| {
            if focus && !window.is_window_active() {
                window.activate_window();
            }
        });
        if focus {
            cx.activate(true);
        }
        return;
    }
    let shell = cx.global_mut::<Shell>();
    if shell.opening {
        shell.pending_focus |= focus;
        return;
    }
    shell.opening = true;
    shell.pending_focus = focus;
    cx.spawn(async move |cx| {
        // 对局期间为了彻底停止 DWM/VSync 180Hz 锁帧释放了 GPU，回大厅前重新挂回窗口图形上下文
        let attach = cx.update(|cx| {
            let shell = cx.global_mut::<Shell>();
            if shell.quitting || shell.want_hidden {
                shell.opening = false;
                return None;
            }
            cx.graphical_environment()
                .is_none()
                .then(|| cx.request_windowing(WindowingRequest::Windowed(GraphicalEnvironment::detect())))
        });
        if let Some(task) = attach {
            let _ = task.await;
        }
        let open = cx.update(|cx| {
            let shell = cx.global_mut::<Shell>();
            if shell.quitting || shell.want_hidden {
                shell.opening = false;
                return None;
            }
            // 重新挂回 GPU 的等待期间若已有窗口被创建，直接复用，绝不二次建窗
            let want_focus = shell.pending_focus;
            if let Some(existing) = shell.window {
                if existing
                    .update(cx, |_, w, _| {
                        if want_focus && !w.is_window_active() {
                            w.activate_window();
                        }
                    })
                    .is_ok()
                {
                    cx.global_mut::<Shell>().opening = false;
                    if want_focus {
                        cx.activate(true);
                    }
                    return None;
                }
                cx.global_mut::<Shell>().window = None;
            }
            if let Some(any) = cx.windows().into_iter().next() {
                cx.global_mut::<Shell>().opening = false;
                let _ = any.update(cx, |_, w, _| {
                    if want_focus && !w.is_window_active() {
                        w.activate_window();
                    }
                });
                if want_focus {
                    cx.activate(true);
                }
                return None;
            }
            let shell = cx.global::<Shell>();
            let (store, insight, saved) = (shell.store.clone(), shell.insight.clone(), shell.bounds);
            let options = WindowOptions { focus: want_focus, ..window_options(saved, cx) };
            Some(cx.open_window(options, move |window, cx| {
                window.on_window_should_close(cx, |_, cx| {
                    quit(QuitKind::RestoreOfficial, cx);
                    true
                });
                cx.new(|cx| Root::new(store, insight, cx))
            }))
        });
        let Some(opened) = open else { return };
        match opened.await {
            Ok(window) => {
                cx.update(|cx| {
                    let shell = cx.global_mut::<Shell>();
                    shell.opening = false;
                    let want_focus = shell.pending_focus;
                    let quitting = shell.quitting;
                    let want_hidden = shell.want_hidden;
                    if quitting || want_hidden {
                        let _ = window.update(cx, |_, w, _| w.remove_window());
                        if !quitting {
                            schedule_headless(cx);
                        }
                        return;
                    }
                    shell.window = Some(window);
                    crate::diag::line(format_args!("窗口已打开"));
                    if want_focus {
                        cx.activate(true);
                    }
                });
            }
            Err(e) => {
                crate::diag::line(format_args!("窗口打开失败：{e:#}"));
                cx.update(|cx| {
                    cx.global_mut::<Shell>().opening = false;
                    quit(QuitKind::RestoreOfficial, cx);
                });
            }
        }
    })
    .detach();
}

/// 等待 `WindowsWindow::drop()` 在主线程执行完 `RevokeDragDrop` + `DestroyWindow` 后再释放 GPU 与 VSync 线程，
/// 避免在旧 HWND 销毁前先撤掉 D3D11/DirectComposition 会话。
fn schedule_headless(cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_millis(60)).await;
        let task = cx.update(|cx| {
            if !cx.has_global::<Shell>() {
                return None;
            }
            let shell = cx.global::<Shell>();
            (shell.want_hidden
                && !shell.quitting
                && !shell.opening
                && shell.window.is_none()
                && cx.windows().is_empty()
                && cx.graphical_environment().is_some())
            .then(|| cx.request_windowing(WindowingRequest::Headless))
        });
        if let Some(task) = task {
            match task.await {
                Ok(()) => crate::diag::line(format_args!("对局中已释放 GPU 与 VSync 线程")),
                Err(e) => crate::diag::line(format_args!("释放图形上下文跳过：{e:#}")),
            }
        }
    })
    .detach();
}

/// 进入对局：关闭全部窗口、释放图片，并切换 GPUI 为无头模式彻底停掉 VSyncProvider（`DwmFlush`）与 D3D11/DXGI 会话，
/// 防止 Windows DWM 合成器介入导致全屏/无边框游戏被锁在显示器刷新率（如 180 FPS）。
fn hide(cx: &mut App) {
    crate::diag::line(format_args!("进入对局，关闭窗口并释放图形上下文"));
    #[cfg(target_os = "windows")]
    unsafe {
        // 游戏由后台拉起，提前允许它把自己放到最前面。
        use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    let shell = cx.global_mut::<Shell>();
    shell.want_hidden = true;
    if let Some(window) = shell.window.take() {
        let bounds = window
            .update(cx, |_, window, _| {
                let bounds = window.window_bounds();
                window.remove_window();
                bounds
            })
            .ok();
        cx.global_mut::<Shell>().bounds = bounds;
    }
    // 清理可能残留的其他窗口，保证绝不留可见表面干扰游戏帧率
    for extra in cx.windows() {
        let _ = extra.update(cx, |_, window, _| window.remove_window());
    }
    let store = cx.global::<Shell>().store.clone();
    cx.defer(move |cx| store.update(cx, |s, cx| s.release_pictures(cx)));
    schedule_headless(cx);
}

/// 干净退出：立刻销毁托盘图标、恢复原生音频静音态、关闭全部窗口、停掉后台引擎并释放单实例锁。
fn quit(kind: QuitKind, cx: &mut App) {
    if cx.global::<Shell>().quitting {
        return;
    }
    let in_game = cx.global::<Shell>().store.read(cx).model.phase.in_game();
    if kind == QuitKind::QuitAll && in_game {
        let store = cx.global::<Shell>().store.clone();
        store.update(cx, |s, cx| {
            let now = s.now();
            s.model.toast(flow::model::ToastKind::Error, "对局进行中，暂不退出官方客户端".into(), now);
            cx.notify();
        });
        return;
    }
    let shell = cx.global_mut::<Shell>();
    shell.quitting = true;
    shell.want_hidden = true;
    shell.ux_audio_state = (false, false);
    shell.ux_mute_gen = shell.ux_mute_gen.wrapping_add(1);
    shell.tray = None;
    shell.instance = None;
    let restore = match kind {
        QuitKind::RestoreOfficial if !in_game => RestoreMode::Foreground,
        QuitKind::OnlyRustLeague if !in_game => RestoreMode::Minimized,
        _ => RestoreMode::None,
    };
    shell.suppressor.shutdown(restore);
    let dog = shell.dog.clone();
    let store = shell.store.clone();
    if matches!(kind, QuitKind::OnlyRustLeague | QuitKind::QuitAll | QuitKind::Restart) || in_game {
        dog.disarm();
    }
    if kind == QuitKind::QuitAll {
        store.update(cx, |s, cx| s.act(Intent::QuitClient, cx));
    }
    // 立刻停掉自身 BGM 并恢复原生客户端音量
    crate::sound::sync_bgm(crate::sound::BgmScene::Off);
    crate::ux_audio::set_ux_muted(false);
    // 销毁全部窗口，防止任务栏残留僵尸图标
    cx.global_mut::<Shell>().window = None;
    for w in cx.windows() {
        let _ = w.update(cx, |_, window, _| window.remove_window());
    }
    // 兜底：若平台消息循环卡住，1.5 秒后确保进程干净退出，不留僵尸任务栏图标
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(1_500));
        std::process::exit(0);
    });
    if kind == QuitKind::QuitAll {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_millis(350)).await;
            cx.update(|cx| {
                store.read(cx).shutdown();
                cx.quit();
            });
        })
        .detach();
    } else {
        store.read(cx).shutdown();
        cx.quit();
    }
}

fn tray(cx: &mut App) -> anyhow::Result<(TrayIcon, MenuItem)> {
    let menu = Menu::new();
    let open = MenuItem::new("打开 RustLeague", true, None);
    let official = MenuItem::new("切回官方界面", true, None);
    let keep = CheckMenuItem::new("官方界面只收起不关闭", true, keep_file().exists(), None);
    let sound = CheckMenuItem::new("提示音", true, !crate::sound::muted(), None);
    let update = MenuItem::new("检查更新", true, None);
    let quit_restore = MenuItem::new("退出并恢复官方界面", true, None);
    let quit_only = MenuItem::new("仅退出 RustLeague", true, None);
    let quit_all = MenuItem::new("退出全部（含官方客户端）", true, None);
    menu.append_items(&[
        &open,
        &official,
        &keep,
        &sound,
        &PredefinedMenuItem::separator(),
        &update,
        &PredefinedMenuItem::separator(),
        &quit_restore,
        &quit_only,
        &quit_all,
    ])?;

    let (tx, rx) = async_channel::unbounded();
    let from_menu = tx.clone();
    let (open, official, keep_id, sound_id, update_id, quit_restore, quit_only, quit_all) = (
        open.id().clone(),
        official.id().clone(),
        keep.id().clone(),
        sound.id().clone(),
        update.id().clone(),
        quit_restore.id().clone(),
        quit_only.id().clone(),
        quit_all.id().clone(),
    );
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        let action = match e.id {
            id if id == open => TrayAction::Open,
            id if id == official => TrayAction::Official,
            id if id == quit_restore => TrayAction::Quit(QuitKind::RestoreOfficial),
            id if id == quit_only => TrayAction::Quit(QuitKind::OnlyRustLeague),
            id if id == quit_all => TrayAction::Quit(QuitKind::QuitAll),
            id if id == update_id => TrayAction::UpdateClick,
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
                TrayAction::Keep(on) => set_keep_ux(on, cx),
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
                TrayAction::UpdateClick => {
                    if let Some(updater) = cx.global::<Shell>().updater.clone() {
                        updater.update(cx, |u, cx| u.trigger(cx));
                    }
                }
                TrayAction::Quit(kind) => quit(kind, cx),
            });
        }
    })
    .detach();
    Ok((
        TrayIconBuilder::new()
            .with_tooltip("RustLeague")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_icon(icon()?)
            .build()?,
        update,
    ))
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

    struct EmptySource;
    impl ProcessSource for EmptySource {
        fn client_pid(&self) -> Option<u32> {
            None
        }
        fn ux_command_lines(&self) -> Vec<Option<String>> {
            Vec::new()
        }
        fn lockfile(&self) -> Option<String> {
            None
        }
    }

    #[gpui::test]
    fn an_unfocused_window_is_not_held_to_thirty_frames(cx: &mut gpui::TestAppContext) {
        let options = cx.update(|cx| window_options(None, cx));
        assert_eq!(options.inactive_frame_interval, None);
        assert!(options.low_power_frame_interval.is_some_and(|i| i.as_millis() <= 17));
    }

    #[gpui::test]
    fn multi_game_hide_show_cycle_never_leaks_windows(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            crate::init(cx);
            let source: Arc<dyn ProcessSource> = Arc::new(EmptySource);
            let (engine, events) = Engine::spawn(EngineConfig {
                source: source.clone(),
                wanted: flow::model::wanted,
                on_credentials: Box::new(|_| {}),
            });
            let (insights, updates) = insights::Insights::spawn(insights::Config {
                cache: None,
                notes: None,
                endpoints: insights::Endpoints::mock("http://127.0.0.1:9"),
            });
            let store = cx.new(|cx| Store::new(engine, events, cx));
            let insight = cx.new(|cx| Insight::new(store.clone(), insights, updates, None, cx));
            cx.set_global(Shell {
                store,
                insight,
                updater: None,
                dog: Watchdog::default(),
                window: None,
                opening: false,
                pending_focus: false,
                want_hidden: false,
                quitting: false,
                ux_audio_state: (false, false),
                ux_mute_gen: 0,
                suppressor: UxSuppressor::noop(),
                wegame_minimized: false,
                bounds: None,
                tray: None,
                tray_update: None,
                instance: None,
                _watch: Vec::new(),
            });
            show(true, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(cx.windows().len(), 1, "首次启动只应打开 1 个窗口");
            assert!(cx.global::<Shell>().window.is_some());
        });

        // 连续模拟 5 局对局：进对局隐藏 -> 回大厅/就位确认并发多次 Show -> 再进下一局
        for game in 1..=5 {
            cx.update(hide);
            cx.run_until_parked();
            cx.update(|cx| {
                assert_eq!(cx.windows().len(), 0, "第 {game} 局对局中不应残留任何窗口");
                assert!(cx.global::<Shell>().window.is_none());
            });

            // 模拟 set_phase + set_ready + 托盘唤醒同时触发多次 show
            cx.update(|cx| {
                show(true, cx);
                show(false, cx);
                show(true, cx);
            });
            cx.run_until_parked();
            cx.update(|cx| {
                assert_eq!(cx.windows().len(), 1, "第 {game} 局恢复显示后只能有 1 个窗口，绝不多开");
                assert!(cx.global::<Shell>().window.is_some());
                assert!(!cx.global::<Shell>().opening);
            });
        }

        // 验证建窗尚未完成就立刻 hide 时不会残留窗口也不会卡死 opening
        cx.update(hide);
        cx.run_until_parked();
        cx.update(|cx| {
            show(true, cx);
            hide(cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(cx.windows().len(), 0, "在途建窗被 hide 取消后绝不能残留窗口");
            assert!(cx.global::<Shell>().window.is_none());
            assert!(!cx.global::<Shell>().opening);
            cx.global::<Shell>().store.read(cx).shutdown();
        });
    }

    #[cfg(not(windows))]
    #[test]
    fn the_tray_icon_loads() {
        assert!(icon().is_ok());
    }
}
