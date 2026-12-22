//! 数据层连着模拟的客户端后台和模拟的外部服务器跑，网络收发都是真的。

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use flow::{Board, Model, Phase};
use insights::*;
use lcu::discover::{DirSource, platform, probe};
use mock_lcu::{
    Mock, Script,
    remote::{Break, puuid},
};
use serde_json::{Value, json};

const ME: i64 = 1001;

/// 测试完删掉自己建的临时目录。
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Lab {
    mock: Mock,
    dir: Scratch,
    insights: Insights,
    updates: async_channel::Receiver<Update>,
    draft: Arc<DraftView>,
    loadout: Arc<LoadoutView>,
    hall: Arc<HallView>,
    players: Arc<PlayersView>,
    history: Arc<HistoryView>,
    notes: Arc<HashMap<String, Note>>,
    note_failed: bool,
    traces: Vec<String>,
}

impl Lab {
    async fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("insights-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let script = Script { social: false, real_art: false, native: false, dodges: 0, rebounds: 0, ..Script::default() };
        let mock = Mock::start(&dir, script).await.unwrap();
        let url = mock.remote().url.clone();
        let mut lab = Self::attach(mock, Scratch(dir), &url);
        lab.connect();
        lab
    }

    fn attach(mock: Mock, dir: Scratch, url: &str) -> Self {
        let (insights, updates) = Insights::spawn(Config {
            cache: Some(dir.0.join("cache")),
            notes: Some(dir.0.join("notes.json")),
            endpoints: Endpoints::mock(url),
        });
        Self {
            mock,
            dir,
            insights,
            updates,
            draft: Arc::default(),
            loadout: Arc::default(),
            hall: Arc::default(),
            players: Arc::default(),
            history: Arc::default(),
            notes: Arc::default(),
            note_failed: false,
            traces: Vec::new(),
        }
    }

    /// 数据层重启，换一个外部服务器地址，缓存还在。
    fn reopen(self, url: Option<&str>) -> Self {
        let url = url.map_or(self.mock.remote().url.clone(), Into::into);
        Self::attach(self.mock, self.dir, &url)
    }

    fn connect(&mut self) {
        let source = DirSource(self.dir.0.clone());
        let region = platform(&source).and_then(|p| Region::parse(&p));
        assert_eq!(region, Some(Region::Hn10));
        self.insights.link().client(probe(&source).creds.as_ref(), region);
    }

    fn take(&mut self, update: Update) {
        match update {
            Update::Draft(v) => self.draft = v,
            Update::Loadout(v) => self.loadout = v,
            Update::Hall(v) => self.hall = v,
            Update::Players(v) => self.players = v,
            Update::History(v) => self.history = v,
            Update::Notes(v) => self.notes = v,
            Update::NoteFailed => self.note_failed = true,
            Update::Trace(line) => self.traces.push(line),
        }
    }

    async fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let limit = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(Instant::now() < limit, "等不到：{what}\n{:#?}", self.traces);
            if let Ok(Ok(update)) = tokio::time::timeout(Duration::from_millis(50), self.updates.recv()).await {
                self.take(update);
            }
        }
    }

    async fn idle(&mut self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        self.until("时间过去", |_| Instant::now() >= end).await;
    }

    fn count(&self, part: &str) -> usize {
        self.mock.remote().count(part)
    }

    fn player(&self, id: i64) -> &PlayerCard {
        self.players.allies.iter().chain(&self.players.enemies).find(|c| c.puuid == puuid(id)).unwrap()
    }
}

fn member(cell: i64, id: i64, position: &str, champion: i64) -> Value {
    json!({ "cellId": cell, "summonerId": id, "puuid": if id > 0 { puuid(id) } else { String::new() }, "assignedPosition": position,
            "championId": champion, "gameName": format!("队友{id}"), "tagLine": "1", "nameVisibilityType": if id > 0 { "VISIBLE" } else { "HIDDEN" } })
}

/// 选人中的状态：我打上路，拿着 `mine`，对面依次亮出 `foes`。
fn picking(queue: i64, mine: i64, foes: &[i64]) -> Model {
    let lanes = ["top", "jungle", "middle", "bottom", "utility"];
    let ours = [ME, 3001, 3002, 3003, 3004];
    let champions = [mine, 0, 0, 0, 0];
    let session = json!({
        "queueId": queue, "localPlayerCellId": 0,
        "myTeam": (0..5).map(|i| member(i as i64, ours[i], if queue == 420 { lanes[i] } else { "" }, champions[i])).collect::<Vec<_>>(),
        "theirTeam": (0..5).map(|i| member(5 + i as i64, 0, "", foes.get(i).copied().unwrap_or(0))).collect::<Vec<_>>(),
        "timer": { "phase": "BAN_PICK" }, "actions": [], "bans": { "myTeamBans": [], "theirTeamBans": [] }
    });
    let session = lcu::json::parse(session).unwrap();
    let mut model = Model::default();
    model.connected = true;
    model.phase = Phase::ChampSelect;
    model.board = Some(Board::build(&session));
    model.session = Some(session);
    model.me = Some(lcu::json::parse(json!({ "puuid": puuid(ME), "summonerId": ME })).unwrap());
    model
}

fn at(phase: Phase) -> Model {
    let mut model = picking(420, 0, &[]);
    (model.phase, model.session, model.board) = (phase, None, None);
    model
}

fn query(who: Who) -> HistoryQuery {
    HistoryQuery { who, region: None, page: 0, queue: None }
}

#[tokio::test]
async fn revealed_opponent_reorders_my_list_and_follows_into_the_loadout() {
    let mut lab = Lab::new("draft").await;
    lab.insights.observe(&picking(420, 0, &[]));
    lab.until("推荐列表", |l| l.draft.status == Status::Ready && l.draft.allies.iter().all(|s| !s.candidates.is_empty())).await;
    let order = |v: &DraftView| v.me().unwrap().candidates.iter().map(|c| c.champion).collect::<Vec<_>>();
    let before = order(&lab.draft);
    assert!(before.len() > 40);

    lab.insights.observe(&picking(420, 54, &[266]));
    lab.until("克制", |l| l.draft.me().is_some_and(|m| m.matchup.is_some())).await;
    let me = lab.draft.me().unwrap();
    assert_eq!((me.opponent, me.lane, me.lane_from), (Some(266), Some(Lane::Top), Some(LaneFrom::Client)));
    assert!(me.matchup.unwrap().games > 1_000 && lab.draft.missing.is_empty());
    assert_ne!(before, order(&lab.draft));

    lab.until("国服参考", |l| l.draft.me().unwrap().candidates.iter().any(|c| c.cn.is_some())).await;
    lab.until("对位出装", |l| l.loadout.status == Status::Ready).await;
    let loadout = lab.loadout.clone();
    assert_eq!(loadout.query, Some(LoadoutQuery { champion: 54, lane: Lane::Top, versus: Some(266) }));
    assert!(!loadout.runes.options.is_empty() && !loadout.core.options.is_empty() && !loadout.spells.options.is_empty());

    // 用户把我改到中路：对手和出装都跟着变
    lab.insights.lane(0, Some(Lane::Mid));
    lab.until("改分路", |l| l.draft.me().unwrap().lane_from == Some(LaneFrom::User)).await;
    assert_eq!(lab.draft.me().unwrap().lane, Some(Lane::Mid));
}

#[tokio::test]
async fn nothing_personal_reaches_the_statistics_sites() {
    let mut lab = Lab::new("privacy").await;
    lab.insights.observe(&picking(420, 54, &[266, 64, 103]));
    lab.insights.hall(Some(103));
    lab.insights.note(&puuid(3001), "队友3001#1", "秘密备注");
    lab.until("全部取完", |l| {
        l.loadout.status == Status::Ready
            && l.hall.build.as_ref().is_some_and(|b| b.status == Status::Ready)
            && l.players.allies.len() == 5
            && l.players.allies.iter().all(|c| c.status == Status::Ready && c.rank.is_some())
    })
    .await;
    let hits = lab.mock.remote().hits();
    let (own, web): (Vec<_>, Vec<_>) = hits.iter().partition(|h| h.target.starts_with("/match-history-query/"));
    assert!(own.len() >= 5 && web.len() >= 12);
    assert!(own.iter().all(|h| h.headers.contains("Bearer mock-access-0")));
    for hit in web {
        let all = format!("{} {}", hit.target, hit.headers).to_lowercase();
        for secret in ["0000-4000", "authorization", "bearer", "cookie", "referer", "rust", "league", "insight", "3001"] {
            assert!(!all.contains(secret), "{secret} 出现在 {all}");
        }
    }
    // 运行记录和磁盘缓存里也没有
    assert!(lab.traces.iter().all(|t| !t.contains("0000-4000") && !t.contains("mock-access")));
    for folder in std::fs::read_dir(lab.dir.0.join("cache")).unwrap().flatten() {
        for file in std::fs::read_dir(folder.path()).unwrap().flatten() {
            assert!(!std::fs::read_to_string(file.path()).unwrap().contains("0000-4000"), "{:?}", file.path());
        }
    }
}

#[tokio::test]
async fn second_run_reads_the_disk_and_survives_being_offline() {
    let mut lab = Lab::new("cache").await;
    let model = picking(420, 54, &[266]);
    lab.insights.observe(&model);
    lab.until("首次", |l| l.loadout.status == Status::Ready && l.draft.me().unwrap().matchup.is_some()).await;
    lab.until("国服参考", |l| l.draft.me().unwrap().candidates.iter().any(|c| c.cn.is_some())).await;
    let web = |l: &Lab| l.count("/api/") + l.count("/go/");
    let before = web(&lab);

    let mut lab = lab.reopen(None);
    lab.insights.observe(&model);
    lab.until("第二次", |l| l.loadout.status == Status::Ready && l.draft.me().is_some_and(|m| m.matchup.is_some())).await;
    lab.idle(300).await;
    assert_eq!(web(&lab), before, "没过期就不再联网");

    // 缓存过期又断网：先给旧的，标明没能更新
    let old = std::time::SystemTime::now() - Duration::from_secs(3 * 86_400);
    for folder in std::fs::read_dir(lab.dir.0.join("cache")).unwrap().flatten() {
        for file in std::fs::read_dir(folder.path()).unwrap().flatten() {
            std::fs::File::options().write(true).open(file.path()).unwrap().set_modified(old).unwrap();
        }
    }
    let mut lab = lab.reopen(Some("http://127.0.0.1:9"));
    lab.insights.observe(&model);
    lab.until("旧数据", |l| matches!(l.draft.status, Status::Stale(_)) && l.draft.me().is_some_and(|m| m.matchup.is_some()))
        .await;
    assert_eq!(lab.draft.status, Status::Stale(Fault::Offline));
}

#[tokio::test]
async fn a_dead_or_changed_service_is_reported_and_recovers_by_itself() {
    let mut lab = Lab::new("broken").await;
    lab.mock.remote().fail("/api/", Break::Status(503));
    let started = Instant::now();
    for i in 0..200 {
        lab.insights.observe(&picking(420, i % 5 + 1, &[]));
    }
    assert!(started.elapsed() < Duration::from_millis(500), "喂状态不等网络");
    lab.until("明说失败", |l| l.draft.status == Status::Failed(Fault::Refused(503))).await;
    assert_eq!(lab.count("champions/ranked"), 1, "失败后隔一会儿再试，不连着打");

    lab.mock.remote().heal();
    lab.until("自己恢复", |l| l.draft.status == Status::Ready).await;

    // 克制数据格式变了：总榜照常用，说明缺了谁
    lab.mock.remote().fail("counters", Break::Garbage);
    lab.insights.observe(&picking(420, 54, &[266]));
    lab.until("部分失败", |l| l.draft.status == Status::Stale(Fault::BadData)).await;
    assert_eq!(lab.draft.missing, [266]);
    assert!(!lab.draft.me().unwrap().candidates.is_empty());
}

#[tokio::test]
async fn requests_are_capped_and_dropped_when_no_longer_needed() {
    let mut lab = Lab::new("cancel").await;
    lab.mock.remote().slow(400);
    lab.insights.observe(&picking(420, 54, &[266, 64, 103, 222, 412]));
    lab.until("全部", |l| {
        l.players.allies.iter().filter(|c| c.status == Status::Ready).count() == 5 && l.draft.missing.is_empty()
    })
    .await;
    assert!(lab.mock.remote().peak() <= 8, "同时 {} 个", lab.mock.remote().peak());

    // 连翻三页，只有最后一页会到
    lab.mock.remote().slow(600);
    for page in 0..3 {
        lab.insights.history(Some(HistoryQuery { page, ..query(Who::Me) }));
        lab.idle(100).await;
    }
    lab.until("第三页", |l| l.history.status == Status::Ready).await;
    assert_eq!(lab.history.query.as_ref().unwrap().page, 2);
    assert!(lab.mock.remote().dropped() >= 2, "前两页应当在半路取消");
}

#[tokio::test]
async fn my_turn_slows_player_lookups_to_one_at_a_time() {
    let mut lab = Lab::new("yield").await;
    let mut lobby = at(Phase::Lobby);
    lobby.lobby = Some(lcu::json::parse(json!({ "gameConfig": { "queueId": 420, "gameMode": "CLASSIC" } })).unwrap());
    lab.insights.observe(&lobby);
    lab.until("大厅里先备好", |l| l.count("lol_101strategy") == 1).await;
    lab.idle(200).await;
    lab.mock.remote().slow(150);
    let mut model = picking(420, 0, &[]);
    let session = model.session.as_mut().unwrap();
    session.actions =
        lcu::json::parse(json!([[{ "id": 1, "actorCellId": 0, "type": "pick", "isInProgress": true, "isAllyAction": true }]]))
            .unwrap();
    model.board = Some(Board::build(session));
    assert_eq!(model.board.as_ref().unwrap().stage, flow::Stage::MyPick);
    let before = lab.count("match-history-query");
    let started = Instant::now();
    lab.insights.observe(&model);
    lab.until("开始查人", |l| l.count("match-history-query") > before).await;
    assert!(started.elapsed() >= Duration::from_millis(750), "刚进选人先不打扰客户端");
    lab.until("查完", |l| l.players.allies.len() == 5 && l.players.allies.iter().all(|c| c.status == Status::Ready)).await;
    // 五个人，每人至少 150 毫秒，一个接一个
    assert!(started.elapsed() >= Duration::from_millis(1_500));
}

#[tokio::test]
async fn allies_then_enemies_with_parties_and_notes() {
    let mut lab = Lab::new("players").await;
    lab.insights.note(&puuid(3002), "队友3002#1", "常甩锅");
    lab.insights.observe(&picking(420, 54, &[]));
    lab.until("队友", |l| {
        l.players.allies.len() == 5
            && l.players
                .allies
                .iter()
                .all(|c| c.status == Status::Ready && c.rank.is_some() && c.favorites.iter().any(|f| f.points > 0))
    })
    .await;
    assert!(lab.players.enemies.is_empty(), "选人时对面没有身份");
    let card = lab.player(3002);
    assert_eq!((card.total.games, card.recent.len(), card.source), (20, 20, Source::Sgp));
    assert_eq!(card.note.as_ref().unwrap().text, "常甩锅");
    assert_eq!(card.rank.as_ref().unwrap().solo.as_ref().unwrap().tier, "DIAMOND");
    assert!(card.rank.as_ref().unwrap().flex.is_none());
    // 近期一起打过八局
    assert_eq!(card.party, Some(Party { id: 1, sure: false }));
    assert_eq!(lab.player(3003).party, card.party);
    assert_eq!(lab.player(3004).party, None);
    assert_eq!(lab.player(ME).on_champion.as_ref().unwrap().champion, 54);

    lab.insights.observe(&at(Phase::InGame));
    lab.until("对面", |l| l.players.enemies.len() == 5 && l.players.enemies.iter().all(|c| c.status == Status::Ready)).await;
    assert!(lab.player(5001).party.unwrap().sure && lab.player(5001).party == lab.player(5002).party);
    assert_eq!(lab.player(3001).party, lab.player(ME).party);
    assert!(lab.player(3002).party.unwrap().sure);
    assert_eq!(lab.player(5001).champion, 266);
    assert_eq!(lab.count("match-history-query"), 10, "队友选人时查过，不再查");

    // 结算页还留着，方便写备注；回大厅就清掉
    lab.insights.observe(&at(Phase::EndOfGame));
    lab.idle(200).await;
    assert_eq!(lab.players.enemies.len(), 5);
    lab.insights.observe(&at(Phase::Lobby));
    lab.until("清掉", |l| l.players.allies.is_empty()).await;
}

#[tokio::test]
async fn expired_token_is_renewed_and_dead_sgp_falls_back_to_the_client() {
    let mut lab = Lab::new("token").await;
    lab.insights.observe(&at(Phase::Lobby));
    lab.insights.history(Some(query(Who::Me)));
    lab.until("第一次", |l| l.history.status == Status::Ready).await;
    lab.mock.remote().expire_token();
    lab.insights.history(Some(HistoryQuery { page: 1, ..query(Who::Puuid(puuid(ME))) }));
    lab.until("换令牌", |l| {
        l.history.status == Status::Ready && !l.history.games.is_empty() && l.history.query.as_ref().unwrap().page == 1
    })
    .await;
    assert_eq!(lab.history.source, Source::Sgp);

    lab.mock.remote().fail("match-history-query", Break::Status(500));
    lab.insights.history(Some(query(Who::Puuid(puuid(3001)))));
    lab.until("退回客户端", |l| l.history.status == Status::Ready && l.history.puuid == puuid(3001)).await;
    assert_eq!((lab.history.source, lab.history.games.len()), (Source::Client, 20));
    // 别的大区没有退路，如实说失败
    lab.insights.history(Some(HistoryQuery { region: Some(Region::Hn1), ..query(Who::Puuid(puuid(3001))) }));
    lab.until("失败", |l| l.history.status == Status::Failed(Fault::Refused(500))).await;

    lab.insights.link().client(None, None);
    lab.until("断开", |l| l.history.status == Status::Failed(Fault::NoClient)).await;
}

#[tokio::test]
async fn history_pages_to_the_end_and_finds_others_by_name() {
    let mut lab = Lab::new("history").await;
    lab.insights.observe(&at(Phase::Lobby));
    for (page, games, more) in [(0, 20, true), (1, 20, true), (2, 5, false)] {
        lab.insights.history(Some(HistoryQuery { page, ..query(Who::Me) }));
        lab.until("翻页", |l| l.history.status == Status::Ready && l.history.query.as_ref().unwrap().page == page).await;
        assert_eq!((lab.history.games.len(), lab.history.more), (games, more));
        assert!(lab.history.games.iter().all(|g| g.players.len() == 10));
        assert!(lab.history.games.is_sorted_by(|a, b| a.at >= b.at));
    }
    let who = Who::parse("晚风告白#52013").unwrap();
    lab.insights.history(Some(HistoryQuery { queue: Some(2400), ..query(who.clone()) }));
    lab.until("搜别人", |l| l.history.puuid == puuid(3003) && l.history.rank.is_some()).await;
    assert_eq!(lab.history.name, "晚风告白");
    assert!(lab.history.games.iter().all(|g| g.queue == 2400 && g.mode == "KIWI"));
    assert!(lab.history.games[0].player(&puuid(3003)).unwrap().augments[0] > 0);

    lab.insights.history(Some(HistoryQuery { region: Some(Region::Bgp2), ..query(who) }));
    lab.until("跨区", |l| l.history.status == Status::Ready && l.history.query.as_ref().unwrap().region.is_some()).await;
    assert!(lab.history.rank.is_none(), "段位只能查自己大区的");

    lab.insights.history(Some(query(Who::parse("查无此人#1").unwrap())));
    lab.until("没找到", |l| l.history.status == Status::Failed(Fault::NotFound)).await;
    lab.insights.history(None);
    lab.until("关掉", |l| l.history.query.is_none()).await;
}

#[tokio::test]
async fn kiwi_has_rates_builds_and_augments_from_its_own_source() {
    let mut lab = Lab::new("kiwi").await;
    // 新版本刚上线，掌盟还没有统计，用上一版的
    lab.mock.remote().fail("version_id=16.24", Break::NoData);
    lab.insights.observe(&picking(2400, 103, &[]));
    lab.until("海斗", |l| l.hall.build.as_ref().is_some_and(|b| b.status == Status::Ready)).await;
    let hall = lab.hall.clone();
    assert_eq!((hall.status, hall.mode, hall.patch.as_str()), (Status::Ready, Some(HallMode::Kiwi), "16.23"));
    assert!(hall.rates.len() > 150 && hall.rate(103).unwrap().games > 1_000);
    let build = hall.build.as_ref().unwrap();
    assert!(!build.boots.is_empty() && !build.core.is_empty() && !build.items.is_empty() && !build.spells.is_empty());
    assert!(build.augments.iter().filter(|a| !a.name.is_empty()).count() > 10);
    assert!(lab.draft.allies.is_empty(), "海斗没有分路推荐");
    assert_eq!(lab.count("/api/global/champions"), 0);
}

#[tokio::test]
async fn plain_aram_never_borrows_kiwi_data() {
    let mut lab = Lab::new("aram").await;
    lab.insights.observe(&picking(450, 103, &[]));
    lab.until("大乱斗", |l| l.hall.status == Status::Ready).await;
    assert_eq!((lab.hall.mode, lab.hall.build.is_none()), (Some(HallMode::Aram), true));
    lab.idle(500).await;
    assert_eq!(lab.count("hex_"), 0);
}

#[tokio::test]
async fn notes_stay_on_this_machine() {
    let mut lab = Lab::new("notes").await;
    lab.insights.note(&puuid(3001), "青山入我怀#0317", "会玩打野");
    lab.until("存上", |l| !l.notes.is_empty()).await;
    assert_eq!(lab.mock.remote().hits().len(), 0);
    let mut lab = lab.reopen(None);
    lab.until("重启后还在", |l| l.notes.get(&puuid(3001)).is_some_and(|n| n.text == "会玩打野")).await;
    lab.insights.note("不是编号/..", "", "x");
    lab.until("报告失败", |l| l.note_failed).await;
}

/// 数据都在手里时，从喂状态到拿到新列表要多久。用 `--release -- --nocapture` 看真实数字。
#[tokio::test]
async fn warm_updates_come_back_at_once() {
    let mut lab = Lab::new("warm").await;
    let foes = [266, 64, 103, 222, 412];
    lab.insights.observe(&picking(420, 54, &foes));
    lab.until("备齐", |l| {
        l.draft.missing.is_empty() && l.players.allies.len() == 5 && l.players.allies.iter().all(|c| c.status == Status::Ready)
    })
    .await;
    lab.until("国服参考", |l| l.draft.me().unwrap().candidates.iter().any(|c| c.cn.is_some())).await;
    lab.idle(500).await;
    let mut times = Vec::new();
    for i in 0..100 {
        let model = picking(420, [86, 54][i % 2], &foes);
        let started = Instant::now();
        lab.insights.observe(&model);
        loop {
            let update = lab.updates.recv().await.unwrap();
            let done = matches!(update, Update::Draft(_));
            lab.take(update);
            if done {
                break;
            }
        }
        times.push(started.elapsed());
    }
    times.sort();
    println!("喂状态到拿到列表：中位 {:?}，最慢 {:?}", times[50], times[99]);
    assert!(times[50] < Duration::from_millis(100));
}

#[tokio::test]
async fn dropping_the_handle_ends_the_thread_even_if_a_link_is_kept() {
    let (insights, updates) = Insights::spawn(Config::default());
    let link = insights.link();
    drop(insights);
    link.client(None, None);
    let ended = async { while updates.recv().await.is_ok() {} };
    tokio::time::timeout(Duration::from_secs(5), ended).await.expect("后台线程应当结束");
}
