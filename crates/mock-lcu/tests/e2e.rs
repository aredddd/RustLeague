//! 端到端：真实 TLS + HTTP + WebSocket + 引擎 + 状态机，跑在模拟后台上。

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use flow::{Effect, Intent, Model, OpState, Phase, Stage, UxMode, wanted};
use lcu::{Command, Engine, EngineEvent, discover::DirSource, engine::EngineConfig};
use mock_lcu::{FaultKind, Mock, Script};

struct Rig {
    mock: Mock,
    model: Model,
    engine: Engine,
    events: async_channel::Receiver<EngineEvent>,
    start: Instant,
    effects: Vec<Effect>,
    dir: PathBuf,
}

impl Rig {
    async fn new(name: &str, script: Script) -> Self {
        let dir = std::env::temp_dir().join(format!("mock-lcu-{name}-{}", std::process::id()));
        let mock = Mock::start(&dir, script).await.unwrap();
        let (engine, events) =
            Engine::spawn(EngineConfig { source: Arc::new(DirSource(dir.clone())), wanted, on_credentials: Box::new(|_| {}) });
        Self { mock, model: Model::default(), engine, events, start: Instant::now(), effects: vec![], dir }
    }

    fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    fn run(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect.clone() {
                Effect::Fetch { uri, rev } => self.engine.send(Command::Fetch { uri, rev }),
                Effect::Send { op, method, path, body } => self.engine.send(Command::Send { op, method, path, body }),
                Effect::Poll(ms) => self.engine.send(Command::PollEvery(Duration::from_millis(ms.min(200)))),
                Effect::Hide | Effect::Show => {}
            }
            self.effects.push(effect);
        }
    }

    fn act(&mut self, intent: Intent) {
        let now = self.now();
        let effects = self.model.act(intent, now);
        self.run(effects);
    }

    async fn until(&mut self, what: &str, done: impl Fn(&Model) -> bool) {
        let limit = Instant::now() + Duration::from_secs(15);
        while !done(&self.model) {
            assert!(Instant::now() < limit, "等不到：{what}；阶段 {:?}，提示 {:?}", self.model.phase, self.model.toasts);
            let event = tokio::time::timeout(Duration::from_millis(20), self.events.recv()).await;
            let now = self.now();
            let effects = match event {
                Ok(Ok(event)) => {
                    let epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64() * 1000.0;
                    self.model.on_event(event, now, epoch)
                }
                _ => self.model.tick(now),
            };
            self.run(effects);
        }
    }

    fn sent(&self, part: &str) -> usize {
        self.mock.writes().iter().filter(|w| w.contains(part)).count()
    }

    async fn reach_lobby(&mut self) {
        self.until("登录数据", |m| m.me.is_some() && !m.queues.is_empty() && !m.champions.is_empty()).await;
        self.act(Intent::CreateQueue(420));
        self.until("进入房间", |m| m.phase == Phase::Lobby && m.lobby.is_some()).await;
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.engine.send(Command::Shutdown);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn fast(speed: f64) -> Script {
    Script { speed, dodges: 0, rebounds: 0, social: false }
}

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
    rig.until("接管并关闭官方界面", |m| m.ux.mode == UxMode::Ours && m.connected && !m.ux_running).await;
    // 界面进程没了，凭证只在内存里，连接仍在
    rig.until("自己弹回来", |m| m.ux_running).await;
    rig.until("再次关闭", |m| !m.ux_running).await;
    assert_eq!(rig.sent("kill-ux"), 2);

    let old = rig.mock.port();
    rig.mock.restart().await.unwrap();
    rig.until("发现断线", |m| !m.connected).await;
    rig.until("用新端口重新连上", |m| m.connected && m.me.is_some()).await;
    assert_ne!(old, rig.mock.port());

    rig.act(Intent::HandBack);
    rig.until("切回官方界面", |m| m.ux_running && m.ux.mode == UxMode::Official).await;
    let kills = rig.sent("kill-ux");
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    let now = rig.now();
    let fx = rig.model.tick(now);
    assert!(fx.is_empty() && rig.sent("kill-ux") == kills, "切回后不能再去关它");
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
