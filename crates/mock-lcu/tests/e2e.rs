//! 端到端：从大厅到结算的完整流程。

mod common;

use common::{Rig, fast};
use flow::{Effect, Form, Hall, Intent, OpKey, OpState, Phase, Stage, UxMode};
use mock_lcu::{FaultKind, Script};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn full_game_with_a_dodge_first() {
    let mut rig = Rig::new("full", Script { dodges: 1, ..fast(20.0) }).await;
    rig.reach_lobby().await;
    rig.act(Intent::Positions("TOP".into(), "MIDDLE".into()));
    rig.act(Intent::StartSearch);
    rig.until("排队", |m| m.phase == Phase::Matchmaking && m.search.is_some()).await;
    rig.until("就位确认", |m| m.phase == Phase::ReadyCheck && m.ready.is_some()).await;
    rig.act(Intent::Accept);
    rig.act(Intent::Accept);
    rig.until("选人", |m| m.board.is_some()).await;
    // 有人秒退：选人数据必须清干净，回到排队
    rig.until("回到排队", |m| m.phase == Phase::Matchmaking && m.board.is_none()).await;
    rig.until("第二次就位确认", |m| {
        m.ready.as_ref().is_some_and(|r| r.state == "InProgress" && r.player_response == "None")
    })
    .await;
    rig.act(Intent::Accept);
    rig.until("预选", |m| m.board.as_ref().is_some_and(|b| b.stage == Stage::Planning) && !m.pickable.is_empty()).await;
    rig.act(Intent::Hover(86));
    rig.until("预选已同步", |m| m.board.as_ref().and_then(|b| b.me()).is_some_and(|s| s.champion == 86)).await;
    assert!(rig.model.lock_target().is_none(), "预选阶段不能锁定");

    rig.until("轮到我禁用", |m| m.board.as_ref().is_some_and(|b| b.stage == Stage::MyBan)).await;
    rig.act(Intent::Hover(122));
    rig.act(Intent::Lock);
    rig.act(Intent::Lock);
    rig.until("禁用完成", |m| m.board.as_ref().is_some_and(|b| b.ally_bans.contains(&122))).await;
    rig.until("轮到我选择", |m| m.board.as_ref().is_some_and(|b| b.stage == Stage::MyPick)).await;
    rig.act(Intent::Hover(86));
    rig.act(Intent::Lock);
    rig.act(Intent::Lock);
    rig.until("锁定并读到皮肤", |m| {
        m.board.as_ref().and_then(|b| b.me()).is_some_and(|s| s.locked && s.champion == 86) && !m.skins.is_empty()
    })
    .await;
    rig.act(Intent::Skin(86_002));
    rig.until("皮肤", |m| m.board.as_ref().and_then(|b| b.me()).is_some_and(|s| s.skin == 86_002)).await;
    rig.until("对面英雄可见", |m| m.board.as_ref().is_some_and(|b| b.enemies.iter().any(|s| s.locked))).await;
    rig.until("游戏中", |m| m.phase == Phase::InGame).await;
    assert!(rig.effects.contains(&Effect::Hide));
    assert!(rig.model.board.is_none());
    rig.until("点赞步骤", |m| m.honor_step.is_some()).await;
    rig.act(Intent::SkipHonor);
    rig.until("结算", |m| m.phase == Phase::EndOfGame && m.eog.is_some() && m.lp_change.is_some()).await;
    rig.act(Intent::PlayAgain);
    rig.until("回到房间", |m| m.phase == Phase::Lobby && m.eog.is_none()).await;

    assert_eq!(rig.sent("ready-check/accept"), 2, "两场各接受一次");
    assert_eq!(rig.sent("matchmaking/search"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn accept_with_lost_reply_is_verified_not_resent() {
    let mut rig = Rig::new("lost", fast(6.0)).await;
    rig.reach_lobby().await;
    rig.mock.fault("ready-check/accept", FaultKind::LostReply);
    rig.act(Intent::StartSearch);
    rig.until("就位确认", |m| m.ready.is_some()).await;
    let key = rig.model.ready_key();
    rig.act(Intent::Accept);
    rig.act(Intent::Accept);
    rig.until("核对出已生效", move |m| m.ops.state(key) == Some(&OpState::Done)).await;
    rig.act(Intent::Accept);
    rig.until("选人", |m| m.board.is_some()).await;
    assert_eq!(rig.sent("ready-check/accept"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lost_accept_request_lets_user_try_again() {
    let mut rig = Rig::new("lostreq", fast(3.0)).await;
    rig.reach_lobby().await;
    rig.mock.fault("ready-check/accept", FaultKind::LostRequest);
    rig.act(Intent::StartSearch);
    rig.until("就位确认", |m| m.ready.is_some()).await;
    let key = rig.model.ready_key();
    rig.act(Intent::Accept);
    rig.until("核对出没生效", move |m| matches!(m.ops.state(key), Some(OpState::Failed(_)))).await;
    assert_eq!(rig.sent("ready-check/accept"), 1, "程序自己不能重发");
    rig.act(Intent::Accept);
    rig.until("用户再点后成功", |m| m.board.is_some()).await;
    assert_eq!(rig.sent("ready-check/accept"), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lock_with_lost_reply_is_sent_once() {
    let mut rig = Rig::new("lock", fast(4.0)).await;
    rig.reach_lobby().await;
    rig.mock.jump("pick", true);
    rig.until("轮到我", |m| m.board.as_ref().is_some_and(|b| b.stage == Stage::MyPick) && !m.pickable.is_empty()).await;
    rig.act(Intent::Hover(58));
    rig.until("悬停完成", |m| m.board.as_ref().and_then(|b| b.me()).is_some_and(|s| s.champion == 58)).await;
    assert_eq!(rig.model.lanes.get(&58).map(|l| l.is_empty()), Some(false), "分路来自后台");
    let before = rig.sent("/actions/");
    rig.mock.fault("/actions/", FaultKind::LostReply);
    rig.act(Intent::Lock);
    rig.act(Intent::Lock);
    rig.until("锁定", |m| m.board.as_ref().and_then(|b| b.me()).is_some_and(|s| s.locked)).await;
    assert_eq!(rig.sent("/actions/"), before + 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn official_ux_is_closed_and_backend_restart_is_survived() {
    let mut rig = Rig::new("ux", Script { rebounds: 1, ..fast(2.0) }).await;
    rig.until("在大厅里关闭官方界面", |m| m.ux.mode == UxMode::Ours && m.connected && !m.ux_running).await;
    // 界面进程没了，凭证只在内存里，连接仍在
    rig.until("自己弹回来", |m| m.ux_running).await;
    rig.idle(4_000).await;
    assert_eq!(rig.sent("kill-ux"), 1, "刚关过又回来，不能马上再关");

    let old = rig.mock.port();
    rig.mock.restart().await.unwrap();
    rig.until("发现断线", |m| !m.connected).await;
    rig.until("用新端口重新连上", |m| m.connected && m.me.is_some()).await;
    assert_ne!(old, rig.mock.port());

    rig.act(Intent::HandBack);
    rig.until("切回官方界面", |m| m.ux_running && m.ux.mode == UxMode::Official).await;
    let kills = rig.sent("kill-ux");
    rig.idle(4_000).await;
    assert_eq!(rig.sent("kill-ux"), kills, "切回后不能再去关它");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn swaps_runes_chat_and_invites() {
    let mut rig = Rig::new("misc", fast(5.0)).await;
    rig.reach_lobby().await;
    rig.act(Intent::InviteFriend(2001));
    rig.until("好友进队", |m| m.lobby.as_ref().is_some_and(|l| l.members.len() == 2)).await;
    rig.act(Intent::OpenChat("2001@hn10.pvp.net".into()));
    rig.act(Intent::Chat { conversation: "2001@hn10.pvp.net".into(), body: "来".into() });
    rig.until("收到回复", |m| m.messages.get("2001@hn10.pvp.net").is_some_and(|l| l.len() == 2)).await;

    let mut draft = flow::RuneDraft::from_page(rig.model.current_page().unwrap());
    draft.pick_main(&rig.model.styles.clone(), 8005);
    rig.act(Intent::SavePage(draft));
    rig.until("符文页已保存", |m| m.current_page().is_some_and(|p| p.selected_perk_ids[0] == 8005)).await;

    rig.mock.jump("planning", true);
    rig.until("选人", |m| m.board.as_ref().is_some_and(|b| b.allies[3].swaps.len() == 2)).await;
    assert_eq!(rig.model.board.as_ref().unwrap().me().unwrap().floor, 3);
    rig.act(Intent::Swap { kind: flow::SwapKind::Order, id: 203, verb: "request" });
    rig.until("换到四楼", |m| m.board.as_ref().and_then(|b| b.me()).is_some_and(|s| s.floor == 4)).await;
    rig.until("队内聊天", |m| m.room_id().and_then(|r| m.messages.get(r)).is_some_and(|l| l.len() >= 3)).await;
    rig.act(Intent::Spell { slot: 0, id: 12 });
    rig.until("技能互换", |m| m.board.as_ref().and_then(|b| b.me()).is_some_and(|s| s.spells == [12, 4])).await;
}

/// 真后台会自己把官方界面拉起来。一整局走下来：选人和对局里一次都不能关，也不能反复收。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whole_game_never_fights_the_official_ui() {
    let mut rig = Rig::new("native", Script { native: true, ..fast(4.0) }).await;
    rig.until("在大厅里关掉", |m| m.connected && m.ux.mode == UxMode::Ours && !m.ux_running).await;
    rig.reach_lobby().await;
    rig.act(Intent::StartSearch);
    rig.until("就位确认", |m| m.ready.is_some()).await;
    rig.act(Intent::Accept);
    rig.until("轮到我禁用", |m| m.board.as_ref().is_some_and(|b| b.stage == Stage::MyBan)).await;
    rig.act(Intent::Hover(122));
    rig.act(Intent::Lock);
    rig.until("轮到我选择", |m| m.board.as_ref().is_some_and(|b| b.stage == Stage::MyPick)).await;
    rig.act(Intent::Hover(86));
    rig.act(Intent::Lock);
    rig.until("最后调整", |m| m.board.as_ref().is_some_and(|b| b.stage == Stage::Finalizing)).await;
    rig.until("进入游戏", |m| m.phase == Phase::InGame).await;
    rig.until("点赞步骤", |m| m.honor_step.is_some()).await;
    rig.act(Intent::SkipHonor);
    rig.until("结算", |m| m.phase == Phase::EndOfGame).await;
    rig.act(Intent::PlayAgain);
    rig.until("回到大厅后再关一次", |m| m.phase == Phase::Lobby && !m.ux_running).await;
    assert!(rig.mock.kills().iter().all(|p| matches!(*p, "None" | "Lobby")), "{:?}", rig.mock.kills());
    assert_eq!(rig.mock.kills().len(), 2);
    let tucked = rig.sent("ux-minimize");
    assert!((1..=6).contains(&tucked), "就位确认、选人、轮到我选、最后调整、结算都只收起不关闭：{tucked}");
}

/// 主人真机反馈：轮到自己选英雄时官方界面又弹出来。每次都要收回去，选人里一次都不能关。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn official_ui_is_tucked_again_at_my_pick() {
    let mut rig = Rig::new("popup", Script { native: true, ..fast(4.0) }).await;
    rig.reach_lobby().await;
    rig.mock.jump("ban", false);
    rig.until("轮到我禁用", |m| m.board.as_ref().is_some_and(|b| b.stage == Stage::MyBan)).await;
    rig.idle(1_500).await;
    assert!(!rig.mock.ux_visible(), "进选人时弹出的已收起");
    let before = rig.sent("ux-minimize");
    let kills = rig.sent("kill-ux");
    rig.act(Intent::Hover(122));
    rig.act(Intent::Lock);
    rig.until("轮到我选择", |m| m.board.as_ref().is_some_and(|b| b.stage == Stage::MyPick)).await;
    rig.idle(1_500).await;
    assert!(rig.model.board.as_ref().is_some_and(|b| b.stage == Stage::MyPick), "还在我的回合里");
    assert!(!rig.mock.ux_visible(), "轮到我选时弹出的也收起");
    assert_eq!(rig.sent("ux-minimize"), before + 1);
    assert_eq!(rig.sent("kill-ux"), kills, "选人里不关");
}

fn at_my_ban(m: &flow::Model) -> bool {
    m.board.as_ref().is_some_and(|b| b.stage == Stage::MyBan)
}

fn offered(m: &flow::Model) -> Vec<i64> {
    m.champions.keys().copied().filter(|&c| m.offered(c)).collect()
}

/// 主人真机反馈：禁用列表是空的。后台在点下第一个英雄前只给 [-1]，这时要拿全部英雄顶上。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ban_turn_with_only_the_empty_ban_still_offers_champions() {
    let mut rig = Rig::new("bans", fast(4.0)).await;
    rig.reach_lobby().await;
    rig.mock.jump("ban", true);
    rig.until("轮到我禁用", |m| at_my_ban(m) && !m.champions.is_empty()).await;
    rig.idle(1_500).await;
    assert!(rig.model.guessing_bans(), "后台只给了空禁");
    assert!(offered(&rig.model).len() > 100, "列表不能是空的：{}", offered(&rig.model).len());
    assert!(!rig.model.offered(-1) && !rig.model.offered(0));
    assert!(rig.mock.bodies("/actions/").is_empty(), "用户没点之前什么都不发");
    assert!(rig.model.lock_target().is_none(), "没点英雄不能禁用");

    rig.act(Intent::Hover(122));
    rig.until("真清单到了", |m| at_my_ban(m) && !m.guessing_bans() && m.offered(86)).await;
    rig.until("可以禁用", |m| m.lock_target().is_some()).await;
    rig.act(Intent::Lock);
    rig.until("禁用完成", |m| m.board.as_ref().is_some_and(|b| b.ally_bans.contains(&122))).await;
    let bodies = rig.mock.bodies("/actions/");
    assert!(bodies.iter().all(|b| b["championId"] == 122), "{bodies:?}");
    assert_eq!(bodies.iter().filter(|b| b["completed"] == true).count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ban_works_even_if_the_list_never_comes() {
    let mut rig = Rig::new("nobans", Script { no_bans: true, ..fast(4.0) }).await;
    rig.reach_lobby().await;
    rig.mock.jump("ban", true);
    rig.until("轮到我禁用", |m| at_my_ban(m) && !m.champions.is_empty()).await;
    rig.effects.clear();
    rig.act(Intent::Hover(122));
    rig.idle(2_600).await;
    let asked = |e: &&Effect| matches!(e, Effect::Fetch { uri, .. } if uri.contains("bannable"));
    let asked = rig.effects.iter().filter(asked).count();
    assert!((2..=5).contains(&asked), "隔一秒重取一次：{asked}");
    assert!(rig.model.guessing_bans() && rig.model.offered(86));
    rig.act(Intent::Lock);
    rig.until("禁用完成", |m| m.board.as_ref().is_some_and(|b| b.ally_bans.contains(&122))).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ban_that_did_nothing_can_be_clicked_again() {
    let mut rig = Rig::new("deafban", fast(4.0)).await;
    rig.reach_lobby().await;
    rig.mock.jump("ban", true);
    rig.until("轮到我禁用", |m| at_my_ban(m) && !m.champions.is_empty()).await;
    rig.act(Intent::Hover(122));
    rig.until("悬停完成", |m| m.lock_target().is_some() && !m.guessing_bans()).await;
    rig.mock.fault("/actions/", FaultKind::Ignored);
    rig.act(Intent::Lock);
    let before = rig.mock.bodies("/actions/").len();
    rig.idle(3_500).await;
    assert!(at_my_ban(&rig.model));
    assert!(rig.mock.bodies("/actions/").len() <= before + 1, "程序自己不重发");
    rig.act(Intent::Lock);
    rig.until("再点一次就成", |m| m.board.as_ref().is_some_and(|b| b.ally_bans.contains(&122))).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn official_mode_never_steals_focus() {
    let mut rig = Rig::new("focus", Script { native: true, ..fast(4.0) }).await;
    rig.reach_lobby().await;
    rig.act(Intent::HandBack);
    rig.effects.clear();
    rig.mock.jump("ready", false);
    rig.until("就位确认", |m| m.phase == Phase::ReadyCheck && m.ready.is_some()).await;
    rig.act(Intent::Accept);
    rig.until("选人", |m| m.board.is_some()).await;
    assert!(rig.effects.contains(&Effect::Show { focus: false }) && !rig.effects.contains(&Effect::Show { focus: true }));
    assert_eq!(rig.sent("ux-minimize") + rig.sent("kill-ux"), 0);
}

fn mine(m: &flow::Model) -> i64 {
    m.board.as_ref().and_then(|b| b.me()).map_or(0, |s| s.champion)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hextech_aram_cards_bench_and_start() {
    let mut rig = Rig::new("cards", fast(4.0)).await;
    rig.until("登录数据", |m| m.me.is_some() && !m.queues.is_empty() && !m.champions.is_empty()).await;
    rig.act(Intent::CreateQueue(2400));
    rig.until("进入房间", |m| m.phase == Phase::Lobby && m.lobby.is_some()).await;
    rig.act(Intent::StartSearch);
    rig.until("就位确认", |m| m.ready.is_some()).await;
    rig.act(Intent::Accept);
    // 推送要十几秒才来，卡片必须靠主动读取拿到
    rig.until("拿到卡片", |m| m.cards.len() == 3).await;
    let board = rig.model.board.clone().unwrap();
    assert_eq!((board.form, board.stage, rig.model.game_mode()), (Form::Cards, Stage::MyPick, "KIWI"));
    let (now, cards) = (rig.now(), rig.model.cards.clone());
    assert_eq!(rig.model.trouble(now + 60_000), None);

    let stranger = rig.model.pickable.iter().copied().find(|c| !cards.contains(c)).unwrap();
    rig.act(Intent::Take(cards[1]));
    assert_eq!(rig.sent("/actions/"), 0, "卡片刚发出来，手里多出的一下不算");
    rig.idle(600).await;
    rig.act(Intent::Take(stranger));
    assert!(rig.model.lock_target().is_none(), "不在手里的英雄不能选");
    rig.act(Intent::Take(cards[1]));
    rig.act(Intent::Take(cards[0]));
    rig.act(Intent::Take(cards[1]));
    rig.until("选定", |m| mine(m) > 0).await;
    assert_eq!((mine(&rig.model), rig.sent("/actions/")), (cards[1], 1));

    let owned = |m: &flow::Model, c: i64| m.pickable.contains(&c);
    rig.until("其余卡片进备战席", |m| m.session.as_ref().is_some_and(|s| s.bench_champions.len() >= 2)).await;
    for c in [cards[0], cards[2]] {
        assert_eq!(rig.model.bench_open(c), owned(&rig.model, c), "放上备战席后立即可换，无 3 秒冷却");
    }
    rig.until("最后调整", |m| m.board.as_ref().is_some_and(|b| b.stage == Stage::Finalizing)).await;
    let bench: Vec<i64> = rig.model.session.as_ref().unwrap().bench_champions.iter().map(|b| b.champion_id).collect();
    let other = bench.into_iter().find(|&c| !cards.contains(&c) && rig.model.bench_open(c)).expect("队友留下的立即也能换");
    rig.act(Intent::Bench(other));
    rig.act(Intent::Bench(other));
    rig.until("换到备战席英雄", |m| mine(m) == other).await;
    assert_eq!(rig.sent("bench/swap"), 1);
    let back = cards[1];
    assert!(rig.model.bench_open(back), "换完后可立即连续秒换，不需等待冷却");
    rig.act(Intent::Bench(back));
    rig.until("连续秒换回原英雄", |m| mine(m) == back).await;
    assert_eq!(rig.sent("bench/swap"), 2);
    rig.until("进入游戏", |m| m.phase == Phase::InGame).await;
    assert!(rig.model.cards.is_empty(), "不能带到下一局");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refused_card_can_be_clicked_again() {
    let mut rig = Rig::new("card-refused", fast(2.0)).await;
    rig.reach_lobby().await;
    rig.mock.jump("cards", true);
    rig.until("发卡片", |m| m.cards.len() >= 2 && m.board.as_ref().is_some_and(|b| b.my_action.is_some())).await;
    let action = rig.model.board.as_ref().and_then(|b| b.my_action.as_ref()).unwrap().id;
    rig.idle(600).await;
    let cards = rig.model.cards.clone();
    rig.mock.fault("/actions/", FaultKind::Reject);
    rig.act(Intent::Take(cards[0]));
    rig.until("被拒绝", move |m| matches!(m.ops.state(OpKey::CompleteAction(action)), Some(OpState::Failed(_)))).await;
    assert_eq!((rig.sent("/actions/"), mine(&rig.model)), (1, 0), "失败不自动重发");
    assert!(rig.model.selected().is_none_or(|c| c == 0), "失败后不留高亮");

    rig.idle(600).await;
    rig.mock.fault("/actions/", FaultKind::LostReply);
    rig.act(Intent::Take(cards[1]));
    rig.act(Intent::Take(cards[1]));
    rig.until("再点一张成功", |m| mine(m) > 0).await;
    rig.idle(3_000).await;
    assert_eq!((rig.sent("/actions/"), mine(&rig.model)), (2, cards[1]), "没收到回复也只发一次");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unusable_champ_select_offers_a_way_out() {
    for (scene, word) in [("nocards", "卡片"), ("odd", "不支持")] {
        let mut rig = Rig::new(scene, fast(1.0)).await;
        rig.reach_lobby().await;
        rig.mock.jump(scene, true);
        let start = std::time::Instant::now();
        rig.until("说明原因", move |m| {
            m.trouble(start.elapsed().as_millis() as u64 + 60_000).is_some_and(|t| t.contains(word))
        })
        .await;
        rig.act(Intent::HandBack);
        rig.until("官方界面回来", |m| m.ux_running).await;
    }
}

fn slow_room() -> Script {
    Script { room_ms: 600, ..fast(1.0) }
}

fn entering(m: &flow::Model) -> bool {
    matches!(m.hall(), Hall::Entering(_))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switching_modes_moves_the_screen_at_once() {
    let mut rig = Rig::new("switch", slow_room()).await;
    rig.reach_lobby().await;
    rig.until("进了房间", |m| matches!(m.hall(), Hall::Party)).await;
    rig.act(Intent::LeaveLobby);
    assert!(rig.model.lobby.is_some() && matches!(rig.model.hall(), Hall::Modes), "后台还没答应，界面先回模式页");
    // 离开还没完成就点了新模式，而且手快点了两下
    rig.act(Intent::CreateQueue(450));
    rig.act(Intent::CreateQueue(450));
    let Hall::Entering(sketch) = rig.model.hall() else { panic!("应当马上进房间页") };
    assert_eq!((sketch.game_config.queue_id, sketch.members.len()), (450, 1));
    assert!(!sketch.can_start_activity);
    assert_eq!(rig.sent("POST /lol-lobby/v2/lobby"), 1, "离开完成之前不能发，否则新房间会被一起关掉");
    // 中途不能闪回旧房间，也不能闪回模式页
    let start = std::time::Instant::now();
    while entering(&rig.model) {
        assert!(start.elapsed().as_secs() < 5);
        rig.idle(5).await;
    }
    assert!(matches!(rig.model.hall(), Hall::Party), "直接换成真房间");
    assert_eq!(rig.model.lobby.as_ref().unwrap().game_config.queue_id, 450);
    rig.idle(1_000).await;
    assert!(matches!(rig.model.hall(), Hall::Party));
    assert_eq!(rig.sent("POST /lol-lobby/v2/lobby"), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_switch_returns_to_the_truth() {
    let mut rig = Rig::new("switch-no", slow_room()).await;
    rig.reach_lobby().await;
    rig.until("进了房间", |m| matches!(m.hall(), Hall::Party)).await;
    rig.mock.fault("/lol-lobby/v2/lobby", FaultKind::Reject);
    rig.act(Intent::LeaveLobby);
    rig.until("没离开成，回到原来的房间", |m| matches!(m.hall(), Hall::Party)).await;
    assert!(!rig.model.toasts.is_empty(), "要说一声");
    rig.act(Intent::LeaveLobby);
    rig.until("离开了", |m| m.lobby.is_none()).await;
    rig.mock.fault("/lol-lobby/v2/lobby", FaultKind::Reject);
    rig.act(Intent::CreateQueue(450));
    assert!(entering(&rig.model));
    rig.until("没建成，回到模式页", |m| matches!(m.hall(), Hall::Modes)).await;
}

const FRIEND: &str = "2001@hn10.pvp.net";

fn chat(conversation: &str, body: &str) -> Intent {
    Intent::Chat { conversation: conversation.into(), body: body.into() }
}

fn heard(m: &flow::Model, conversation: &str, body: &str) -> bool {
    m.messages.get(conversation).is_some_and(|l| l.iter().any(|x| x.body == body && m.is_mine(x)))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn friend_message_is_accepted() {
    let mut rig = Rig::new("chat-friend", fast(5.0)).await;
    rig.reach_lobby().await;
    rig.act(chat(FRIEND, "来一把"));
    rig.until("好友私聊发出", |m| heard(m, FRIEND, "来一把")).await;
    assert!(rig.model.toasts.is_empty(), "{:?}", rig.model.toasts);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn champ_select_message_is_accepted() {
    let mut rig = Rig::new("chat-room", fast(5.0)).await;
    rig.reach_lobby().await;
    rig.mock.jump("planning", true);
    rig.until("选人房间", |m| m.room_id().is_some()).await;
    let room = rig.model.room_id().unwrap().clone();
    rig.act(chat(&room, "我玩上单"));
    rig.until("选人聊天发出", |m| heard(m, &room, "我玩上单")).await;
    assert!(rig.model.toasts.is_empty(), "{:?}", rig.model.toasts);
}

/// 没有别的测试发到的几种请求体，也要过一遍类型校验。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn custom_room_and_rune_pages_have_the_right_types() {
    let mut rig = Rig::new("shapes", fast(5.0)).await;
    rig.until("登录数据", |m| m.me.is_some() && !m.pages.is_empty() && !m.styles.is_empty()).await;
    rig.act(Intent::CreateCustom { draft: true });
    rig.until("自定义房间", |m| m.phase == Phase::Lobby && m.lobby.is_some()).await;
    let page = rig.model.pages.iter().find(|p| !p.current).unwrap().id;
    rig.act(Intent::SelectPage(page));
    rig.until("切换符文页", |m| m.current_page().is_some_and(|p| p.id == page)).await;
    let count = rig.model.pages.len();
    let mut draft = flow::RuneDraft::from_page(rig.model.current_page().unwrap());
    draft.page_id = 0;
    rig.act(Intent::SavePage(draft));
    rig.until("新建符文页", |m| m.pages.len() == count + 1).await;
    rig.act(Intent::StartCustom);
    rig.until("自定义选人", |m| m.session.is_some()).await;
    rig.act(Intent::Dodge);
    rig.until("退出选人", |m| m.session.is_none()).await;
    assert!(rig.model.toasts.is_empty(), "{:?}", rig.model.toasts);
}

/// 界面只说一句中文，状态是失败，输入框据此把字留着。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn refused_message_is_reported_in_chinese_and_not_resent() {
    let mut rig = Rig::new("chat-refused", fast(5.0)).await;
    rig.reach_lobby().await;
    rig.mock.fault("/messages", FaultKind::Reject);
    rig.act(chat(FRIEND, "来一把"));
    let key = rig.model.last_chat();
    rig.until("发送失败", |m| matches!(m.ops.state(key), Some(OpState::Failed(_)))).await;
    assert_eq!(rig.model.toasts.last().unwrap().text, "发送消息失败：客户端没有接受");
    rig.idle(500).await;
    assert_eq!(rig.sent("/messages"), 1, "失败后不自动重发");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn practice_tool_bots_and_team_switch() {
    let mut rig = Rig::new("practice", fast(5.0)).await;
    rig.until("登录数据", |m| m.me.is_some() && !m.queues.is_empty()).await;
    rig.act(Intent::CreatePractice);
    rig.until("训练模式房间", |m| {
        m.phase == Phase::Lobby
            && m.lobby.as_ref().is_some_and(|l| l.game_config.is_custom && l.game_config.game_mode == "PRACTICETOOL")
    })
    .await;
    rig.act(Intent::AddBot { team: 200, champion: 1 });
    rig.until("红队已加电脑", |m| m.lobby.as_ref().is_some_and(|l| l.game_config.custom_team200.len() == 1)).await;
    let bot_name = rig.model.lobby.as_ref().unwrap().game_config.custom_team200[0].summoner_internal_name.clone();
    rig.act(Intent::SwitchTeams);
    rig.until("已换到红队", |m| m.lobby.as_ref().is_some_and(|l| l.game_config.custom_team100.is_empty())).await;
    rig.act(Intent::RemoveBot(bot_name));
    rig.until("电脑已移除", |m| m.lobby.as_ref().is_some_and(|l| l.game_config.custom_team200.len() == 1)).await;
    rig.act(Intent::StartCustom);
    rig.until("训练模式选人", |m| m.session.is_some()).await;
    assert!(rig.model.toasts.is_empty(), "{:?}", rig.model.toasts);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tft_queue_skips_champ_select_straight_to_game() {
    let mut rig = Rig::new("tft", fast(6.0)).await;
    rig.until("登录数据", |m| m.me.is_some() && !m.queues.is_empty()).await;
    rig.act(Intent::CreateQueue(1100));
    rig.until("云顶排位房间", |m| {
        m.phase == Phase::Lobby && m.lobby.as_ref().is_some_and(|l| l.game_config.queue_id == 1100)
    })
    .await;
    rig.act(Intent::StartSearch);
    rig.until("就位确认", |m| m.phase == Phase::ReadyCheck && m.ready.is_some()).await;
    rig.act(Intent::Accept);
    rig.until("直接进云顶对局", |m| m.phase == Phase::InGame).await;
    assert!(rig.model.board.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mythic_chroma_child_skin_can_be_selected() {
    let mut rig = Rig::new("chroma", fast(4.0)).await;
    rig.reach_lobby().await;
    rig.mock.jump("final", true);
    rig.until("皮肤清单到位", |m| !m.skins.is_empty()).await;
    let child_id = rig
        .model
        .skins
        .iter()
        .flat_map(|s| &s.child_skins)
        .find(|c| c.is_usable())
        .map(|c| c.id)
        .expect("模拟皮肤应含可用炫彩/臻彩");
    rig.idle(600).await;
    rig.act(Intent::Skin(child_id));
    rig.until("已选上臻彩或炫彩", |m| m.board.as_ref().and_then(|b| b.me()).is_some_and(|s| s.skin == child_id)).await;
    assert!(rig.model.toasts.is_empty(), "{:?}", rig.model.toasts);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ready_check_tucks_official_ux_promptly_and_keeps_focus() {
    let mut rig = Rig::new("ready-ux", Script { native: true, ..fast(2.0) }).await;
    rig.until("大厅关掉官方界面", |m| m.connected && m.ux.mode == UxMode::Ours && !m.ux_running).await;
    rig.reach_lobby().await;
    rig.effects.clear();
    rig.mock.jump("ready", false);
    rig.until("就位确认", |m| m.phase == Phase::ReadyCheck && m.ready.is_some()).await;
    rig.idle(1_200).await;
    assert!(!rig.mock.ux_visible(), "匹配确认期间弹出的官方界面应被快速收起");
    let focus_shows = rig.effects.iter().filter(|e| matches!(e, Effect::Show { focus: true })).count();
    assert_eq!(focus_shows, 1, "只应进入就位确认时聚焦一次，不能反复抢焦点：{focus_shows}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quit_client_only_works_outside_game() {
    let mut rig = Rig::new("quit-client", fast(5.0)).await;
    rig.reach_lobby().await;
    rig.mock.jump("game", true);
    rig.until("对局中", |m| m.phase == Phase::InGame).await;
    rig.act(Intent::QuitClient);
    rig.idle(300).await;
    assert_eq!(rig.sent("process-control/v1/process/quit"), 0, "对局中绝不请求退出官方客户端");
    rig.mock.jump("eog", true);
    rig.until("结算", |m| m.phase == Phase::EndOfGame).await;
    rig.act(Intent::QuitClient);
    rig.until("已请求官方客户端退出", |m| m.ops.state(OpKey::QuitClient) == Some(&OpState::Done)).await;
    assert_eq!(rig.sent("process-control/v1/process/quit"), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tft_cosmetics_load_and_switch_via_loadouts() {
    let mut rig = Rig::new("tft-cosmetics", fast(5.0)).await;
    rig.until("登录数据", |m| m.me.is_some() && !m.queues.is_empty()).await;
    rig.act(Intent::CreateQueue(1100));
    rig.until("云顶装扮就绪", |m| {
        m.tft.has_account_loadout()
            && m.tft.selected(flow::TftSlot::Companion) == Some(30002)
            && m.tft.owned_items(flow::TftSlot::Companion).len() == 6
            && m.tft.owned_items(flow::TftSlot::MapSkin).len() == 4
            && m.tft.owned_items(flow::TftSlot::DamageSkin).len() == 4
    })
    .await;
    // 未拥有的装扮绝不混入列表
    assert!(!rig.model.tft.owned_items(flow::TftSlot::Companion).iter().any(|c| c.item_id == 30099));

    rig.act(Intent::EquipTft { slot: flow::TftSlot::Companion, item_id: 30004 });
    rig.act(Intent::EquipTft { slot: flow::TftSlot::MapSkin, item_id: 1003 });
    rig.act(Intent::EquipTft { slot: flow::TftSlot::DamageSkin, item_id: 2003 });
    rig.until("三项装扮全部切换完成", |m| {
        m.tft.selected(flow::TftSlot::Companion) == Some(30004)
            && m.tft.selected(flow::TftSlot::MapSkin) == Some(1003)
            && m.tft.selected(flow::TftSlot::DamageSkin) == Some(2003)
    })
    .await;
    assert_eq!(rig.sent("/lol-loadouts/v4/loadouts/tft-account-loadout-1"), 3);
    let last_body = rig.mock.bodies("/lol-loadouts/v4/loadouts/tft-account-loadout-1").pop().expect("应有 loadout 请求体");
    assert_eq!(last_body["loadout"]["EMOTE_WHEEL_TOP"]["itemId"], 888, "切换云顶装扮不得误清其他槽位");
    assert!(rig.model.toasts.is_empty(), "{:?}", rig.model.toasts);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tft_cosmetics_falls_back_to_selection_endpoint_when_loadouts_rejected() {
    let mut rig = Rig::new("tft-fallback", fast(5.0)).await;
    rig.until("登录数据", |m| m.me.is_some() && !m.queues.is_empty()).await;
    rig.act(Intent::CreateQueue(1100));
    rig.until("云顶装扮就绪", |m| m.tft.has_account_loadout() && m.tft.selected(flow::TftSlot::Companion) == Some(30002)).await;

    rig.mock.fault("/lol-loadouts/v4/loadouts/", FaultKind::Reject);
    rig.act(Intent::EquipTft { slot: flow::TftSlot::Companion, item_id: 30005 });
    rig.until("降级到 selection 接口切换成功", |m| m.tft.selected(flow::TftSlot::Companion) == Some(30005)).await;
    assert_eq!(rig.sent("/lol-loadouts/v4/loadouts/tft-account-loadout-1"), 1);
    assert_eq!(rig.sent("/lol-cosmetics/v1/selection/companion"), 1);
    assert!(rig.model.toasts.is_empty(), "自动降级成功时不应弹失败提示：{:?}", rig.model.toasts);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bp_rapid_popups_never_falsely_yield_and_keep_ux_hidden() {
    let mut rig = Rig::new("bp-suppress", Script { native: true, ..fast(2.0) }).await;
    rig.until("大厅接管完成", |m| m.connected && m.ux.mode == UxMode::Ours && !m.ux_running).await;
    rig.reach_lobby().await;

    rig.mock.jump("ready", false);
    rig.until("就位确认激活压制", |m| m.phase == Phase::ReadyCheck && m.should_suppress_ux()).await;
    rig.idle(900).await;
    assert!(!rig.mock.ux_visible(), "匹配确认弹出应被收起");

    // 连续模拟 BP 多个节点（ban / pick / final）反复弹出原生窗口
    for scene in ["ban", "pick", "final"] {
        rig.mock.jump(scene, true);
        rig.until("BP 阶段持续压制且不误判 yielded", |m| {
            m.phase == Phase::ChampSelect && m.should_suppress_ux() && !m.ux.yielded
        })
        .await;
        rig.idle(900).await;
        assert!(!rig.mock.ux_visible(), "BP 阶段 {scene} 原生窗口应已收起");
        assert!(!rig.model.ux.yielded, "BP 阶段 {scene} 不应误触发 yielded");
    }

    // 切回官方界面立即停止压制，重新接管后即使进入对局也持续隐藏 LeagueClientUx（不碰游戏本体）
    rig.act(Intent::HandBack);
    rig.until("切回官方后停止压制", |m| m.ux.mode == UxMode::Official && !m.should_suppress_ux()).await;
    rig.act(Intent::TakeOver);
    rig.until("重新接管恢复压制", |m| m.ux.mode == UxMode::Ours && m.should_suppress_ux()).await;
    rig.mock.jump("game", true);
    rig.until("进入对局仍持续压制官方窗口不让其弹出盖住游戏", |m| {
        m.phase == Phase::InGame && m.should_suppress_ux()
    })
    .await;
}

/// 回归 Bug 1：训练模式、自定义征召/盲选/大乱斗全部按 16.x 协议（含 queueId）建房成功，且支持从旧房直接切换与旧服降级。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn all_custom_and_practice_modes_succeed_with_modern_and_legacy_servers() {
    let mut rig = Rig::new("custom-16x", fast(5.0)).await;
    rig.until("登录与自定义队列数据就绪", |m| m.me.is_some() && m.custom_queues.is_some()).await;

    for (label, intent, want_mode, want_map, want_queue) in [
        ("训练模式", Intent::CreatePractice, "PRACTICETOOL", 11, 3140),
        ("自定义征召", Intent::CreateCustom { draft: true }, "CLASSIC", 11, 3110),
        ("自定义盲选", Intent::CreateCustom { draft: false }, "CLASSIC", 11, 3100),
        ("自定义大乱斗", Intent::CreateCustomAram, "ARAM", 12, 3220),
    ] {
        rig.act(intent);
        rig.until(label, move |m| {
            m.phase == Phase::Lobby
                && m.lobby.as_ref().is_some_and(|l| {
                    l.game_config.is_custom
                        && l.game_config.game_mode == want_mode
                        && l.game_config.map_id == want_map
                        && l.game_config.queue_id == want_queue
                })
        })
        .await;
    }
    assert!(rig.model.toasts.is_empty(), "所有训练/自定义模式不应弹出拒绝提示：{:?}", rig.model.toasts);

    // 验证旧服（仅认 isCustom: true + 小号 mutator）能自动降级一次并成功建房，不弹报错
    let mut legacy = Rig::new("custom-legacy", Script { legacy_custom: true, ..fast(5.0) }).await;
    legacy.until("登录数据", |m| m.me.is_some() && m.custom_queues.is_some()).await;
    legacy.act(Intent::CreatePractice);
    legacy
        .until("旧服自动降级创建训练模式", |m| {
            m.phase == Phase::Lobby
                && m.lobby.as_ref().is_some_and(|l| l.game_config.is_custom && l.game_config.game_mode == "PRACTICETOOL")
        })
        .await;
    assert_eq!(legacy.sent("POST /lol-lobby/v2/lobby"), 2, "首次 16.x 被拒后应自动降级重试一次");
    assert!(legacy.model.toasts.is_empty(), "降级成功不应弹错误提示：{:?}", legacy.model.toasts);
}

/// 回归 Bug 2：结算页/点赞页点击“回到大厅”走 dismiss-stats / skip-pre-end-of-game（绝不误发 DELETE lobby 被拒）；
/// 自定义/训练模式结算点击“再来一局”被后台拒收时自动降级回大厅。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn postgame_exit_and_custom_play_again_return_home_without_refusal() {
    let mut rig = Rig::new("eog-home", fast(5.0)).await;
    rig.reach_lobby().await;
    rig.mock.jump("eog", true);
    rig.until("进入结算页", |m| m.phase == Phase::EndOfGame && m.eog.is_some()).await;

    // EndOfGame 点击“回到大厅”走 POST /lol-end-of-game/v1/state/dismiss-stats
    rig.act(Intent::ExitPostgame);
    rig.until("结算页成功回到主页", |m| m.phase == Phase::None && m.eog.is_none()).await;
    assert_eq!(rig.sent("/lol-end-of-game/v1/state/dismiss-stats"), 1);
    assert_eq!(rig.sent("DELETE /lol-lobby/v2/lobby"), 0, "结算页绝不能发 DELETE /lol-lobby/v2/lobby");
    assert!(rig.model.toasts.is_empty(), "{:?}", rig.model.toasts);

    // 即使在 EndOfGame 收到 Intent::LeaveLobby 也会自动转走 dismiss-stats
    rig.mock.jump("eog", true);
    rig.until("再次进入结算页", |m| m.phase == Phase::EndOfGame).await;
    rig.act(Intent::LeaveLobby);
    rig.until("兜底转走 dismiss-stats 回到主页", |m| m.phase == Phase::None).await;
    assert_eq!(rig.sent("/lol-end-of-game/v1/state/dismiss-stats"), 2);
    assert!(rig.model.toasts.is_empty(), "{:?}", rig.model.toasts);

    // 自定义房间结束后点“再来一局”：后台拒绝 play-again 时自动降级 dismiss-stats 回大厅
    rig.act(Intent::CreatePractice);
    rig.until("训练模式房间", |m| m.phase == Phase::Lobby && m.lobby.as_ref().is_some_and(|l| l.game_config.is_custom)).await;
    rig.mock.jump("eog", true);
    rig.until("训练模式结算", |m| m.phase == Phase::EndOfGame).await;
    rig.act(Intent::PlayAgain);
    rig.until("自定义再来一局自动降级回大厅", |m| m.phase == Phase::None).await;
    assert_eq!(rig.sent("/lol-lobby/v2/play-again"), 1);
    assert_eq!(rig.sent("/lol-end-of-game/v1/state/dismiss-stats"), 3);
    assert!(rig.model.toasts.is_empty(), "自动降级成功不应弹错误提示：{:?}", rig.model.toasts);
}

/// 回归 Bug 3：对局进行中（InGame）在稳定期后安全 kill-ux 释放原生界面内存（且绝不在 GameStart/选人里关），
/// 结算退回大厅后也能正常再次释放。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn in_game_safely_kills_ux_after_settle_to_free_memory() {
    let mut rig = Rig::new("ingame-kill", Script { native: true, ..fast(4.0) }).await;
    rig.until("大厅先关掉一次", |m| m.connected && m.ux.mode == UxMode::Ours && !m.ux_running).await;
    rig.reach_lobby().await;

    // 模拟选人拉起官方界面后进入对局并停留在 InGame
    rig.mock.jump("final", true);
    rig.until("选人中官方界面被拉起", |m| m.phase == Phase::ChampSelect && m.ux_running).await;
    let kills_before = rig.sent("kill-ux");
    rig.mock.jump("game", true);
    rig.until("进入 InGame", |m| m.phase == Phase::InGame).await;
    assert_eq!(rig.sent("kill-ux"), kills_before, "刚进对局稳定期内不能立刻 kill-ux");

    // 超过 8 秒稳定期后自动 kill-ux 一次释放原生界面内存
    rig.until("对局稳定后释放原生界面内存", |m| m.phase == Phase::InGame && !m.ux_running).await;
    assert_eq!(rig.sent("kill-ux"), kills_before + 1);
    assert!(rig.mock.kills().iter().all(|p| matches!(*p, "None" | "Lobby" | "InProgress")), "{:?}", rig.mock.kills());

    // 结算退回大厅后若原生界面再次拉起，回到主页后仍能第一时间关掉
    rig.mock.jump("eog", true);
    rig.until("结算阶段", |m| m.phase == Phase::EndOfGame).await;
    rig.act(Intent::ExitPostgame);
    rig.until("退回主页并保持原生界面关闭", |m| m.phase == Phase::None && !m.ux_running).await;
}

/// 回归 v0.6.0 观众反馈：云顶之弈建房过滤隐藏/内部队列、跨模式/自定义/结算态自动前置清理、并对禁用队列给出明确中文提示。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tft_lobby_filters_hidden_queues_handles_cross_mode_and_postgame_and_explains_refusals() {
    let mut rig = Rig::new("tft-lobby-fix", fast(5.0)).await;
    rig.until("模式清单就绪", |m| m.me.is_some() && !m.queues.is_empty()).await;

    // 1) 隐藏/内部云顶队列（1101 单人排位、7011 个性化查看器）绝不出现在可选列表中，真正开放的云顶队列正常保留
    let selectable: Vec<i64> =
        rig.model.queues.iter().filter(|q| flow::room::is_lobby_selectable_queue(q)).map(|q| q.id).collect();
    assert!(selectable.contains(&1090) && selectable.contains(&1100) && selectable.contains(&1160), "{selectable:?}");
    assert!(!selectable.contains(&1101) && !selectable.contains(&7011), "隐藏/内部云顶队列不得混入：{selectable:?}");

    // 2) 从峡谷单双排房间直接切云顶排位 -> 自动先 DELETE 旧房再 POST，不触发 CANNOT_CHANGE_QUEUE
    rig.act(Intent::CreateQueue(420));
    rig.until("进入单双排房间", |m| m.lobby.as_ref().is_some_and(|l| l.game_config.queue_id == 420)).await;
    rig.act(Intent::CreateQueue(1100));
    rig.until("跨模式切换到云顶排位", |m| m.lobby.as_ref().is_some_and(|l| l.game_config.queue_id == 1100)).await;
    assert_eq!(rig.sent("DELETE /lol-lobby/v2/lobby"), 1);

    // 3) 从云顶排位直接切回极地大乱斗 -> 同样先 DELETE 旧房再 POST
    rig.act(Intent::CreateQueue(450));
    rig.until("跨模式切回极地大乱斗", |m| m.lobby.as_ref().is_some_and(|l| l.game_config.queue_id == 450)).await;
    assert_eq!(rig.sent("DELETE /lol-lobby/v2/lobby"), 2);

    // 4) 从训练模式房间直接切云顶匹配 -> 同样先 DELETE 旧房再 POST
    rig.act(Intent::CreatePractice);
    rig.until("进入训练模式", |m| m.lobby.as_ref().is_some_and(|l| l.game_config.is_custom)).await;
    rig.act(Intent::CreateQueue(1090));
    rig.until("从训练模式切云顶匹配", |m| m.lobby.as_ref().is_some_and(|l| l.game_config.queue_id == 1090)).await;
    assert!(rig.model.toasts.is_empty(), "跨模式与自定义切云顶不应出现拒绝提示：{:?}", rig.model.toasts);

    // 5) 处于结算页时请求创建云顶排位 -> 自动先 dismiss-stats，再建云顶房
    rig.mock.jump("eog", true);
    rig.until("进入结算页", |m| m.phase == Phase::EndOfGame).await;
    rig.act(Intent::CreateQueue(1100));
    rig.until("结算页自动退结算并建云顶排位", |m| {
        m.phase == Phase::Lobby && m.lobby.as_ref().is_some_and(|l| l.game_config.queue_id == 1100)
    })
    .await;
    assert_eq!(rig.sent("/lol-end-of-game/v1/state/dismiss-stats"), 1);
    assert!(rig.model.toasts.is_empty(), "结算页建云顶房不应弹报错：{:?}", rig.model.toasts);

    // 6) 若请求已下线/未开放队列，后台返回 QUEUE_NOT_AVAILABLE，界面应显示明确中文原因而非“客户端没有接受”
    rig.act(Intent::LeaveLobby);
    rig.until("离开房间", |m| m.lobby.is_none()).await;
    rig.act(Intent::CreateQueue(1700));
    rig.until("显示明确未开放原因", |m| m.toasts.iter().any(|t| t.text.contains("暂未开放"))).await;
    assert_eq!(rig.model.toasts.last().unwrap().text, "创建房间失败：该模式暂未开放或已下线");
}

/// 回归 Item 355：转移房主、好友官方分组与同局/同房数据、房间队内聊天、赛后点赞/收到点赞/赛后聊天/加好友/举报。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn party_promote_lobby_chat_friend_groups_and_postgame_social_actions() {
    let mut rig = Rig::new("social-postgame", fast(6.0)).await;
    rig.reach_lobby().await;

    // 1) 官方好友分组自动拉取并按优先级排序
    rig.until("好友分组就绪", |m| m.friend_groups.len() == 2).await;
    assert_eq!(rig.model.friend_groups[0].name, "开黑");
    assert_eq!(rig.model.friend_groups[1].name, "一般");

    // 2) 大厅队内聊天室（party）自动关联并可发消息
    rig.until("大厅队内聊天室就绪", |m| m.lobby_chat_id().is_some()).await;
    let party_room = rig.model.lobby_chat_id().unwrap().clone();
    rig.act(chat(&party_room, "这把走下路"));
    rig.until("大厅队内聊天发出", |m| heard(m, &party_room, "这把走下路")).await;

    // 3) 邀请好友进队后执行「转移房主」
    rig.act(Intent::InviteFriend(2001));
    rig.until("好友进队", |m| m.lobby.as_ref().is_some_and(|l| l.members.len() == 2)).await;
    assert!(rig.model.lobby.as_ref().unwrap().local_member.is_leader);
    rig.act(Intent::Promote(2001));
    rig.until("房主已转移给队友", |m| {
        m.lobby
            .as_ref()
            .is_some_and(|l| !l.local_member.is_leader && l.members.iter().any(|x| x.summoner_id == 2001 && x.is_leader))
    })
    .await;
    assert_eq!(rig.sent("/lol-lobby/v2/lobby/members/2001/promote"), 1);

    // 4) 进入结算页：验证收到点赞数、给队友点赞、赛后聊天、加好友、举报全链路
    rig.mock.jump("eog", true);
    rig.until("结算与点赞数据就绪", |m| {
        m.phase == Phase::EndOfGame
            && m.eog.is_some()
            && m.honors_received == 2
            && m.honor_ballot.is_some()
            && m.postgame_chat_id().is_some()
    })
    .await;
    let game_id = rig.model.eog.as_ref().unwrap().game_id;
    let post_room = rig.model.postgame_chat_id().unwrap().clone();

    rig.act(chat(&post_room, "GG 打得好"));
    rig.until("赛后聊天发出", |m| heard(m, &post_room, "GG 打得好")).await;

    rig.act(Intent::HonorPlayer {
        game_id,
        summoner_id: 3001,
        puuid: "00000000-0000-4000-8000-000000003001".into(),
        category: "HEART".into(),
    });
    rig.until("给队友点赞成功", |m| m.honored_players.contains(&3001)).await;
    assert_eq!(rig.sent("/lol-honor-v2/v1/honor-player"), 1);

    rig.act(Intent::AddFriend {
        summoner_id: 3002,
        puuid: "00000000-0000-4000-8000-000000003002".into(),
        game_name: "别追我没闪".into(),
        tag_line: "8848".into(),
    });
    rig.until("赛后加好友成功", |m| m.added_friends.contains(&3002)).await;
    assert_eq!(rig.sent("/lol-chat/v1/friend-requests"), 1);

    rig.act(Intent::ReportPlayer { game_id, summoner_id: 9006, puuid: "p6".into(), categories: vec!["VERBAL_ABUSE".into()] });
    rig.until("赛后举报成功", |m| m.reported_players.contains(&9006)).await;
    assert_eq!(rig.sent("/lol-player-report-sender/v1/end-of-game-reports"), 1);
}

/// 回归：战绩对局回放（metadata -> download -> watch）、队内语音开麦/闭麦/扬声器静音，以及房间内 1 键直切模式。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replays_voice_and_one_click_party_mode_switch() {
    let mut rig = Rig::new("replays-voice-switch", fast(6.0)).await;
    rig.reach_lobby().await;

    // 1) 队内语音会话随房间自动就绪，切换麦克风与扬声器静音经 /lol-voice/v1/sessions/{id} 生效
    rig.until("队内语音会话就绪", |m| m.voice_active && m.voice_session_id.as_deref() == Some("party-voice-1")).await;
    assert!(!rig.model.voice_mic_muted);
    assert!(!rig.model.voice_speaker_muted);
    rig.act(Intent::SetVoiceMicMuted(true));
    rig.until("麦克风已闭麦", |m| m.voice_mic_muted).await;
    assert_eq!(rig.sent("/lol-voice/v1/sessions/party-voice-1"), 1);

    rig.act(Intent::SetVoiceSpeakerMuted(true));
    rig.until("扬声器已静音", |m| m.voice_speaker_muted).await;
    assert_eq!(rig.sent("/lol-voice/v1/sessions/party-voice-1"), 2);

    // 2) 战绩回放：查询 metadata -> 下载回放 -> 变为 watch -> 观看回放
    rig.act(Intent::LoadHistory);
    rig.until("战绩加载完成", |m| m.history.as_ref().is_some_and(|h| !h.is_empty())).await;
    let game_id = rig.model.history.as_ref().unwrap()[0].game_id;
    rig.act(Intent::LoadReplay(game_id));
    rig.until("回放元数据可读", |m| m.replays.get(&game_id).is_some_and(|r| r.state == "found")).await;

    rig.act(Intent::DownloadReplay(game_id));
    rig.until("回放下载完成可观看", |m| m.replays.get(&game_id).is_some_and(|r| r.state == "watch")).await;
    assert_eq!(rig.sent(&format!("/lol-replays/v1/rofls/{game_id}/download")), 1);

    rig.act(Intent::WatchReplay(game_id));
    rig.until("触发观看回放提示", |m| m.toasts.iter().any(|t| t.text.contains("正在打开回放"))).await;
    assert_eq!(rig.sent(&format!("/lol-replays/v1/rofls/{game_id}/watch")), 1);

    // 3) 房间内左侧边栏 1 键直切模式：单双排(420) -> 极地大乱斗(450) -> 云顶排位(1100) -> 训练模式 -> 单双排(420)
    rig.model.toasts.clear();
    rig.act(Intent::CreateQueue(450));
    rig.until("1 键直切大乱斗", |m| m.lobby.as_ref().is_some_and(|l| l.game_config.queue_id == 450)).await;

    rig.act(Intent::CreateQueue(1100));
    rig.until("1 键直切云顶排位", |m| m.lobby.as_ref().is_some_and(|l| l.game_config.queue_id == 1100)).await;

    rig.act(Intent::CreatePractice);
    rig.until("1 键直切训练模式", |m| m.lobby.as_ref().is_some_and(|l| l.game_config.game_mode == "PRACTICETOOL")).await;

    rig.act(Intent::CreateQueue(420));
    rig.until("1 键切回单双排", |m| m.lobby.as_ref().is_some_and(|l| l.game_config.queue_id == 420)).await;
    assert!(rig.model.toasts.is_empty(), "房间内连续一键切换模式不应出现错误提示：{:?}", rig.model.toasts);
}
