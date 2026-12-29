//! 离屏截图：起模拟后台，跳到指定场景，把真实界面渲染成图片。
//! 用法：shots <输出目录> [场景…]，窗口大小可用环境变量 SHOT_SIZE=1240x760 指定

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use app::{
    insight::{self, Insight, Switch},
    root::Root,
    store::Store,
};
use flow::{DealKind, Intent, Section};
use gpui::{AppContext, HeadlessAppContext, px, size};
use lcu::{Engine, discover::DirSource, engine::EngineConfig};
use mock_lcu::{Mock, Script};

const SCENES: [&str; 59] = [
    "connect",
    "modes",
    "lobby",
    "tft",
    "queue",
    "penalty",
    "history",
    "ready",
    "planning",
    "ban",
    "pick",
    "hover",
    "wait",
    "final",
    "runes",
    "eog",
    "error",
    "loot",
    "reroll",
    "confirm",
    "opened",
    "missions",
    "shop",
    "buy",
    "changed",
    "cards",
    "card",
    "bench",
    "swap",
    "nocards",
    "odd",
    "coexist",
    "entering",
    "crowd",
    "fresh",
    "fresh-history",
    "noart",
    "failed",
    "loading",
    "chat-sent",
    "chat-refused",
    "typed",
    "lane",
    "spells",
    "pages",
    "quit",
    "tip",
    "advice",
    "advice-wide",
    "advice-ally",
    "advice-lane",
    "versus",
    "versus-wide",
    "mate",
    "lookup",
    "kiwi",
    "switches",
    "auto-ready",
    "playing",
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
    let broken = match scene {
        // 段位、模式和原画一张都取不到时的样子
        "noart" => "LeagueClient",
        "failed" => "catalog",
        _ => "",
    };
    let mock = runtime.block_on(Mock::start(
        &dir,
        Script { broken, room_ms: if scene == "entering" { 60_000 } else { 0 }, ..Script::default() },
    ))?;
    if scene.starts_with("fresh") {
        mock.tweak("fresh");
    }
    let platform = gpui_platform::current_platform(true);
    let mut cx =
        HeadlessAppContext::with_platform(platform.text_system(), Arc::new(()), gpui_platform::current_headless_renderer);
    cx.allow_parking();
    cx.update(app::init);
    let feed = insight::feed(Arc::new(DirSource(dir.clone())), Some(dir.join("data")), Some(&dir));
    let (engine, events) = Engine::spawn(EngineConfig {
        // 等待页要看“客户端没开”的样子，所以指向一个不存在的目录
        source: Arc::new(DirSource(if scene == "connect" { dir.join("none") } else { dir.clone() })),
        wanted: flow::model::wanted,
        on_credentials: feed.hook,
    });
    let store = cx.update(|cx| cx.new(|cx| Store::new(engine, events, cx)));
    let insight = cx.update(|cx| cx.new(|cx| Insight::new(store.clone(), feed.insights, feed.updates, None, cx)));
    let (s, i) = (store.clone(), insight.clone());
    let window = cx.open_window(window_size(), move |_, cx| cx.new(|cx| Root::new(s, i, cx)))?;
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
        "card" => "cards",
        "typed" | "lane" => "pick",
        "spells" | "pages" | "quit" => "final",
        "tip" => "planning",
        "coexist" => "ban",
        "advice" | "advice-ally" | "advice-lane" | "advice-wide" | "mate" => "pick",
        "versus" | "versus-wide" => "final",
        "kiwi" => "bench",
        "auto-ready" => "ready",
        s => s,
    };
    if !matches!(
        base,
        "connect"
            | "modes"
            | "history"
            | "lobby"
            | "tft"
            | "loot"
            | "reroll"
            | "confirm"
            | "opened"
            | "missions"
            | "shop"
            | "buy"
            | "changed"
            | "crowd"
            | "entering"
            | "fresh"
            | "fresh-history"
            | "noart"
            | "failed"
            | "loading"
            | "chat-sent"
            | "chat-refused"
            | "lookup"
            | "switches"
            | "playing"
    ) {
        if scene == "auto-ready" {
            cx.update(|cx| insight.update(cx, |i, cx| i.toggle(Switch::Accept, cx)));
        }
        mock.jump(base, true);
        settle(&mut cx, &store, |s| s.model.phase != flow::Phase::None && s.model.lobby.is_some());
    }
    use app::side::Tab as SideTab;
    let panel = |cx: &mut HeadlessAppContext, tab: SideTab, wide: bool| {
        cx.update(|cx| {
            let side = window.read(cx).map(|r| r.side.clone())?;
            side.update(cx, |s, cx| s.show(tab, wide, cx));
            anyhow::Ok(())
        })
    };
    let look = |cx: &mut HeadlessAppContext, cell: i64| cx.update(|cx| insight.update(cx, |i, cx| i.look(cell, cx)));
    // 数据层也要到齐，截出来的才是稳定的样子
    if store_has_board(&mut cx, &store) && scene != "connect" {
        settle_on(&mut cx, |cx| {
            let i = insight.read(cx);
            let hall = i.hall.mode.is_none() || !i.hall.rates.is_empty();
            hall && i
                .players
                .allies
                .iter()
                .all(|c| c.hidden || !matches!(c.status, insights::Status::Loading | insights::Status::Idle))
        });
    }
    match scene {
        "advice" | "advice-wide" => {
            // 把对面第一个人改到上路，就有对位可看
            settle_on(&mut cx, |cx| !insight.read(cx).draft.enemies.is_empty());
            cx.update(|cx| {
                let i = insight.read(cx);
                i.lane(i.draft.enemies[0].cell, Some(insights::Lane::Top));
            });
            settle_on(&mut cx, |cx| {
                let list = insight.read(cx).draft.me().map(|m| m.candidates.clone());
                list.is_some_and(|l| l.iter().any(|c| c.matchup.is_some()) && l.iter().any(|c| c.cn.is_some()))
            });
            if scene == "advice-wide" {
                panel(&mut cx, SideTab::Picks, true)?;
            }
        }
        "advice-ally" => look(&mut cx, 3),
        "advice-lane" => cx.update(|cx| {
            let crew = window.read(cx).map(|r| r.crew.clone())?;
            let cell = insight.read(cx).draft.enemies.first().map_or(0, |e| e.cell);
            crew.update(cx, |c, cx| c.edit(cell, cx));
            anyhow::Ok(())
        })?,
        "versus" => settle_on(&mut cx, |cx| insight.read(cx).loadout.status == insights::Status::Ready),
        "versus-wide" => {
            settle_on(&mut cx, |cx| insight.read(cx).loadout.status == insights::Status::Ready);
            let set = cx.update(|cx| insight.read(cx).loadout.runes.options[0].what.clone());
            let side = cx.update(|cx| window.read(cx).map(|r| r.side.clone()))?;
            cx.update(|cx| side.update(cx, |s, cx| s.wear(&set, cx)));
            settle(&mut cx, &store, |s| s.model.current_page().is_some_and(|p| p.name == insights::RUNE_PAGE));
            panel(&mut cx, SideTab::Build, true)?;
        }
        "mate" => {
            look(&mut cx, 1);
            let (id, name) = cx.update(|cx| insight.read(cx).card(1).map(|c| (c.puuid.clone(), c.name.clone()))).expect("有队友");
            cx.update(|cx| insight.update(cx, |i, _| i.note(&id, &name, "打得稳，会报点")));
            settle_on(&mut cx, |cx| !insight.read(cx).notes.is_empty());
            panel(&mut cx, SideTab::Record, true)?;
        }
        "kiwi" => {
            settle_on(&mut cx, |cx| insight.read(cx).hall.build.as_ref().is_some_and(|b| !b.augments.is_empty()));
            panel(&mut cx, SideTab::Build, true)?;
        }
        "switches" => {
            cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::CreateQueue(420), cx)));
            settle(&mut cx, &store, |s| s.model.lobby.is_some());
            cx.update(|cx| insight.update(cx, |i, cx| i.toggle(Switch::Accept, cx)));
        }
        "auto-ready" => {
            settle_on(&mut cx, |cx| insight.read(cx).counting()[0].is_some());
        }
        "playing" => {
            mock.jump("final", true);
            settle(&mut cx, &store, |s| s.model.board.is_some());
            mock.jump("game", true);
            settle(&mut cx, &store, |s| s.model.phase == flow::Phase::InGame);
            settle_on(&mut cx, |cx| {
                let p = &insight.read(cx).players;
                !p.enemies.is_empty() && p.enemies.iter().all(|c| c.status == insights::Status::Ready)
            });
        }
        "lookup" => {
            cx.update(|cx| {
                let root = window.entity(cx)?;
                root.update(cx, |r, cx| r.show(app::root::Tab::History, cx));
                let history = root.read(cx).history.clone();
                history.update(cx, |h, cx| {
                    h.type_in("别追我没闪#8848", None, cx);
                    h.search(cx);
                });
                anyhow::Ok(())
            })?;
            settle_on(&mut cx, |cx| {
                let h = &insight.read(cx).history;
                h.status == insights::Status::Ready && h.query.as_ref().is_some_and(|q| q.who != insights::Who::Me)
            });
        }
        "history" | "fresh-history" => cx.update(|cx| {
            let root = window.entity(cx)?;
            root.update(cx, |r, cx| r.show(app::root::Tab::History, cx));
            anyhow::Ok(())
        })?,
        "tft" => {
            cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::CreateQueue(1100), cx)));
            settle(&mut cx, &store, |s| {
                s.model.lobby.is_some()
                    && s.model.tft.selected(flow::TftSlot::Companion).is_some()
                    && !s.model.tft.owned_items(flow::TftSlot::Companion).is_empty()
            });
            cx.update(|cx| {
                let root = window.entity(cx)?;
                root.read(cx).lobby.clone().update(cx, |l, cx| l.open_tft_picker(flow::TftSlot::Companion, cx));
                anyhow::Ok(())
            })?;
        }
        "lobby" | "chat-sent" | "chat-refused" => {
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
            if scene != "lobby" {
                say(&mut cx, &window, &store, &mock, scene == "chat-refused")?;
            }
        }
        // 房间还没建好的样子
        "entering" => cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::CreateQueue(420), cx))),
        "crowd" => {
            cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::CreateQueue(440), cx)));
            settle(&mut cx, &store, |s| s.model.lobby.is_some());
            mock.tweak("crowd");
            settle(&mut cx, &store, |s| s.model.lobby.as_ref().is_some_and(|l| l.members.len() == 5));
        }
        "failed" | "loading" => {
            cx.update(|cx| {
                let root = window.entity(cx)?;
                root.update(cx, |r, cx| r.show(app::root::Tab::Shop, cx));
                anyhow::Ok(())
            })?;
            if scene == "failed" {
                settle(&mut cx, &store, |s| matches!(s.model.goods.load(Section::Store), flow::goods::Load::Failed(_)));
            }
        }
        "error" => {
            mock.fault("actions", mock_lcu::FaultKind::Reject);
            cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::Hover(266), cx)));
            settle(&mut cx, &store, |s| !s.model.toasts.is_empty());
        }
        "card" => {
            settle(&mut cx, &store, |s| s.model.cards.len() == 3);
            std::thread::sleep(Duration::from_millis(600));
            // 选定后停在“正在提交”的样子
            mock.fault("/actions/", mock_lcu::FaultKind::LostReply);
            cx.update(|cx| {
                store.update(cx, |s, cx| {
                    let id = s.model.cards[1];
                    s.act(Intent::Take(id), cx)
                })
            })
        }
        "nocards" | "odd" => std::thread::sleep(Duration::from_millis(4_200)),
        // 官方界面收起后又弹出来，这里不再动它
        "coexist" => {
            settle(&mut cx, &store, |s| s.model.ux.yielded || !s.model.ux_running);
            mock.rebound();
            for _ in 0..12 {
                std::thread::sleep(Duration::from_millis(300));
                cx.advance_clock(Duration::from_millis(300));
                cx.run_until_parked();
            }
            settle(&mut cx, &store, |s| s.model.ux.yielded);
        }
        "hover" => cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::Hover(164), cx))),
        // 什么都没点，直接敲键盘就在搜
        "typed" => {
            cx.capture_screenshot(window.into())?;
            for key in ["b", "u"] {
                let _ = cx.update_window(window.into(), |_, w, cx| {
                    let stroke = gpui::Keystroke::parse(key).expect("按键名");
                    w.dispatch_keystroke(stroke, cx)
                });
                cx.run_until_parked();
            }
        }
        // 点一下“上路”
        "lane" => press(&mut cx, &window, 367., 126.)?,
        "spells" | "pages" | "quit" => cx.update(|cx| {
            use app::champ::Which;
            let which = match scene {
                "spells" => Which::Spell(1),
                "pages" => Which::Page,
                _ => Which::Quit,
            };
            let champ = window.read(cx).map(|r| r.champ.clone())?;
            champ.update(cx, |c, cx| c.open_menu(which, cx));
            anyhow::Ok(())
        })?,
        // 鼠标停在图标上，只冒出名称
        "tip" => {
            cx.capture_screenshot(window.into())?;
            hover(&mut cx, &window, 312., 170.)?;
            std::thread::sleep(Duration::from_millis(300));
            cx.advance_clock(Duration::from_millis(300));
            cx.run_until_parked();
        }
        "runes" => cx.update(|cx| {
            let champ = window.read(cx).map(|r| r.champ.clone())?;
            let page = store.read(cx).model.current_page().map_or(0, |p| p.id);
            champ.update(cx, |c, cx| c.open_runes(page, cx));
            anyhow::Ok(())
        })?,
        "loot" | "reroll" | "confirm" | "opened" => {
            open(&mut cx, &window, &store, app::root::Tab::Loot, Section::Loot)?;
            let pick = match scene {
                "opened" => "CHEST_generic",
                "reroll" => "CHAMPION_SKIN_RENTAL_21004",
                _ => "CHAMPION_SKIN_RENTAL_103015",
            };
            let loot = cx.update(|cx| window.read(cx).map(|r| r.loot.clone()))?;
            cx.update(|cx| loot.update(cx, |l, cx| l.select(pick.into(), cx)));
            settle(&mut cx, &store, |s| s.model.goods.recipes.contains_key(pick));
            if scene == "reroll" {
                cx.update(|cx| {
                    loot.update(cx, |l, cx| {
                        l.rerolling = true;
                        l.select("CHAMPION_SKIN_RENTAL_92004".into(), cx);
                    })
                });
            }
            let craft = |recipe: &str, picks: &[&str]| DealKind::Craft {
                recipe: recipe.into(),
                picks: picks.iter().map(|p| p.to_string()).collect(),
            };
            match scene {
                "confirm" => prepare(&mut cx, &store, craft("SKIN_upgrade", &[pick, "CURRENCY_cosmetic"])),
                "opened" => {
                    prepare(&mut cx, &store, craft("CHEST_generic_OPEN", &[pick, "MATERIAL_key"]));
                    cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::Commit, cx)));
                    settle(&mut cx, &store, |s| s.model.deal.as_ref().is_some_and(|d| d.over()));
                }
                _ => {}
            }
        }
        "missions" => {
            open(&mut cx, &window, &store, app::root::Tab::Missions, Section::Missions)?;
            settle(&mut cx, &store, |s| s.model.goods.tracks.values().any(|t| !t.items.is_empty() && t.xp.total_level_xp > 0));
            let missions = cx.update(|cx| window.read(cx).map(|r| r.missions.clone()))?;
            cx.update(|cx| missions.update(cx, |m, _| m.picks.insert("grant-1".into(), vec!["pick-a".into()])));
        }
        "shop" | "buy" | "changed" => {
            open(&mut cx, &window, &store, app::root::Tab::Shop, Section::Store)?;
            settle(&mut cx, &store, |s| s.model.goods.balance("RP").is_some() && s.model.goods.owned.len() == 5);
            let id = cx.update(|cx| {
                let g = &store.read(cx).model.goods;
                let fits = |c: &&lcu::types::CatalogItem| {
                    c.sub_inventory_type.is_empty()
                        && c.inventory_type == "CHAMPION_SKIN"
                        && !g.has("CHAMPION_SKIN", c.item_id)
                        && g.has("CHAMPION", c.item_id / 1000)
                        && c.prices[0].cost == 1350
                };
                let newest = |c: &&lcu::types::CatalogItem| flow::goods::moment(&c.release_date).unwrap_or(0.) as i64;
                g.catalog.iter().filter(fits).max_by_key(newest).map_or(0, |c| c.item_id)
            });
            let shop = cx.update(|cx| window.read(cx).map(|r| r.shop.clone()))?;
            cx.update(|cx| {
                shop.update(cx, |s, cx| {
                    s.selected = Some(("CHAMPION_SKIN".into(), id));
                    cx.notify();
                })
            });
            if scene != "shop" {
                prepare(&mut cx, &store, DealKind::Buy { kind: "CHAMPION_SKIN".into(), id, currency: "RP".into() });
            }
            if scene == "changed" {
                mock.tweak("price");
                cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::Commit, cx)));
                settle(&mut cx, &store, |s| s.model.deal.as_ref().is_some_and(|d| d.over()));
            }
        }
        _ => {}
    }
    if scene == "loading" {
        cx.capture_screenshot(window.into())?.save(out.join("loading.png"))?;
        cx.update(|cx| store.read(cx).shutdown());
        return Ok(());
    }
    // 触发一次绘制以请求图片，再等图片到齐
    for _ in 0..4 {
        cx.capture_screenshot(window.into())?;
        settle(&mut cx, &store, |s| s.pictures_pending() == 0);
    }
    // 入场动画按真实时间走，等它播完
    std::thread::sleep(Duration::from_millis(250));
    cx.advance_clock(Duration::from_millis(400));
    // 截图取的是最近画好的一帧，动画结束后要重画一次
    cx.update(|cx| window.update(cx, |_, window, _| window.refresh()))?;
    cx.run_until_parked();
    cx.capture_screenshot(window.into())?.save(out.join(format!("{scene}.png")))?;
    if scene == "auto-ready" {
        // 倒计时走完只接受一次
        for _ in 0..45 {
            std::thread::sleep(Duration::from_millis(100));
            cx.advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        }
        let sent = mock.writes().iter().filter(|w| w.ends_with("/ready-check/accept")).count();
        assert_eq!(sent, 1, "自动接受应当只发一次");
    }
    cx.update(|cx| store.read(cx).shutdown());
    let _ = std::fs::remove_dir_all(dir);
    Ok(())
}

fn hover(cx: &mut HeadlessAppContext, window: &gpui::WindowHandle<Root>, x: f32, y: f32) -> anyhow::Result<()> {
    let position = gpui::point(px(x), px(y));
    let event = gpui::MouseMoveEvent { position, pressed_button: None, modifiers: Default::default() };
    cx.update_window((*window).into(), |_, w, cx| w.dispatch_event(gpui::PlatformInput::MouseMove(event), cx))?;
    cx.run_until_parked();
    Ok(())
}

fn press(cx: &mut HeadlessAppContext, window: &gpui::WindowHandle<Root>, x: f32, y: f32) -> anyhow::Result<()> {
    cx.capture_screenshot((*window).into())?;
    hover(cx, window, x, y)?;
    let (position, button, modifiers) = (gpui::point(px(x), px(y)), gpui::MouseButton::Left, Default::default());
    let down = gpui::MouseDownEvent { position, button, modifiers, click_count: 1, first_mouse: false };
    let up = gpui::MouseUpEvent { position, button, modifiers, click_count: 1 };
    cx.update_window((*window).into(), |_, w, cx| {
        w.dispatch_event(gpui::PlatformInput::MouseDown(down), cx);
        w.dispatch_event(gpui::PlatformInput::MouseUp(up), cx);
    })?;
    cx.run_until_parked();
    Ok(())
}

/// 在好友聊天框里打字并发送。被拒时字要留着，发成了要清空。
fn say(
    cx: &mut HeadlessAppContext,
    window: &gpui::WindowHandle<Root>,
    store: &gpui::Entity<Store>,
    mock: &Mock,
    refuse: bool,
) -> anyhow::Result<()> {
    if refuse {
        mock.fault("/messages", mock_lcu::FaultKind::Reject);
    }
    let social = cx.update(|cx| window.read(cx).map(|r| r.social.clone()))?;
    let chat = cx.update(|cx| social.read(cx).chat.as_ref().map(|(_, chat)| chat.clone())).expect("聊天框已打开");
    cx.update(|cx| {
        chat.update(cx, |c, cx| {
            c.input.update(cx, |i, cx| i.set_text("来一把，我打野", cx));
            c.send(cx);
            c.send(cx);
        })
    });
    settle(cx, store, |s| s.model.ops.state(s.model.last_chat()).is_some() && !s.model.ops.busy(s.model.last_chat()));
    let left = cx.update(|cx| chat.read(cx).input.read(cx).text().to_string());
    assert_eq!(left, if refuse { "来一把，我打野" } else { "" });
    assert_eq!(mock.writes().iter().filter(|w| w.ends_with("/messages")).count(), 1, "连按两次只发一次");
    Ok(())
}

fn store_has_board(cx: &mut HeadlessAppContext, store: &gpui::Entity<Store>) -> bool {
    cx.update(|cx| store.read(cx).model.board.is_some())
}

/// 同 [`settle`]，条件可以看任何东西。
fn settle_on(cx: &mut HeadlessAppContext, done: impl Fn(&gpui::App) -> bool) {
    let limit = Instant::now() + Duration::from_secs(8);
    while Instant::now() < limit {
        cx.run_until_parked();
        if cx.update(|cx| done(cx)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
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

fn open(
    cx: &mut HeadlessAppContext,
    window: &gpui::WindowHandle<Root>,
    store: &gpui::Entity<Store>,
    tab: app::root::Tab,
    section: Section,
) -> anyhow::Result<()> {
    cx.update(|cx| {
        let root = window.entity(cx)?;
        root.update(cx, |r, cx| r.show(tab, cx));
        anyhow::Ok(())
    })?;
    settle(cx, store, |s| *s.model.goods.load(section) == flow::goods::Load::Ready);
    settle(cx, store, |s| s.model.goods.art.keys().any(|k| k.starts_with("loot:")));
    Ok(())
}

/// 打开确认单，并等到确认按钮亮起来。
fn prepare(cx: &mut HeadlessAppContext, store: &gpui::Entity<Store>, kind: DealKind) {
    cx.update(|cx| store.update(cx, |s, cx| s.act(Intent::Prepare(kind), cx)));
    settle(cx, store, |s| s.model.deal.as_ref().is_some_and(|d| d.armed(s.now())));
}

fn window_size() -> gpui::Size<gpui::Pixels> {
    let given = std::env::var("SHOT_SIZE").ok();
    let parsed = given.as_deref().and_then(|v| v.split_once('x')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    let (w, h): (f32, f32) = parsed.unwrap_or((1440., 900.));
    size(px(w), px(h))
}
