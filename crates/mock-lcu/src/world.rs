//! 剧本与规则。所有时间都按 `speed` 缩放；每 50ms 走一次 [`World::tick`]。

use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use crate::{
    data::{self, ME},
    shelf::{self, Shelf},
};

#[derive(Clone, Debug)]
pub struct Script {
    pub speed: f64,
    /// 前几次选人会有人秒退，用来演示回到排队
    pub dodges: u32,
    /// 官方界面被关掉后自己弹回来的次数
    pub rebounds: u32,
    /// 自动加入一条好友邀请和一条私聊
    pub social: bool,
    /// 从 Data Dragon 取真图标（只用于预览和截图，测试里关着，不联网）
    pub real_art: bool,
    /// 选人时按真客户端录到的频率推送（见 [`World::hum`]），测帧耗时用
    pub busy: bool,
    /// 像真后台一样，在就位确认、选人、选人末尾和对局结束时自己把官方界面放出来
    pub native: bool,
    /// 个人主页背景皮肤，0 表示没设置过
    pub backdrop: i64,
    /// 路径里含有这段文字的读取一律失败，空表示都正常
    pub broken: &'static str,
    /// 可禁用清单一直只有“空禁”，点了英雄也不来
    pub no_bans: bool,
    /// 离开和建立房间要多少毫秒，真客户端大约一两秒
    pub room_ms: u64,
    /// 模拟旧版仅接受 `isCustom: true` + 小号 mutator(1/2/4) 的服务器，用来测自动降级兼容
    pub legacy_custom: bool,
}

impl Default for Script {
    fn default() -> Self {
        Self {
            speed: 1.0,
            dodges: 1,
            rebounds: 1,
            social: true,
            real_art: true,
            busy: false,
            native: true,
            backdrop: 412000,
            broken: "",
            no_bans: false,
            room_ms: 0,
            legacy_custom: false,
        }
    }
}

/// 要推送给订阅者的一条事件。
pub struct Push(pub String, pub &'static str, pub Value);

pub struct World {
    pub script: Script,
    pub res: HashMap<String, Value>,
    pub out: Vec<Push>,
    pub ux_alive: bool,
    pub ux_visible: bool,
    ux_change: Option<(Instant, bool)>,
    /// 每次收到关闭官方界面时所处的阶段
    pub kills: Vec<&'static str>,
    phase: &'static str,
    until: Option<Instant>,
    queue_since: Instant,
    match_at: Option<Instant>,
    last_second: Instant,
    ready: Option<Ready>,
    cs: Option<Draft>,
    champs: Vec<i64>,
    joins: Vec<(Instant, i64)>,
    replies: Vec<(Instant, String, String)>,
    pages: Vec<Value>,
    games: Vec<Value>,
    lp: i64,
    serial: i64,
    penalty_until: Option<Instant>,
    social_at: Option<Instant>,
    /// 本次选人已经补推的事件数
    hummed: u32,
    shelf: Shelf,
}

struct Ready {
    ends: Instant,
    others_at: Instant,
    mine: &'static str,
}

#[derive(Clone)]
struct Member {
    summoner: i64,
    name: String,
    tag: String,
    position: &'static str,
    champion: i64,
    intent: i64,
    spells: [i64; 2],
    skin: i64,
}

struct Act {
    id: i64,
    cell: i64,
    kind: &'static str,
    champion: i64,
    done: bool,
}

struct Draft {
    custom: bool,
    /// 大乱斗：发给自己的卡片和备战席
    aram: Option<Aram>,
    since: Instant,
    members: Vec<Member>,
    local: i64,
    groups: Vec<Vec<Act>>,
    /// 0 预选，1.. 对应 groups，之后是调整与开始
    stage: usize,
    ends: Instant,
    total: f64,
    bot_moves: Vec<(Instant, i64, i64, bool)>,
    revealed: bool,
    swaps: BTreeMap<i64, (&'static str, Instant)>,
    offers: Vec<(Instant, i64)>,
    said: usize,
    counter: i64,
    /// 本局会被人秒退的时刻
    dodge_at: Option<Instant>,
    /// 选人末尾已经要求过官方界面露面
    called: bool,
    /// 测试用：冻结计时
    frozen: bool,
}

struct Aram {
    cards: Vec<i64>,
    bench: Vec<i64>,
    /// 推送比会话晚很多，真机录到约 12 秒
    push_at: Option<Instant>,
}

const BANNABLE: &str = "/lol-champ-select/v1/bannable-champion-ids";
const CARDS: &str = "/lol-lobby-team-builder/champ-select/v1/subset-champion-list";
const ROOM: &str = "champ-select-room@champ-select.hn10.pvp.net";
const PARTY_ROOM: &str = "party-room@party.hn10.pvp.net";
const POSTGAME_ROOM: &str = "postgame-room@post-game.hn10.pvp.net";
const CHATTER: [(i64, &str); 4] =
    [(0, "大家好，我打野"), (3, "中单可以给我吗"), (1, "三楼先选吧，我看你战绩不错"), (4, "稳住能赢")];

fn epoch_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

type Reply = (u16, Value);
const NO_CONTENT: Reply = (204, Value::Null);
fn fail(status: u16, message: &str) -> Reply {
    (status, json!({ "errorCode": "RPC_ERROR", "httpStatus": status, "message": message }))
}

impl World {
    pub fn new(script: Script) -> Self {
        let now = Instant::now();
        let mut world = Self {
            res: data::statics().into_iter().chain(data::asset_lists()).map(|(k, v)| (k.to_string(), v)).collect(),
            out: Vec::new(),
            ux_alive: true,
            ux_visible: true,
            ux_change: None,
            kills: vec![],
            phase: "None",
            until: None,
            queue_since: now,
            match_at: None,
            last_second: now,
            ready: None,
            cs: None,
            champs: data::champions().iter().filter_map(|c| c["id"].as_i64()).collect(),
            joins: vec![],
            replies: vec![],
            pages: data::pages(),
            games: data::games(epoch_ms() as i64),
            lp: 58,
            serial: 100,
            penalty_until: None,
            social_at: None,
            hummed: 0,
            shelf: Shelf::new(epoch_ms()),
            script,
        };
        world.social_at = world.script.social.then(|| now + world.secs(14.0));
        let me = data::friend_summoner(ME).expect("自己一定存在");
        world.res.insert("/lol-gameflow/v1/gameflow-phase".into(), json!("None"));
        world.res.insert("/lol-summoner/v1/current-summoner".into(), me);
        world.res.insert(
            "/lol-summoner/v1/current-summoner/summoner-profile".into(),
            json!({ "backgroundSkinId": world.script.backdrop, "backgroundSkinAugments": "" }),
        );
        world.res.insert("/lol-chat/v1/me".into(), json!({ "id": format!("{ME}@hn10.pvp.net"), "pid": format!("{ME}@hn10.pvp.net"), "summonerId": ME, "gameName": "渡口听雨", "availability": "chat", "statusMessage": "" }));
        world.res.insert("/lol-chat/v1/friends".into(), Value::Array(data::friends()));
        world.res.insert("/lol-chat/v1/friend-groups".into(), Value::Array(data::friend_groups()));
        world.res.insert("/lol-chat/v1/conversations".into(), json!([]));
        world.res.insert("/lol-lobby/v2/received-invitations".into(), json!([]));
        world.res.insert("/lol-voice/v1/sessions".into(), json!([]));
        world.res.insert("/lol-voice/v1/settings".into(), json!({ "isMuted": false, "isTransmitMuted": false }));
        world.res.insert("/lol-ranked/v1/current-ranked-stats".into(), data::ranked(world.lp));
        world.res.insert(
            "/lol-perks/v1/inventory".into(),
            json!({ "canAddCustomPage": true, "ownedPageCount": 5, "customPageCount": 3 }),
        );
        world.res.insert(
            "/lol-loadouts/v4/loadouts/scope/account".into(),
            json!([{
                "id": "tft-account-loadout-1",
                "name": "TFT_ACCOUNT_LOADOUT",
                "scope": "ACCOUNT",
                "loadout": {
                    "COMPANION_SLOT": { "itemId": 30002, "inventoryType": "COMPANION", "contentId": "tft-comp-2" },
                    "TFT_MAP_SKIN_SLOT": { "itemId": 1001, "inventoryType": "TFT_MAP_SKIN", "contentId": "tft-map-1" },
                    "TFT_DAMAGE_SKIN_SLOT": { "itemId": 2001, "inventoryType": "TFT_DAMAGE_SKIN", "contentId": "tft-boom-1" },
                    "EMOTE_WHEEL_TOP": { "itemId": 888, "inventoryType": "EMOTE" }
                }
            }]),
        );
        world.res.insert("/lol-cosmetics/v1/selection/companion".into(), json!({ "itemId": 30002, "contentId": "tft-comp-2" }));
        world.res.insert("/lol-cosmetics/v1/selection/tft-map-skin".into(), json!({ "itemId": 1001, "contentId": "tft-map-1" }));
        world
            .res
            .insert("/lol-cosmetics/v1/selection/tft-damage-skin".into(), json!({ "itemId": 2001, "contentId": "tft-boom-1" }));
        world.sync_pages();
        world.sync_history();
        world.out.clear();
        world
    }

    fn secs(&self, s: f64) -> Duration {
        Duration::from_secs_f64(s / self.script.speed)
    }

    fn set(&mut self, uri: &str, value: Value) {
        let kind = if self.res.contains_key(uri) { "Update" } else { "Create" };
        self.res.insert(uri.into(), value.clone());
        self.out.push(Push(uri.into(), kind, value));
    }

    fn del(&mut self, uri: &str) {
        if self.res.remove(uri).is_some() {
            self.out.push(Push(uri.into(), "Delete", Value::Null));
        }
    }

    fn set_phase(&mut self, phase: &'static str) {
        if self.phase != phase {
            self.phase = phase;
            if matches!(phase, "ReadyCheck" | "ChampSelect" | "WaitingForStats") {
                self.pop_ux();
            }
            self.set("/lol-gameflow/v1/gameflow-phase", json!(phase));
        }
    }

    /// 后台自己要求官方界面露面。真机上是这样发生的，见 docs/feasibility.md。
    fn pop_ux(&mut self) {
        if !self.script.native {
            return;
        }
        self.out.push(Push("/riotclient/ux-state/request".into(), "Update", json!({ "state": "ShowMain" })));
        if self.ux_alive {
            self.ux_visible = true;
        } else {
            self.ux_change = Some((Instant::now() + self.secs(1.0), true));
        }
    }

    pub fn phase(&self) -> &'static str {
        self.phase
    }

    fn sync_pages(&mut self) {
        self.set("/lol-perks/v1/pages", Value::Array(self.pages.clone()));
    }

    fn sync_history(&mut self) {
        // 列表接口只带自己的数据，和真实后台一致。
        let brief: Vec<Value> = self
            .games
            .iter()
            .map(|g| {
                let mut g = g.clone();
                g["participants"] = json!([g["participants"][0]]);
                g["participantIdentities"] = json!([g["participantIdentities"][0]]);
                g
            })
            .collect();
        self.res.insert(
            "/lol-match-history/v1/products/lol/current-summoner/matches".into(),
            json!({ "games": { "gameCount": brief.len(), "games": brief } }),
        );
    }

    // ------------------------------------------------------------ 定时推进

    pub fn tick(&mut self, now: Instant) {
        if let Some((_, alive)) = self.ux_change.take_if(|(at, _)| now >= *at) {
            self.ux_alive = alive;
            self.ux_visible = alive;
            if !alive && self.script.rebounds > 0 {
                self.script.rebounds -= 1;
                self.ux_change = Some((now + self.secs(4.0), true));
            }
        }
        if self.social_at.take_if(|at| now >= *at).is_some() {
            self.say("2001@hn10.pvp.net", 2001, "来双排吗？我刚打完定级");
            self.invite();
        }
        while let Some(i) = self.joins.iter().position(|(at, _)| now >= *at) {
            let (_, id) = self.joins.remove(i);
            self.join(id);
        }
        while let Some(i) = self.replies.iter().position(|(at, ..)| now >= *at) {
            let (_, room, text) = self.replies.remove(i);
            let from = room.split('@').next().and_then(|s| s.parse().ok()).unwrap_or(2001);
            self.say(&room, from, &text);
        }
        let second = now.duration_since(self.last_second) >= self.secs(1.0);
        if second {
            self.last_second = now;
        }
        match self.phase {
            "Matchmaking" => {
                if second {
                    self.sync_search(now);
                }
                if self.match_at.is_some_and(|at| now >= at) {
                    self.begin_ready(now);
                }
            }
            "ReadyCheck" => self.tick_ready(now, second),
            "ChampSelect" => {
                self.tick_draft(now);
                if self.script.busy {
                    self.hum(now);
                }
            }
            "GameStart" if self.due(now) => {
                self.set_phase("InProgress");
                self.until = Some(now + self.secs(15.0));
            }
            "InProgress" if self.due(now) => {
                self.set_phase("WaitingForStats");
                self.until = Some(now + self.secs(1.5));
            }
            "WaitingForStats" if self.due(now) => {
                self.set("/lol-pre-end-of-game/v1/currentSequenceEvent", json!({ "name": "honor-vote", "priority": 0 }));
                self.sync_honor_ballot(9_000_000 + self.serial + 1);
                self.set_phase("PreEndOfGame");
                self.until = Some(now + self.secs(12.0));
            }
            "PreEndOfGame" if self.due(now) => self.finish_game(),
            _ => {}
        }
    }

    fn due(&self, now: Instant) -> bool {
        self.until.is_some_and(|t| now >= t)
    }

    fn sync_search(&mut self, now: Instant) {
        let waited = now.duration_since(self.queue_since).as_secs_f64() * self.script.speed;
        self.set("/lol-matchmaking/v1/search", json!({
            "searchState": "Searching", "isCurrentlyInQueue": true, "estimatedQueueTime": 94.0, "timeInQueue": waited.floor(),
            "queueId": self.queue(), "errors": [], "lowPriorityData": { "penalizedSummonerIds": [], "penaltyTime": 0.0, "penaltyTimeRemaining": 0.0, "reason": "" },
            "dodgeData": { "dodgerId": 0, "state": "Invalid" }, "readyCheck": null
        }));
    }

    fn queue(&self) -> i64 {
        self.res.get("/lol-lobby/v2/lobby").and_then(|l| l["gameConfig"]["queueId"].as_i64()).unwrap_or(420)
    }

    fn begin_search(&mut self, now: Instant, keep_time: bool) {
        if !keep_time {
            self.queue_since = now;
        }
        self.match_at = Some(now + self.secs(8.0));
        self.set_phase("Matchmaking");
        self.sync_search(now);
    }

    fn stop_search(&mut self) {
        self.match_at = None;
        self.del("/lol-matchmaking/v1/search");
        self.set_phase("Lobby");
    }

    fn begin_ready(&mut self, now: Instant) {
        self.match_at = None;
        self.ready = Some(Ready { ends: now + self.secs(12.0), others_at: now + self.secs(4.0), mine: "None" });
        self.sync_ready(now, "InProgress");
        self.set_phase("ReadyCheck");
    }

    fn sync_ready(&mut self, now: Instant, state: &str) {
        let Some(r) = &self.ready else { return };
        let passed = 12.0 - r.ends.saturating_duration_since(now).as_secs_f64() * self.script.speed;
        let body = json!({ "state": state, "playerResponse": r.mine, "timer": passed.max(0.0).floor(), "dodgeWarning": "None", "declinerIds": [], "suppressUx": false });
        self.set("/lol-matchmaking/v1/ready-check", body);
    }

    fn tick_ready(&mut self, now: Instant, second: bool) {
        let Some(r) = &self.ready else { return };
        if r.mine == "Accepted" && now >= r.others_at {
            self.sync_ready(now, "EveryoneReady");
            self.ready = None;
            self.del("/lol-matchmaking/v1/ready-check");
            self.del("/lol-matchmaking/v1/search");
            let tft = self.res.get("/lol-lobby/v2/lobby").is_some_and(|l| l["gameConfig"]["gameMode"] == "TFT");
            if tft {
                self.set_phase("GameStart");
                self.until = Some(now + self.secs(1.5));
            } else {
                self.begin_draft(now, false);
            }
        } else if r.mine == "Declined" || now >= r.ends {
            self.ready = None;
            self.del("/lol-matchmaking/v1/ready-check");
            self.punish(now, "QUEUE_DODGER", 60.0);
        } else if second {
            self.sync_ready(now, "InProgress");
        }
    }

    fn punish(&mut self, now: Instant, kind: &str, seconds: f64) {
        self.match_at = None;
        self.penalty_until = Some(now + self.secs(seconds));
        self.set("/lol-matchmaking/v1/search", json!({
            "searchState": "Error", "isCurrentlyInQueue": false, "estimatedQueueTime": 0.0, "timeInQueue": 0.0, "queueId": self.queue(),
            "errors": [{ "id": 1, "errorType": kind, "message": "", "penalizedSummonerId": ME, "penaltyTimeRemaining": seconds }],
            "lowPriorityData": { "penalizedSummonerIds": [], "penaltyTime": 0.0, "penaltyTimeRemaining": 0.0, "reason": "" }
        }));
        self.set_phase("Lobby");
    }

    // ------------------------------------------------------------ 选人

    fn begin_draft(&mut self, now: Instant, custom: bool) {
        let mut names: Vec<(i64, String, String)> =
            data::ALLIES.iter().enumerate().map(|(i, a)| (3001 + i as i64, a.0.into(), a.1.into())).collect();
        names.insert(2, (ME, "渡口听雨".into(), "60606".into()));
        let aram = self.is_aram();
        let members = (0..10usize)
            .map(|i| {
                let ally = i < 5;
                let (summoner, name, tag) = if ally { names[i].clone() } else { (0, String::new(), String::new()) };
                // 排位里自己拿到上单，其余补位
                let position = if ally && !aram && !custom { ["jungle", "utility", "top", "middle", "bottom"][i] } else { "" };
                Member {
                    summoner,
                    name,
                    tag,
                    position,
                    champion: 0,
                    intent: 0,
                    skin: 0,
                    spells: match position {
                        "jungle" => [4, 11],
                        "utility" => [4, 3],
                        "top" => [4, 12],
                        "middle" => [4, 14],
                        "bottom" => [4, 7],
                        _ if ally => [4, 32],
                        _ => [0, 0],
                    },
                }
            })
            .collect();
        let act = |id, cell, kind| Act { id, cell, kind, champion: 0, done: false };
        let mut groups = vec![(0..10).map(|c| act(c, c, "ban")).collect::<Vec<_>>(), vec![act(100, -1, "ten_bans_reveal")]];
        for (n, cells) in [&[0][..], &[5, 6], &[1, 2], &[7, 8], &[3, 4], &[9]].iter().enumerate() {
            groups.push(cells.iter().map(|&c| act(20 + n as i64 * 5 + c % 5, c, "pick")).collect());
        }
        if aram {
            groups = vec![(0..5).map(|c| act(1 + c, c, "pick")).collect()];
        }
        let hand = |world: &Self| -> Vec<i64> {
            (0..3)
                .map(|i| {
                    world.champs[data::dice(world.serial + 1, 40 + i, 0..world.champs.len() as i64 / 3) as usize * 3 + i as usize]
                })
                .collect()
        };
        let aram = aram.then(|| Aram { cards: hand(self), bench: vec![], push_at: Some(now + self.secs(12.0)) });
        let dodge = !custom && aram.is_none() && self.script.dodges > 0;
        if dodge {
            self.script.dodges -= 1;
        }
        self.hummed = 0;
        if let Some(a) = &aram {
            self.res.insert(CARDS.into(), json!(a.cards));
        }
        let first = if aram.is_some() { 1 } else { 0 };
        self.cs = Some(Draft {
            custom,
            aram,
            since: now,
            members,
            local: 2,
            groups,
            stage: first,
            ends: now + self.secs(15.0),
            total: 15.0,
            bot_moves: vec![],
            revealed: false,
            swaps: BTreeMap::new(),
            offers: if dodge || first == 1 { vec![] } else { vec![(now + self.secs(9.0), 203)] },
            said: 0,
            counter: 0,
            dodge_at: dodge.then(|| now + self.secs(22.0)),
            called: false,
            frozen: false,
        });
        self.serial += 1;
        let all = self.champs.clone();
        let owned: Vec<i64> = all.iter().copied().filter(|c| data::dice(*c, 77, 0..100) < 86).collect();
        self.set("/lol-champ-select/v1/pickable-champion-ids", json!(owned));
        // 真机记录：在禁用动作上点下第一个英雄之前，清单里只有一个 -1（空禁）
        self.set(BANNABLE, json!([-1]));
        self.set("/lol-champ-select/v1/skin-carousel-skins", json!([]));
        self.res.insert(format!("/lol-chat/v1/conversations/{ROOM}/messages"), json!([]));
        self.upsert_conversation(
            json!({ "id": ROOM, "type": "championSelect", "name": "", "gameName": "", "unreadMessageCount": 0 }),
        );
        if first == 1 {
            for (i, cell) in [0, 1, 3, 4].into_iter().enumerate() {
                self.plan_bot(now + self.secs(3.0 + i as f64 * 2.0), cell, self.bot_choice(cell, 0), true);
            }
        }
        // 队友各自亮出意向
        for cell in [0, 1, 3, 4].into_iter().filter(|_| first == 0) {
            let at = now + self.secs(1.5 + cell as f64 * 1.3);
            self.plan_bot(at, cell, self.bot_choice(cell, 0), false);
        }
        self.sync_draft(now);
        self.set_phase("ChampSelect");
    }

    /// 大乱斗和海克斯大乱斗同一套选人方式。
    fn is_aram(&self) -> bool {
        self.res.get("/lol-lobby/v2/lobby").is_some_and(|l| l["gameConfig"]["mapId"] == 12)
    }

    fn plan_bot(&mut self, at: Instant, cell: i64, champion: i64, lock: bool) {
        if let Some(d) = &mut self.cs {
            d.bot_moves.push((at, cell, champion, lock));
        }
    }

    /// 机器人想选的英雄：按位置挑合适的类型，跳过已被占用的。
    fn bot_choice(&self, cell: i64, salt: i64) -> i64 {
        let pool: &[i64] = match cell % 5 {
            0 => &[64, 254, 104, 234, 5],
            1 => &[412, 117, 111, 555, 497],
            2 => &[266, 86, 122, 164, 58],
            3 => &[103, 157, 238, 517, 61],
            _ => &[222, 81, 145, 202, 51],
        };
        let used = self.used();
        let start = data::dice(self.serial * 31 + cell, salt, 0..pool.len() as i64) as usize;
        (0..pool.len())
            .map(|i| pool[(start + i) % pool.len()])
            .chain(self.champs.iter().copied())
            .find(|c| !used.contains(c))
            .unwrap_or(1)
    }

    fn used(&self) -> Vec<i64> {
        let Some(d) = &self.cs else { return vec![] };
        d.groups.iter().flatten().filter(|a| a.done && a.champion > 0).map(|a| a.champion).collect()
    }

    fn enter_stage(&mut self, now: Instant, stage: usize) {
        let speed = self.script.speed;
        let Some(d) = &mut self.cs else { return };
        d.stage = stage;
        let groups = d.groups.len();
        let aram = d.aram.is_some();
        d.total = match stage {
            2 if aram => 30.0,
            2 => 4.0,
            s if s <= groups => 30.0,
            s if s == groups + 1 => 25.0,
            _ => 4.0,
        };
        d.ends = now + Duration::from_secs_f64(d.total / speed);
        if stage == 2 {
            d.revealed = true;
        }
        let my_pick =
            !aram && (1..=groups).contains(&stage) && d.groups[stage - 1].iter().any(|a| a.cell == d.local && a.kind == "pick");
        if stage == groups + 1 && !aram {
            d.offers.push((now + Duration::from_secs_f64(5.0 / speed), 103));
        }
        if (1..=groups).contains(&stage) && stage != 2 {
            let local = d.local;
            let cells: Vec<i64> = d.groups[stage - 1].iter().filter(|a| a.cell != local).map(|a| a.cell).collect();
            for (i, cell) in cells.into_iter().enumerate() {
                let choice = if stage == 1 {
                    [157, 238, 555, 84, 11, 141, 350, 105, 67, 498][cell as usize]
                } else {
                    self.bot_choice(cell, 0)
                };
                let base = 2.5 + i as f64 * if stage == 1 { 1.1 } else { 2.5 };
                self.plan_bot(now + self.secs(base), cell, choice, false);
                self.plan_bot(now + self.secs(base + 2.0), cell, choice, true);
            }
        }
        if my_pick {
            // 国服真机反馈：轮到自己选英雄时官方界面又弹出来
            self.pop_ux();
        }
        self.sync_draft(now);
    }

    fn tick_draft(&mut self, now: Instant) {
        let mut changed = false;
        let Some(d) = &mut self.cs else { return };
        // 真机记录：最后调整结束前约 10 秒，后台会再要求官方界面露面
        let last_call =
            d.stage == d.groups.len() + 1 && !d.called && now + Duration::from_secs_f64(10.0 / self.script.speed) >= d.ends;
        d.called |= last_call;
        let cards = d.aram.as_mut().and_then(|a| a.push_at.take_if(|t| now >= *t).map(|_| a.cards.clone()));
        if let Some(cards) = cards {
            self.out.push(Push(CARDS.into(), "Create", json!(cards)));
        }
        if last_call {
            self.pop_ux();
        }
        let Some(d) = &mut self.cs else { return };
        if d.dodge_at.is_some_and(|t| now >= t) {
            self.end_draft();
            self.begin_search(now, true);
            return;
        }
        let speed = self.script.speed;
        let elapsed = move |s: f64| Duration::from_secs_f64(s / speed);
        // 聊天
        if d.said < CHATTER.len() && d.stage >= d.said && now + elapsed(d.total * 0.6) >= d.ends {
            let (cell, text) = CHATTER[d.said];
            d.said += 1;
            let from = d.members[cell as usize].summoner;
            if from != ME {
                self.say(ROOM, from, text);
            }
        }
        let Some(d) = &mut self.cs else { return };
        while let Some(i) = d.offers.iter().position(|(t, _)| now >= *t) {
            let (_, id) = d.offers.remove(i);
            // 换到自己这一格就没有意义了
            if id % 100 != d.local {
                d.swaps.insert(id, ("RECEIVED", now + elapsed(12.0)));
                changed = true;
            }
        }
        let mut accepted = vec![];
        d.swaps.retain(|id, (state, at)| {
            if now < *at {
                return true;
            }
            changed = true;
            if *state == "SENT" {
                accepted.push(*id);
            }
            false
        });
        let mut moves = vec![];
        d.bot_moves.retain(|m| {
            if now >= m.0 {
                moves.push(*m);
                false
            } else {
                true
            }
        });
        for id in accepted {
            self.do_swap(id);
            changed = true;
        }
        moves.sort_by_key(|m| m.0);
        for (_, cell, champion, lock) in moves {
            changed |= self.bot_move(cell, champion, lock);
        }
        if changed {
            self.sync_draft(now);
        }
        let Some(d) = &self.cs else { return };
        let groups = d.groups.len();
        let all_done =
            (1..=groups).contains(&d.stage) && (d.stage != 2 || d.aram.is_some()) && d.groups[d.stage - 1].iter().all(|a| a.done);
        if !d.frozen && (now >= d.ends || all_done) {
            self.next_stage(now);
        }
    }

    /// 真客户端在选人时会不停重推没变化的内容。按 16.22 真机录像的频率模拟：
    /// 第一秒 25 条，之后平均每秒 2.7 条，其中会话和皮肤列表各占约九分之一。
    fn hum(&mut self, now: Instant) {
        let Some(d) = &self.cs else { return };
        let elapsed = now.duration_since(d.since).as_secs_f64();
        let due = if elapsed < 1.0 { elapsed * 25.0 } else { 25.0 + (elapsed - 1.0) * 2.7 };
        while (self.hummed as f64) < due {
            let first = elapsed < 1.0;
            match self.hummed % if first { 4 } else { 9 } {
                0 => self.sync_draft(now),
                1 => {
                    let skins = self.res.get("/lol-champ-select/v1/skin-carousel-skins").cloned().unwrap_or_default();
                    self.set("/lol-champ-select/v1/skin-carousel-skins", skins);
                }
                n => self.set(&format!("/lol-champ-select/v1/summoners/{n}"), json!({ "slotId": n, "statMessageKey": "" })),
            }
            self.hummed += 1;
        }
    }

    fn next_stage(&mut self, now: Instant) {
        let Some(d) = &mut self.cs else { return };
        let (stage, groups, local) = (d.stage, d.groups.len(), d.local);
        if (1..=groups).contains(&stage) {
            // 时间到：悬停的自动锁定；选择环节什么都没选就算退出
            let mut missed = false;
            let first_card = d.aram.as_ref().map(|a| a.cards[0]);
            for a in &mut d.groups[stage - 1] {
                if !a.done {
                    // 没选时真后台怎么处理没有查到，这里假定替你拿第一张
                    if let Some(card) = first_card.filter(|_| a.champion == 0) {
                        a.champion = card;
                    }
                    missed |= a.kind == "pick" && a.cell == local && a.champion == 0;
                    a.done = true;
                    if a.kind == "ban" && a.champion == 0 {
                        a.champion = -1;
                    }
                    if a.kind == "pick" {
                        d.members[a.cell as usize].champion = a.champion;
                    }
                }
            }
            if missed {
                self.end_draft();
                self.punish(now, "QUEUE_DODGER", 300.0);
                return;
            }
            self.settle_bench();
            self.sync_skins();
        }
        if stage == groups + 2 {
            self.end_draft();
            self.set_phase("GameStart");
            self.until = Some(now + self.secs(2.0));
        } else {
            self.enter_stage(now, stage + 1);
        }
    }

    /// 选定之后，没选的卡片进备战席。
    fn settle_bench(&mut self) {
        let Some(d) = &mut self.cs else { return };
        let mine = d.members[d.local as usize].champion;
        if let Some(a) = &mut d.aram
            && mine > 0
            && !a.cards.is_empty()
            && a.push_at.is_some() | self.res.contains_key(CARDS)
        {
            let rest: Vec<i64> = a.cards.iter().copied().filter(|&c| c != mine && !a.bench.contains(&c)).collect();
            a.bench.extend(rest);
            self.res.remove(CARDS);
            a.push_at = None;
        }
    }

    fn swap_bench(&mut self, now: Instant, champion: i64) -> Reply {
        let Some(d) = &mut self.cs else { return fail(404, "NO_SESSION") };
        let choosing = d.stage == 1;
        let mine = d.members[d.local as usize].champion;
        let Some(a) = &mut d.aram else { return fail(500, "BENCH_DISABLED") };
        let Some(slot) = a.bench.iter().position(|&c| c == champion) else { return fail(500, "CHAMPION_NOT_ON_BENCH") };
        if mine <= 0 || (choosing && !a.cards.contains(&champion)) {
            return fail(500, "CHAMPION_NOT_AVAILABLE");
        }
        a.bench[slot] = mine;
        d.members[d.local as usize].champion = champion;
        self.sync_skins();
        self.sync_draft(now);
        NO_CONTENT
    }

    fn bot_move(&mut self, cell: i64, champion: i64, lock: bool) -> bool {
        let used = self.used();
        let Some(d) = &mut self.cs else { return false };
        if cell == d.local {
            return false;
        }
        if d.stage == 0 {
            d.members[cell as usize].intent = champion;
            return true;
        }
        let Some(a) = d.groups.get_mut(d.stage - 1).and_then(|g| g.iter_mut().find(|a| a.cell == cell && !a.done)) else {
            return false;
        };
        let pick = a.kind == "pick";
        let choice = if pick && used.contains(&champion) { self.bot_choice(cell, 5) } else { champion };
        let Some(d) = &mut self.cs else { return false };
        let a = d.groups[d.stage - 1].iter_mut().find(|a| a.cell == cell).expect("刚才找到过");
        a.champion = choice;
        a.done = lock;
        if pick && lock {
            d.members[cell as usize].champion = choice;
            // 队友没选的卡片也进备战席
            if let Some(a) = &mut d.aram {
                let spare = self
                    .champs
                    .iter()
                    .copied()
                    .skip(cell as usize * 7 + 3)
                    .find(|c| !used.contains(c) && !a.bench.contains(c) && !a.cards.contains(c));
                a.bench.extend(spare.filter(|&c| c != choice));
            }
        }
        true
    }

    fn end_draft(&mut self) {
        self.cs = None;
        self.res.remove(CARDS);
        for u in ["session", "pickable-champion-ids", "bannable-champion-ids", "skin-carousel-skins"] {
            self.del(&format!("/lol-champ-select/v1/{u}"));
        }
        let list = self.res.get("/lol-chat/v1/conversations").cloned().unwrap_or_default();
        let rest: Vec<Value> = list.as_array().into_iter().flatten().filter(|c| c["id"] != ROOM).cloned().collect();
        self.res.insert("/lol-chat/v1/conversations".into(), Value::Array(rest));
        self.out.push(Push(format!("/lol-chat/v1/conversations/{}", ROOM.replace('@', "%40")), "Delete", Value::Null));
    }

    fn do_swap(&mut self, id: i64) {
        let Some(d) = &mut self.cs else { return };
        let (kind, other, mine) = (id / 100, (id % 100) as usize, d.local as usize);
        match kind {
            1 => {
                let (a, b) = (d.members[mine].champion, d.members[other].champion);
                (d.members[mine].champion, d.members[other].champion) = (b, a);
                for act in d.groups.iter_mut().flatten().filter(|a| a.kind == "pick") {
                    if act.cell == mine as i64 {
                        act.champion = b;
                    } else if act.cell == other as i64 {
                        act.champion = a;
                    }
                }
                self.sync_skins();
            }
            2 => {
                d.members.swap(mine, other);
                d.local = other as i64;
            }
            _ => {
                let (a, b) = (d.members[mine].position, d.members[other].position);
                (d.members[mine].position, d.members[other].position) = (b, a);
            }
        }
    }

    fn contracts(&self, kind: i64) -> Vec<Value> {
        let Some(d) = &self.cs else { return vec![] };
        let picked = |c: i64| d.members[c as usize].champion > 0;
        (0..5)
            .filter(|&c| c != d.local)
            .map(|c| {
                let id = kind * 100 + c;
                let ok = match kind {
                    1 => picked(c) && picked(d.local),
                    2 => d.stage <= 2 && !d.custom && d.aram.is_none(),
                    _ => d.stage <= 1 && !d.custom && d.aram.is_none(),
                };
                let state = d.swaps.get(&id).map_or(if ok { "AVAILABLE" } else { "INVALID" }, |s| s.0);
                json!({ "id": id, "cellId": c, "state": state })
            })
            .collect()
    }

    fn sync_draft(&mut self, now: Instant) {
        let (trades, order, positions) = (self.contracts(1), self.contracts(2), self.contracts(3));
        let speed = self.script.speed;
        let queue = self.queue();
        let serial = self.serial;
        let Some(d) = &mut self.cs else { return };
        d.counter += 1;
        let groups = d.groups.len();
        let phase = match d.stage {
            0 => "PLANNING",
            s if s <= groups => "BAN_PICK",
            s if s == groups + 1 => "FINALIZATION",
            _ => "GAME_STARTING",
        };
        let hidden = |a: &Act| a.cell >= 5 && !d.revealed && a.kind == "ban";
        let actions: Vec<Value> = d
            .groups
            .iter()
            .enumerate()
            .map(|(g, acts)| {
                acts.iter()
                    .map(|a| {
                        json!({
                            "id": a.id, "actorCellId": a.cell, "type": a.kind, "completed": a.done, "isAllyAction": (0..5).contains(&a.cell),
                            "championId": if hidden(a) || (a.cell >= 5 && a.kind == "pick" && !a.done) { 0 } else { a.champion },
                            "isInProgress": g + 1 == d.stage && !a.done, "pickTurn": g
                        })
                    })
                    .collect()
            })
            .collect();
        let member = |i: usize| {
            let m = &d.members[i];
            json!({
                "cellId": i, "assignedPosition": m.position, "championId": m.champion, "championPickIntent": m.intent, "gameName": m.name,
                "tagLine": m.tag, "summonerId": m.summoner, "puuid": "", "selectedSkinId": m.skin, "spell1Id": m.spells[0], "spell2Id": m.spells[1],
                "team": if i < 5 { 1 } else { 2 }, "nameVisibilityType": if i < 5 { "VISIBLE" } else { "HIDDEN" }, "playerAlias": null,
                "isAutofilled": i == 4 && !d.custom && d.aram.is_none(), "wardSkinId": -1
            })
        };
        let aram = d.aram.as_ref();
        let bench: Vec<Value> =
            aram.iter().flat_map(|a| &a.bench).map(|c| json!({ "championId": c, "isPriority": false })).collect();
        let bans = |ally: bool| -> Vec<i64> {
            d.groups[0]
                .iter()
                .filter(|a| a.done && a.kind == "ban" && (a.cell < 5) == ally && !hidden(a) && a.champion != 0)
                .map(|a| a.champion)
                .collect()
        };
        // 倒计时以真实毫秒给出，界面看到的就是真实剩余时间
        let left = d.ends.saturating_duration_since(now).as_secs_f64() * 1000.0;
        let session = json!({
            "id": format!("mock-{serial}"), "gameId": 9_000_000 + serial, "queueId": if d.custom { 0 } else { queue }, "actions": actions,
            "bans": { "myTeamBans": bans(true), "theirTeamBans": bans(false), "numBans": if aram.is_some() { 0 } else { 10 } },
            "benchEnabled": aram.is_some(), "benchChampions": bench, "allowSubsetChampionPicks": aram.is_some(), "hasSimultaneousPicks": aram.is_some(), "skipChampionSelect": false, "chatDetails": { "multiUserChatId": ROOM, "multiUserChatPassword": null },
            "isCustomGame": d.custom, "isSpectating": false, "localPlayerCellId": d.local, "counter": d.counter,
            "myTeam": (0..5).map(member).collect::<Vec<_>>(), "theirTeam": (5..10).map(member).collect::<Vec<_>>(),
            "trades": trades, "pickOrderSwaps": order, "positionSwaps": positions,
            "timer": { "phase": phase, "adjustedTimeLeftInPhase": left as i64, "internalNowInEpochMs": epoch_ms() as i64,
                       "totalTimeInPhase": (d.total / speed * 1000.0) as i64, "isInfinite": false },
            "allowRerolling": false, "rerollsRemaining": 0, "allowSkinSelection": true
        });
        self.set("/lol-champ-select/v1/session", session);
    }

    fn sync_skins(&mut self) {
        let Some(d) = &self.cs else { return };
        let champion = d.members[d.local as usize].champion;
        if champion <= 0 {
            return;
        }
        let all_chromas = data::chromas();
        let skins: Vec<Value> = data::skins()
            .into_iter()
            .filter(|(id, _)| id / 1000 == champion)
            .take(9)
            .enumerate()
            .map(|(i, (id, name))| {
                let mut children: Vec<Value> = all_chromas
                    .iter()
                    .filter(|(_, _, base)| *base == id)
                    .enumerate()
                    .map(|(ci, (cid, cname, _))| {
                        let mythic = ci == 0;
                        json!({
                            "id": cid, "name": if mythic { format!("{cname} 臻彩") } else { cname.clone() },
                            "shortName": if mythic { format!("{cname} 臻彩") } else { cname.clone() },
                            "unlocked": i < 5 && ci < 3, "disabled": false,
                            "ownership": { "owned": i < 5 && ci < 3 },
                            "colors": if mythic { json!(["#F0C665", "#9B59B6"]) } else { json!(["#57B9E6", "#1D2935"]) },
                            "chromaPreviewPath": format!("/lol-game-data/assets/ASSETS/Chroma/{cid}.png"),
                            "splashPath": if mythic { data::art_path(id, "centered") } else { String::new() },
                            "tilePath": if mythic { data::art_path(id, "tile") } else { String::new() }
                        })
                    })
                    .collect();
                // 保证皮肤 1 至少有一款模拟臻彩与一款炫彩，方便离线验证与测试
                if i == 1 && children.is_empty() {
                    let cid = id + 50;
                    children.push(json!({
                        "id": cid, "name": format!("{name} 臻彩"), "shortName": format!("{name} 臻彩"),
                        "unlocked": false, "disabled": false,
                        "ownership": { "owned": true },
                        "colors": ["#F0C665", "#9B59B6"],
                        "chromaPreviewPath": "",
                        "splashPath": data::art_path(id, "centered"),
                        "tilePath": data::art_path(id, "tile")
                    }));
                }
                json!({
                    "id": id, "championId": champion, "name": name, "isBase": i == 0, "unlocked": i < 5, "disabled": false,
                    "ownership": { "owned": i < 5 },
                    "splashPath": data::art_path(id, "centered"), "tilePath": data::art_path(id, "tile"), "childSkins": children
                })
            })
            .collect();
        if self.res.get("/lol-champ-select/v1/skin-carousel-skins").is_none_or(|s| s[0]["championId"] != champion) {
            self.set("/lol-champ-select/v1/skin-carousel-skins", Value::Array(skins));
            if let Some(d) = &mut self.cs {
                let local = d.local as usize;
                d.members[local].skin = champion * 1000;
            }
        }
    }

    // ------------------------------------------------------------ 结算

    fn sync_honor_ballot(&mut self, game_id: i64) {
        let allies: Vec<Value> = data::ALLIES
            .iter()
            .enumerate()
            .map(|(i, (name, _))| {
                let sid = 3001 + i as i64;
                let champion_id = [64, 103, 222, 412][i % 4];
                json!({
                    "summonerId": sid,
                    "puuid": format!("00000000-0000-4000-8000-{sid:012}"),
                    "summonerName": name,
                    "championId": champion_id,
                    "botPlayer": false
                })
            })
            .collect();
        self.set("/lol-honor-v2/v1/ballot", json!({ "gameId": game_id, "eligibleAllies": allies, "eligiblePlayers": allies }));
    }

    fn finish_game(&mut self) {
        self.del("/lol-pre-end-of-game/v1/currentSequenceEvent");
        self.serial += 1;
        let game_id = 9_000_000 + self.serial;
        let game = self.games[1].clone();
        let players = |team: i64| -> Vec<Value> {
            game["participants"].as_array().into_iter().flatten().zip(game["participantIdentities"].as_array().into_iter().flatten())
                .filter(|(p, _)| p["teamId"] == team)
                .map(|(p, i)| {
                    let s = &p["stats"];
                    let items: Vec<Value> = (0..7).map(|n| s[format!("item{n}")].clone()).collect();
                    let pid = p["participantId"].as_i64().unwrap_or(1);
                    json!({
                        "championId": p["championId"], "riotIdGameName": i["player"]["gameName"], "riotIdTagLine": i["player"]["tagLine"],
                        "puuid": i["player"]["puuid"],
                        "isLocalPlayer": pid == 1, "items": items, "spell1Id": p["spell1Id"], "spell2Id": p["spell2Id"], "level": 310 + pid * 17,
                        "leaver": false, "summonerId": i["player"]["summonerId"],
                        "stats": {
                            "LEVEL": s["champLevel"],
                            "CHAMPIONS_KILLED": s["kills"], "NUM_DEATHS": s["deaths"], "ASSISTS": s["assists"], "GOLD_EARNED": s["goldEarned"],
                            "MINIONS_KILLED": s["totalMinionsKilled"], "NEUTRAL_MINIONS_KILLED": s["neutralMinionsKilled"],
                            "TOTAL_DAMAGE_DEALT_TO_CHAMPIONS": s["totalDamageDealtToChampions"], "TOTAL_DAMAGE_TAKEN": s["totalDamageTaken"], "VISION_SCORE": s["visionScore"]
                        }
                    })
                })
                .collect()
        };
        let win = game["teams"][0]["win"] == "Win";
        let (mine, theirs) = (players(100), players(200));
        let delta = if win { 21 } else { -18 };
        self.lp += delta;
        self.sync_honor_ballot(game_id);
        self.set(
            "/lol-honor-v2/v1/latest-ack-eog-data",
            json!({
                "gameId": game_id,
                "totalHonors": 2,
                "honors": [
                    { "honorCategory": "HEART", "voterRelationship": "PREMADE", "senderPuuid": "00000000-0000-4000-8000-000000003001" },
                    { "honorCategory": "COOL", "voterRelationship": "STRANGER", "senderPuuid": "00000000-0000-4000-8000-000000003002" }
                ]
            }),
        );
        self.upsert_conversation(json!({ "id": POSTGAME_ROOM, "type": "postGame", "unreadMessageCount": 0 }));
        self.set("/lol-end-of-game/v1/eog-stats-block", json!({
            "gameId": game_id, "gameLength": game["gameDuration"], "gameMode": "CLASSIC", "queueType": "RANKED_SOLO_5x5", "ranked": true,
            "gameEndedInEarlySurrender": false, "multiUserChatId": POSTGAME_ROOM, "localPlayer": mine[0],
            "teams": [
                { "teamId": 100, "isPlayerTeam": true, "isWinningTeam": win, "players": mine },
                { "teamId": 200, "isPlayerTeam": false, "isWinningTeam": !win, "players": theirs }
            ]
        }));
        self.set("/lol-ranked/v1/current-ranked-stats", data::ranked(self.lp));
        self.set(
            "/lol-ranked/v1/current-lp-change-notification",
            json!({
                "gameId": game_id, "queueType": "RANKED_SOLO_5x5", "tier": "EMERALD", "division": "II",
                "leaguePoints": self.lp, "leaguePointsDelta": delta
            }),
        );
        self.set_phase("EndOfGame");
        self.until = None;
    }

    // ------------------------------------------------------------ 聊天与大厅

    fn say(&mut self, room: &str, from: i64, text: &str) {
        self.serial += 1;
        let id = format!("m{}", self.serial);
        let is_room = matches!(room, ROOM | PARTY_ROOM | POSTGAME_ROOM);
        let message = json!({
            "id": id, "body": text, "fromId": format!("{from}@hn10.pvp.net"), "fromPid": "", "fromSummonerId": from,
            "type": if is_room { "groupchat" } else { "chat" }, "timestamp": "", "isHistorical": false
        });
        let key = format!("/lol-chat/v1/conversations/{room}/messages");
        self.res.entry(key).or_insert_with(|| json!([])).as_array_mut().expect("一直是数组").push(message.clone());
        if !is_room {
            self.upsert_conversation(json!({ "id": room, "type": "chat", "unreadMessageCount": 1, "lastMessage": message }));
        }
        self.out.push(Push(format!("/lol-chat/v1/conversations/{}/messages/{id}", room.replace('@', "%40")), "Create", message));
    }

    fn upsert_conversation(&mut self, value: Value) {
        let list = self.res.entry("/lol-chat/v1/conversations".into()).or_insert_with(|| json!([]));
        let list = list.as_array_mut().expect("一直是数组");
        let uri = format!("/lol-chat/v1/conversations/{}", value["id"].as_str().unwrap_or_default().replace('@', "%40"));
        match list.iter_mut().find(|c| c["id"] == value["id"]) {
            Some(slot) => *slot = value.clone(),
            None => list.push(value.clone()),
        }
        self.out.push(Push(uri, "Update", value));
    }

    fn member(id: i64, leader: bool) -> Value {
        let s = data::friend_summoner(id).unwrap_or_default();
        json!({
            "summonerId": id, "puuid": s["puuid"], "summonerName": "", "summonerInternalName": "", "summonerLevel": s["summonerLevel"], "summonerIconId": s["profileIconId"],
            "isLeader": leader, "isBot": false, "ready": true, "firstPositionPreference": if id == ME { "TOP" } else { "JUNGLE" }, "secondPositionPreference": if id == ME { "MIDDLE" } else { "FILL" },
            "allowedInviteOthers": true, "allowedKickOthers": leader, "allowedStartActivity": leader
        })
    }

    fn join(&mut self, id: i64) {
        let Some(mut lobby) = self.res.get("/lol-lobby/v2/lobby").cloned() else { return };
        if let Some(list) = lobby["invitations"].as_array_mut() {
            list.iter_mut().filter(|i| i["toSummonerId"] == id).for_each(|i| i["state"] = json!("Accepted"));
        }
        let max = lobby["gameConfig"]["maxLobbySize"].as_u64().unwrap_or(5) as usize;
        if let Some(members) = lobby["members"].as_array_mut()
            && members.len() < max
            && members.iter().all(|m| m["summonerId"] != id)
        {
            members.push(Self::member(id, false));
        }
        self.set("/lol-lobby/v2/lobby", lobby);
    }

    fn create_lobby(&mut self, body: &Value) -> Reply {
        let has_custom = body["customGameLobby"].is_object();
        let is_legacy_flag = body["isCustom"].as_bool().unwrap_or(false);
        let custom = has_custom || is_legacy_flag;
        let queue = body["queueId"].as_i64();
        if custom {
            let cfg = &body["customGameLobby"]["configuration"];
            let mode = cfg["gameMode"].as_str().unwrap_or("");
            let map = cfg["mapId"].as_i64().unwrap_or(0);
            let mutator = cfg["mutators"]["id"].as_i64().unwrap_or(0);
            let name = body["customGameLobby"]["lobbyName"].as_str().unwrap_or("");
            if name.trim().is_empty() {
                return fail(437, "INVALID_CUSTOM_GAME_NAME");
            }
            if self.script.legacy_custom {
                // 旧版协议仅认 isCustom: true + 小号 mutator(1/2/4)
                if !is_legacy_flag || !(1..=10).contains(&mutator) {
                    return fail(400, "INVALID_LEGACY_CUSTOM_LOBBY");
                }
            } else {
                // 真实 16.x 协议（LolLobbyLobbyChangeGameDto）要求提供合法 queueId
                let Some(qid) = queue else {
                    return fail(400, "Missing required field 'queueId'");
                };
                let valid = match (mode, map, qid) {
                    ("PRACTICETOOL", 11, 3140) => mutator == 1 || mutator == 3140,
                    ("CLASSIC", 11, 3100 | 3110 | 3120 | 3130) => mutator == qid,
                    ("ARAM", 12, 3200 | 3210 | 3220 | 3230) => mutator == qid,
                    _ => false,
                };
                if !valid {
                    return fail(400, "INVALID_CUSTOM_QUEUE_CONFIG");
                }
            }
        }
        let queue = queue.unwrap_or(0);
        let info = self.res["/lol-game-queues/v1/queues"].as_array().into_iter().flatten().find(|q| q["id"] == queue).cloned();
        if !custom && info.as_ref().is_none_or(|q| q["queueAvailability"] != "Available" || q["isVisible"] != true) {
            return fail(400, "QUEUE_NOT_AVAILABLE");
        }
        let info = info.unwrap_or_default();
        let cfg = &body["customGameLobby"]["configuration"];
        let game_mode = if custom { cfg["gameMode"].clone() } else { info["gameMode"].clone() };
        let map_id = if custom { cfg["mapId"].clone() } else { info["mapId"].clone() };
        // 真实 16.x 客户端（TFT Bridge）：跨英雄联盟与云顶之弈或从自定义房间切常规房间时，必须先 DELETE 旧房
        if let Some(prev) = self.res.get("/lol-lobby/v2/lobby") {
            let prev_custom = prev["gameConfig"]["isCustom"] == true;
            let prev_tft = prev["gameConfig"]["gameMode"] == "TFT" || prev["gameConfig"]["mapId"] == 22;
            let next_tft = !custom && (game_mode == "TFT" || map_id == 22);
            if prev_tft != next_tft || (prev_custom && !custom) {
                return fail(400, "CANNOT_CHANGE_QUEUE");
            }
        }
        let me = Self::member(ME, true);
        let lobby = json!({
            "partyId": "party-1", "partyType": "open", "canStartActivity": true, "multiUserChatId": PARTY_ROOM, "invitations": [], "restrictions": null, "warnings": null,
            "localMember": me, "members": [me],
            "gameConfig": {
                "queueId": queue, "gameMode": game_mode, "mapId": map_id, "isCustom": custom,
                "maxLobbySize": if custom { json!(10) } else { info["maximumParticipantListSize"].clone() }, "maxTeamSize": 5,
                "showPositionSelector": info["showPositionSelector"], "customLobbyName": body["customGameLobby"]["lobbyName"],
                "customTeam100": if custom { json!([me]) } else { json!([]) }, "customTeam200": []
            }
        });
        self.upsert_conversation(
            json!({ "id": PARTY_ROOM, "type": if custom { "customGame" } else { "party" }, "unreadMessageCount": 0 }),
        );
        let settings = self.res.get("/lol-voice/v1/settings").cloned().unwrap_or_else(|| json!({}));
        let is_muted = settings["isMuted"].as_bool().unwrap_or(false);
        let is_tx_muted = settings["isTransmitMuted"].as_bool().unwrap_or(false);
        self.set(
            "/lol-voice/v1/sessions",
            json!([{
                "id": "party-voice-1",
                "status": "connected",
                "isMuted": is_muted,
                "isTransmitMuted": is_tx_muted,
                "volume": 100,
                "participants": [{ "summonerId": ME }]
            }]),
        );
        self.set("/lol-lobby/v2/lobby", lobby);
        self.set_phase("Lobby");
        (200, self.res["/lol-lobby/v2/lobby"].clone())
    }

    // ------------------------------------------------------------ 写请求

    pub fn handle(&mut self, method: &str, path: &str, body: &Value) -> Reply {
        if let Some((reply, changed)) = self.shelf.write(method, path, body) {
            changed.into_iter().for_each(|u| self.push_shelf(u));
            return reply;
        }
        let now = Instant::now();
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        match (method, &parts[..]) {
            ("POST", ["riotclient", "kill-ux"]) => {
                self.kills.push(self.phase);
                self.ux_change = Some((now + self.secs(0.6), false));
                // 真机记录：选人末尾关掉官方界面会被当成秒退
                let late = self.cs.as_ref().is_some_and(|d| d.stage > d.groups.len());
                if late || self.phase == "GameStart" {
                    self.end_draft();
                    self.punish(now, "QUEUE_DODGER", 300.0);
                }
                NO_CONTENT
            }
            ("POST", ["riotclient", "ux-minimize"]) => {
                self.ux_visible = false;
                NO_CONTENT
            }
            ("POST", ["riotclient", "ux-show"]) => {
                if self.ux_alive {
                    self.ux_visible = true;
                } else {
                    self.ux_change = Some((now + self.secs(1.0), true));
                }
                NO_CONTENT
            }
            ("POST", ["riotclient", "launch-ux"]) => {
                self.script.rebounds = 0;
                self.ux_change = Some((now + self.secs(1.0), true));
                NO_CONTENT
            }
            ("POST", ["process-control", "v1", "process", "quit"]) => {
                self.ux_alive = false;
                self.ux_visible = false;
                NO_CONTENT
            }
            ("POST", ["lol-lobby", "v2", "lobby"]) => {
                if matches!(self.phase, "WaitingForStats" | "PreEndOfGame" | "EndOfGame") {
                    return fail(500, "Gameflow prevented a lobby.");
                }
                self.create_lobby(body)
            }
            ("DELETE", ["lol-lobby", "v2", "lobby"]) => {
                // 真实 LCU 在结算/等待结算/点赞阶段调用 DELETE /lol-lobby/v2/lobby 会被拒绝（404/409）
                if matches!(self.phase, "WaitingForStats" | "PreEndOfGame" | "EndOfGame") {
                    return fail(404, "LOBBY_NOT_FOUND");
                }
                self.match_at = None;
                self.del("/lol-lobby/v2/lobby");
                self.del("/lol-matchmaking/v1/search");
                self.set("/lol-voice/v1/sessions", json!([]));
                self.set_phase("None");
                NO_CONTENT
            }
            ("POST", ["lol-lobby", "v2", "play-again"]) => {
                // 自定义 / 训练模式结束后真实 LCU 不允许 play-again
                let is_custom = self.res.get("/lol-lobby/v2/lobby").is_some_and(|l| l["gameConfig"]["isCustom"] == true);
                if is_custom {
                    return fail(400, "CANNOT_PLAY_AGAIN");
                }
                self.del("/lol-end-of-game/v1/eog-stats-block");
                self.set_phase("Lobby");
                NO_CONTENT
            }
            ("POST", ["lol-lobby", "v2", "play-again-decline"]) => {
                self.del("/lol-end-of-game/v1/eog-stats-block");
                self.del("/lol-lobby/v2/lobby");
                self.set_phase("None");
                NO_CONTENT
            }
            ("POST", ["lol-end-of-game", "v1", "state", "dismiss-stats"]) => {
                if !matches!(self.phase, "WaitingForStats" | "PreEndOfGame" | "EndOfGame") {
                    return fail(400, "NOT_IN_END_OF_GAME");
                }
                self.until = None;
                self.del("/lol-end-of-game/v1/eog-stats-block");
                self.del("/lol-pre-end-of-game/v1/currentSequenceEvent");
                self.del("/lol-lobby/v2/lobby");
                self.set_phase("None");
                NO_CONTENT
            }
            ("POST", ["lol-pre-end-of-game", "v1", "skip-pre-end-of-game"]) if self.phase == "PreEndOfGame" => {
                self.finish_game();
                NO_CONTENT
            }
            ("PUT", [.., "localMember", "position-preferences"]) => {
                let Some(mut lobby) = self.res.get("/lol-lobby/v2/lobby").cloned() else { return fail(404, "LOBBY_NOT_FOUND") };
                for (from, to) in
                    [("firstPreference", "firstPositionPreference"), ("secondPreference", "secondPositionPreference")]
                {
                    lobby["localMember"][to] = body[from].clone();
                    lobby["members"][0][to] = body[from].clone();
                }
                self.set("/lol-lobby/v2/lobby", lobby);
                (201, Value::Null)
            }
            ("PUT", ["lol-loadouts", "v4", "loadouts", id]) => {
                let mut list = self
                    .res
                    .get("/lol-loadouts/v4/loadouts/scope/account")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let mut updated = body.clone();
                updated["id"] = json!(id);
                if let Some(slot) = list.iter_mut().find(|entry| entry["id"].as_str() == Some(*id)) {
                    *slot = updated.clone();
                } else {
                    list.push(updated.clone());
                }
                self.set("/lol-loadouts/v4/loadouts/scope/account", Value::Array(list));
                for (slot_key, uri) in [
                    ("COMPANION_SLOT", "/lol-cosmetics/v1/selection/companion"),
                    ("TFT_MAP_SKIN_SLOT", "/lol-cosmetics/v1/selection/tft-map-skin"),
                    ("TFT_DAMAGE_SKIN_SLOT", "/lol-cosmetics/v1/selection/tft-damage-skin"),
                ] {
                    if let Some(item_id) = updated["loadout"][slot_key]["itemId"].as_i64() {
                        self.set(uri, json!({ "itemId": item_id }));
                    }
                }
                (200, updated)
            }
            ("PUT", ["lol-cosmetics", "v1", "selection", kind @ ("companion" | "tft-map-skin" | "tft-damage-skin")]) => {
                let item_id = body.as_i64().or_else(|| body["itemId"].as_i64()).unwrap_or(0);
                if item_id <= 0 {
                    return fail(400, "INVALID_ITEM_ID");
                }
                let uri = format!("/lol-cosmetics/v1/selection/{kind}");
                self.set(&uri, json!({ "itemId": item_id }));
                let (slot_key, inv_type) = match *kind {
                    "companion" => ("COMPANION_SLOT", "COMPANION"),
                    "tft-map-skin" => ("TFT_MAP_SKIN_SLOT", "TFT_MAP_SKIN"),
                    _ => ("TFT_DAMAGE_SKIN_SLOT", "TFT_DAMAGE_SKIN"),
                };
                if let Some(mut list) = self.res.get("/lol-loadouts/v4/loadouts/scope/account").and_then(Value::as_array).cloned()
                    && let Some(first) = list.first_mut()
                {
                    first["loadout"][slot_key] = json!({ "itemId": item_id, "inventoryType": inv_type });
                    self.set("/lol-loadouts/v4/loadouts/scope/account", Value::Array(list));
                }
                NO_CONTENT
            }
            ("POST", ["lol-lobby", "v2", "lobby", "invitations"]) => {
                let Some(mut lobby) = self.res.get("/lol-lobby/v2/lobby").cloned() else { return fail(404, "LOBBY_NOT_FOUND") };
                for id in body.as_array().into_iter().flatten().filter_map(|i| i["toSummonerId"].as_i64()) {
                    if let Some(list) = lobby["invitations"].as_array_mut() {
                        list.push(json!({ "invitationId": format!("out-{id}"), "state": "Pending", "toSummonerId": id, "toSummonerName": "" }));
                    }
                    self.joins.push((now + self.secs(3.0), id));
                }
                self.set("/lol-lobby/v2/lobby", lobby);
                (200, body.clone())
            }
            ("POST", ["lol-lobby", "v2", "lobby", "members", id, "kick"]) => {
                let id: i64 = id.parse().unwrap_or(0);
                if let Some(mut lobby) = self.res.get("/lol-lobby/v2/lobby").cloned() {
                    if let Some(m) = lobby["members"].as_array_mut() {
                        m.retain(|m| m["summonerId"] != id);
                    }
                    self.set("/lol-lobby/v2/lobby", lobby);
                }
                NO_CONTENT
            }
            ("POST", ["lol-lobby", "v2", "lobby", "members", id, "promote"]) => {
                let target: i64 = id.parse().unwrap_or(0);
                let Some(mut lobby) = self.res.get("/lol-lobby/v2/lobby").cloned() else { return fail(404, "LOBBY_NOT_FOUND") };
                if lobby["localMember"]["isLeader"] != true {
                    return fail(403, "NOT_LEADER");
                }
                let found = lobby["members"]
                    .as_array()
                    .is_some_and(|m| m.iter().any(|x| x["summonerId"] == target && x["isBot"] != true));
                if !found {
                    return fail(404, "MEMBER_NOT_FOUND");
                }
                if let Some(members) = lobby["members"].as_array_mut() {
                    for m in members.iter_mut() {
                        let is_new = m["summonerId"] == target;
                        m["isLeader"] = json!(is_new);
                        m["allowedKickOthers"] = json!(is_new);
                        m["allowedStartActivity"] = json!(is_new);
                    }
                }
                lobby["localMember"]["isLeader"] = json!(target == ME);
                lobby["localMember"]["allowedKickOthers"] = json!(target == ME);
                lobby["localMember"]["allowedStartActivity"] = json!(target == ME);
                self.set("/lol-lobby/v2/lobby", lobby);
                NO_CONTENT
            }
            ("POST", ["lol-honor-v2", "v1", "honor-player"]) => {
                if body["summonerId"].as_i64().unwrap_or(0) <= 0 && body["puuid"].as_str().unwrap_or("").is_empty() {
                    return fail(400, "INVALID_PLAYER");
                }
                NO_CONTENT
            }
            ("POST", ["lol-chat", "v1", "friend-requests"]) => {
                if body["gameName"].as_str().unwrap_or("").is_empty() && body["puuid"].as_str().unwrap_or("").is_empty() {
                    return fail(400, "INVALID_FRIEND_REQUEST");
                }
                (201, Value::Null)
            }
            ("POST", ["lol-player-report-sender", "v1", "end-of-game-reports"]) => {
                if body["categories"].as_array().is_none_or(Vec::is_empty) {
                    return fail(400, "MISSING_REPORT_CATEGORIES");
                }
                (201, Value::Null)
            }
            ("POST", ["lol-lobby", "v2", "received-invitations", _, verb]) => {
                self.set("/lol-lobby/v2/received-invitations", json!([]));
                if *verb == "accept" {
                    self.create_lobby(&json!({ "queueId": 440 }));
                    self.join(2002);
                }
                NO_CONTENT
            }
            ("POST", ["lol-lobby", "v2", "lobby", "matchmaking", "search"]) => {
                if self.penalty_until.is_some_and(|t| now < t) {
                    return fail(400, "GATEKEEPER_RESTRICTED");
                }
                if self.phase != "Lobby" {
                    return fail(409, "INVALID_STATE");
                }
                self.begin_search(now, false);
                NO_CONTENT
            }
            ("DELETE", ["lol-lobby", "v2", "lobby", "matchmaking", "search"]) => {
                if self.phase != "Matchmaking" {
                    return fail(404, "NOT_IN_QUEUE");
                }
                self.stop_search();
                NO_CONTENT
            }
            ("POST", ["lol-lobby", "v1", "lobby", "custom", "bots"]) => {
                let Some(mut lobby) = self.res.get("/lol-lobby/v2/lobby").cloned() else { return fail(404, "LOBBY_NOT_FOUND") };
                let team = if body["teamId"] == "200" { "customTeam200" } else { "customTeam100" };
                let champ = body["championId"].as_i64().unwrap_or(1);
                let diff = body["botDifficulty"].as_str().unwrap_or("MEDIUM");
                self.serial += 1;
                let internal = format!("bot_{}_{}", champ, self.serial);
                let bot = json!({
                    "summonerId": 0, "puuid": "", "summonerName": "", "summonerInternalName": internal,
                    "summonerLevel": 0, "summonerIconId": 0, "isLeader": false, "isBot": true,
                    "botChampionId": champ, "botDifficulty": diff, "botId": internal, "ready": true,
                    "allowedInviteOthers": false, "allowedKickOthers": false, "allowedStartActivity": false
                });
                if let Some(list) = lobby["gameConfig"][team].as_array_mut()
                    && list.len() < 5
                {
                    list.push(bot);
                }
                self.set("/lol-lobby/v2/lobby", lobby);
                NO_CONTENT
            }
            ("DELETE", ["lol-lobby", "v1", "lobby", "custom", "bots", internal]) => {
                let Some(mut lobby) = self.res.get("/lol-lobby/v2/lobby").cloned() else { return fail(404, "LOBBY_NOT_FOUND") };
                for key in ["customTeam100", "customTeam200"] {
                    if let Some(list) = lobby["gameConfig"][key].as_array_mut() {
                        list.retain(|m| m["summonerInternalName"] != *internal);
                    }
                }
                self.set("/lol-lobby/v2/lobby", lobby);
                NO_CONTENT
            }
            ("POST", ["lol-lobby", "v1", "lobby", "custom", "switch-teams"]) => {
                let Some(mut lobby) = self.res.get("/lol-lobby/v2/lobby").cloned() else { return fail(404, "LOBBY_NOT_FOUND") };
                let me = lobby["localMember"].clone();
                let in1 = lobby["gameConfig"]["customTeam100"]
                    .as_array()
                    .is_some_and(|l| l.iter().any(|m| m["summonerId"] == ME && m["isBot"] != true));
                let (from, to) = if in1 { ("customTeam100", "customTeam200") } else { ("customTeam200", "customTeam100") };
                if let Some(list) = lobby["gameConfig"][from].as_array_mut() {
                    list.retain(|m| !(m["summonerId"] == ME && m["isBot"] != true));
                }
                if let Some(list) = lobby["gameConfig"][to].as_array_mut()
                    && list.len() < 5
                {
                    list.push(me);
                }
                self.set("/lol-lobby/v2/lobby", lobby);
                NO_CONTENT
            }
            ("POST", ["lol-lobby", "v1", "lobby", "custom", "start-champ-select"]) => {
                self.begin_draft(now, true);
                (200, json!({ "success": true }))
            }
            ("POST", ["lol-lobby", "v1", "lobby", "custom", "cancel-champ-select"]) => {
                self.end_draft();
                self.set_phase("Lobby");
                NO_CONTENT
            }
            ("POST", ["lol-login", "v1", "session", "invoke"]) if self.cs.is_some() => {
                self.end_draft();
                self.punish(now, "QUEUE_DODGER", 300.0);
                NO_CONTENT
            }
            ("POST", ["lol-matchmaking", "v1", "ready-check", verb]) => {
                let Some(r) = &mut self.ready else { return fail(404, "NO_READY_CHECK") };
                if r.mine != "None" {
                    return fail(400, "ALREADY_ANSWERED");
                }
                r.mine = if *verb == "accept" { "Accepted" } else { "Declined" };
                self.sync_ready(now, "InProgress");
                NO_CONTENT
            }
            ("PATCH", ["lol-champ-select", "v1", "session", "actions", id]) => {
                self.patch_action(now, id.parse().unwrap_or(-1), body)
            }
            ("PATCH", ["lol-champ-select", "v1", "session", "my-selection"]) => {
                let locked = |id: i64| {
                    let list = self.res.get("/lol-champ-select/v1/skin-carousel-skins").and_then(Value::as_array);
                    let usable = |v: &Value| v["unlocked"] == true || v["ownership"]["owned"] == true;
                    list.into_iter().flatten().any(|s| {
                        (s["id"] == id && !usable(s))
                            || s["childSkins"].as_array().into_iter().flatten().any(|c| c["id"] == id && !usable(c))
                    })
                };
                let refused = body["selectedSkinId"].as_i64().is_some_and(locked);
                let Some(d) = &mut self.cs else { return fail(404, "NO_SESSION") };
                let me = &mut d.members[d.local as usize];
                if let Some(skin) = body["selectedSkinId"].as_i64() {
                    if refused {
                        return fail(400, "SKIN_NOT_OWNED");
                    }
                    me.skin = skin;
                }
                for (i, key) in ["spell1Id", "spell2Id"].iter().enumerate() {
                    if let Some(id) = body[key].as_i64() {
                        me.spells[i] = id;
                    }
                }
                self.sync_draft(now);
                NO_CONTENT
            }
            (
                "POST",
                ["lol-champ-select", "v1", "session", "champion-swaps" | "pick-order-swaps" | "position-swaps", id, verb],
            ) => {
                let id: i64 = id.parse().unwrap_or(-1);
                let until = now + self.secs(2.0);
                let Some(d) = &mut self.cs else { return fail(404, "NO_SESSION") };
                match (*verb, d.swaps.get(&id).map(|s| s.0)) {
                    ("request", None) => {
                        d.swaps.insert(id, ("SENT", until));
                    }
                    ("accept", Some("RECEIVED")) => {
                        d.swaps.remove(&id);
                        self.do_swap(id);
                    }
                    ("decline", Some("RECEIVED")) | ("cancel", Some("SENT")) => {
                        d.swaps.remove(&id);
                    }
                    _ => return fail(400, "SWAP_NOT_AVAILABLE"),
                }
                self.sync_draft(now);
                NO_CONTENT
            }
            ("POST", ["lol-champ-select", "v1", "session", "bench", "swap", id]) => {
                self.swap_bench(now, id.parse().unwrap_or(-1))
            }
            ("PUT", ["lol-perks", "v1", "currentpage"]) => {
                let id = body.as_i64().unwrap_or(0);
                self.pages.iter_mut().for_each(|p| p["current"] = json!(p["id"] == id));
                self.sync_pages();
                (201, Value::Null)
            }
            ("POST", ["lol-perks", "v1", "pages"]) => {
                self.serial += 1;
                let mut page = body.clone();
                page["id"] = json!(self.serial);
                page["order"] = json!(self.serial);
                page["isEditable"] = json!(true);
                page["isDeletable"] = json!(true);
                self.pages.iter_mut().for_each(|p| p["current"] = json!(false));
                self.pages.push(page.clone());
                self.sync_pages();
                (200, page)
            }
            ("PUT", ["lol-perks", "v1", "pages", id]) => {
                let id: i64 = id.parse().unwrap_or(0);
                let Some(page) = self.pages.iter_mut().find(|p| p["id"] == id) else { return fail(404, "PAGE_NOT_FOUND") };
                for (k, v) in body.as_object().into_iter().flatten() {
                    page[k] = v.clone();
                }
                self.sync_pages();
                (201, Value::Null)
            }
            ("DELETE", ["lol-perks", "v1", "pages", id]) => {
                let id: i64 = id.parse().unwrap_or(0);
                self.pages.retain(|p| p["id"] != id);
                self.sync_pages();
                NO_CONTENT
            }
            ("POST", ["lol-chat", "v1", "conversations", room, "messages"]) => {
                let room = room.replace("%40", "@");
                let text = body["body"].as_str().unwrap_or_default().to_string();
                self.say(&room, ME, &text);
                if !matches!(room.as_str(), ROOM | PARTY_ROOM | POSTGAME_ROOM) {
                    self.replies.push((now + self.secs(2.5), room, "好嘞，等我两分钟".into()));
                }
                (200, Value::Null)
            }
            ("POST", ["lol-pre-end-of-game", "v1", "complete", _]) if self.phase == "PreEndOfGame" => {
                self.finish_game();
                NO_CONTENT
            }
            ("POST", ["lol-replays", "v1", "rofls", gid, "download"]) => {
                let id: i64 = gid.parse().unwrap_or(0);
                if !self.games.iter().any(|g| g["gameId"] == id) {
                    return fail(404, "REPLAY_NOT_FOUND");
                }
                let uri = format!("/lol-replays/v1/metadata/{id}");
                self.set(&uri, json!({ "gameId": id, "state": "watch", "downloadProgress": 100 }));
                NO_CONTENT
            }
            ("POST", ["lol-replays", "v1", "rofls", gid, "watch"]) => {
                let id: i64 = gid.parse().unwrap_or(0);
                let uri = format!("/lol-replays/v1/metadata/{id}");
                if self.res.get(&uri).and_then(|v| v["state"].as_str()) != Some("watch") {
                    return fail(400, "REPLAY_NOT_DOWNLOADED");
                }
                NO_CONTENT
            }
            ("PUT", ["lol-voice", "v1", "sessions", sid]) => {
                let is_muted = body["isMuted"].as_bool().unwrap_or(false);
                let is_tx_muted = body["isTransmitMuted"].as_bool().unwrap_or(false);
                let mut found = false;
                if let Some(arr) = self.res.get("/lol-voice/v1/sessions").and_then(Value::as_array).cloned() {
                    let next: Vec<Value> = arr
                        .into_iter()
                        .map(|mut s| {
                            if s["id"] == *sid {
                                s["isMuted"] = json!(is_muted);
                                s["isTransmitMuted"] = json!(is_tx_muted);
                                found = true;
                            }
                            s
                        })
                        .collect();
                    if found {
                        self.set("/lol-voice/v1/sessions", Value::Array(next));
                        self.set("/lol-voice/v1/settings", json!({ "isMuted": is_muted, "isTransmitMuted": is_tx_muted }));
                        return NO_CONTENT;
                    }
                }
                fail(404, "VOICE_SESSION_NOT_FOUND")
            }
            ("PUT", ["lol-voice", "v1", "settings"]) => {
                let is_muted = body["isMuted"].as_bool().unwrap_or(false);
                let is_tx_muted = body["isTransmitMuted"].as_bool().unwrap_or(false);
                self.set("/lol-voice/v1/settings", json!({ "isMuted": is_muted, "isTransmitMuted": is_tx_muted }));
                NO_CONTENT
            }
            _ => fail(404, "RESOURCE_NOT_FOUND"),
        }
    }

    fn patch_action(&mut self, now: Instant, id: i64, body: &Value) -> Reply {
        let used = self.used();
        let Some(d) = &mut self.cs else { return fail(404, "NO_SESSION") };
        let (stage, local) = (d.stage, d.local);
        let Some((group, a)) =
            d.groups.iter_mut().enumerate().find_map(|(g, acts)| acts.iter_mut().find(|a| a.id == id).map(|a| (g, a)))
        else {
            return fail(404, "ACTION_NOT_FOUND");
        };
        if a.cell != local || a.done {
            return fail(500, "ACTION_NOT_ALLOWED");
        }
        let champion = body["championId"].as_i64().unwrap_or(a.champion);
        let complete = body["completed"].as_bool().unwrap_or(false);
        if used.contains(&champion) || d.aram.as_ref().is_some_and(|x| !x.cards.contains(&champion)) {
            return fail(500, "CHAMPION_UNAVAILABLE");
        }
        if complete && (stage != group + 1 || champion <= 0) {
            return fail(500, "NOT_YOUR_TURN");
        }
        a.champion = champion;
        a.done = complete;
        let pick = a.kind == "pick";
        if !pick && !self.script.no_bans {
            let all: Vec<i64> =
                if complete { vec![-1] } else { self.champs.iter().copied().filter(|c| !used.contains(c)).collect() };
            self.out.push(Push(BANNABLE.into(), "Update", json!(all)));
            self.res.insert(BANNABLE.into(), json!(all));
        }
        if pick {
            let me = &mut d.members[local as usize];
            me.intent = champion;
            if complete {
                me.champion = champion;
            }
        }
        if pick && complete {
            self.settle_bench();
            self.sync_skins();
        }
        self.sync_draft(now);
        NO_CONTENT
    }

    // ------------------------------------------------------------ 读请求与测试开关

    fn push_shelf(&mut self, uri: &str) {
        if let Some((_, value)) = self.shelf.read(uri, "") {
            self.out.push(Push(uri.into(), "Update", value));
        }
    }

    fn invite(&mut self) {
        self.set(
            "/lol-lobby/v2/received-invitations",
            json!([{
                "invitationId": "inv-1", "fromSummonerId": 2002, "fromSummonerName": "三更补刀", "canAcceptInvitation": true,
                "state": "Pending", "gameConfig": { "queueId": 440, "gameMode": "CLASSIC", "mapId": 11 }
            }]),
        );
    }

    pub fn tweak(&mut self, what: &str) {
        match what {
            "price" => self.shelf.price = 110,
            "poor" => {
                self.shelf.rp = 10;
                self.shelf.drain("CURRENCY_champion");
                self.push_shelf(shelf::LOOT);
                self.push_shelf("/lol-inventory/v1/wallet");
            }
            // 五人满员，其中有很长的名字和没选位置的人
            "crowd" => {
                self.invite();
                for id in [2001, 2002, 2003, 2005] {
                    self.join(id);
                }
                if let Some(mut lobby) = self.res.get("/lol-lobby/v2/lobby").cloned() {
                    lobby["members"][2]["firstPositionPreference"] = json!("UNSELECTED");
                    lobby["members"][2]["secondPositionPreference"] = json!("UNSELECTED");
                    lobby["members"][3]["summonerId"] = json!(9999);
                    lobby["members"][3]["summonerName"] = json!("名字特别特别长的一位召唤师同学");
                    self.set("/lol-lobby/v2/lobby", lobby);
                }
            }
            // 新号：没定级、没战绩、没好友、没设过背景
            "fresh" => {
                self.set("/lol-ranked/v1/current-ranked-stats", json!({ "queues": [] }));
                self.set("/lol-chat/v1/friends", json!([]));
                self.set(
                    "/lol-match-history/v1/products/lol/current-summoner/matches",
                    json!({ "games": { "gameCount": 0, "games": [] } }),
                );
                self.set("/lol-summoner/v1/current-summoner/summoner-profile", json!({ "backgroundSkinId": 0 }));
            }
            "no-quote" => self.shelf.no_quote = true,
            _ => {}
        }
    }

    pub fn read(&self, path: &str, query: &str) -> Reply {
        if let Some(reply) = self.shelf.read(path, query) {
            return reply;
        }
        if let Some(id) = path.strip_prefix("/lol-match-history/v1/games/").and_then(|s| s.parse::<i64>().ok()) {
            return self
                .games
                .iter()
                .find(|g| g["gameId"] == id)
                .map_or_else(|| fail(404, "GAME_NOT_FOUND"), |g| (200, g.clone()));
        }
        if let Some(id) = path.strip_prefix("/lol-replays/v1/metadata/").and_then(|s| s.parse::<i64>().ok()) {
            if let Some(existing) = self.res.get(path) {
                return (200, existing.clone());
            }
            let state = if self.games.iter().any(|g| g["gameId"] == id) { "found" } else { "missingOrExpired" };
            return (200, json!({ "gameId": id, "state": state, "downloadProgress": 0 }));
        }
        if let Some(id) = path.strip_prefix("/lol-summoner/v1/summoners/").and_then(|s| s.parse::<i64>().ok()) {
            return data::friend_summoner(id).map_or_else(|| fail(404, "SUMMONER_NOT_FOUND"), |s| (200, s));
        }
        match self.res.get(&path.replace("%40", "@")) {
            Some(value) => (200, value.clone()),
            None => fail(404, "RESOURCE_NOT_FOUND"),
        }
    }

    /// 截图和测试用：直接跳到某一幕并可冻结计时。
    pub fn jump(&mut self, scene: &str, freeze: bool) {
        let now = Instant::now();
        self.script.dodges = 0;
        if !self.res.contains_key("/lol-lobby/v2/lobby") {
            self.create_lobby(&json!({ "queueId": 420 }));
        }
        let hall = matches!(scene, "cards" | "bench" | "swap" | "odd" | "nocards");
        if hall && self.queue() != 2400 {
            self.create_lobby(&json!({ "queueId": 2400 }));
        }
        match scene {
            "cards" | "bench" | "swap" | "odd" | "nocards" => {
                let settled = matches!(scene, "bench" | "swap");
                self.begin_draft(now, false);
                let last = if settled { 4 } else { 2 };
                for cell in [0, 1, 3, 4].into_iter().take(last) {
                    self.bot_move(cell, self.bot_choice(cell, 0), true);
                }
                if let Some(d) = &mut self.cs {
                    d.frozen = freeze;
                    d.bot_moves.retain(|m| !settled && m.1 > 1);
                }
                if settled {
                    self.next_stage(now);
                }
                // 一个队友想和你换，你又向另一个发了请求
                if scene == "swap"
                    && let Some(d) = &mut self.cs
                {
                    let until = now + Duration::from_secs(600);
                    d.swaps.insert(101, ("RECEIVED", until));
                    d.swaps.insert(103, ("SENT", until));
                }
                if scene == "odd"
                    && let Some(d) = &mut self.cs
                {
                    d.groups[0][2].kind = "augment-pick";
                }
                if scene == "nocards" {
                    self.res.remove(CARDS);
                }
                self.sync_draft(now);
            }
            "queue" => self.begin_search(now, false),
            "ready" => self.begin_ready(now),
            "eog" => self.finish_game(),
            "game" => {
                self.end_draft();
                self.set_phase("InProgress");
                self.until = Some(now + Duration::from_secs(600));
            }
            "penalty" => self.punish(now, "QUEUE_DODGER", 300.0),
            "planning" | "ban" | "pick" | "wait" | "final" => {
                self.begin_draft(now, false);
                let target = match scene {
                    "planning" => 0,
                    "ban" => 1,
                    "pick" => 5,
                    "wait" => 6,
                    _ => 9,
                };
                for cell in [0, 1, 3, 4] {
                    let c = self.bot_choice(cell, 0);
                    self.bot_move(cell, c, false);
                }
                while self.cs.as_ref().is_some_and(|d| d.stage < target) {
                    let mut moves = self.cs.as_mut().map(|d| std::mem::take(&mut d.bot_moves)).unwrap_or_default();
                    moves.sort_by_key(|m| m.0);
                    for (_, cell, champion, lock) in moves {
                        self.bot_move(cell, champion, lock);
                    }
                    let choice = if self.cs.as_ref().is_some_and(|d| d.stage == 1) { 122 } else { 164 };
                    if let Some(d) = &mut self.cs {
                        let (stage, local) = (d.stage, d.local);
                        if let Some(a) = stage
                            .checked_sub(1)
                            .and_then(|s| d.groups.get_mut(s))
                            .and_then(|g| g.iter_mut().find(|a| a.cell == local && !a.done))
                        {
                            a.champion = choice;
                        }
                    }
                    self.next_stage(now);
                }
                if let Some(d) = &mut self.cs {
                    d.frozen = freeze;
                }
                for (i, (cell, text)) in CHATTER.iter().enumerate().take(3) {
                    let from = self.cs.as_ref().map_or(0, |d| d.members[*cell as usize].summoner);
                    self.say(ROOM, from, text);
                    if let Some(d) = &mut self.cs {
                        d.said = i + 1;
                    }
                }
                self.sync_draft(now);
            }
            _ => {}
        }
    }

    pub fn rebound(&mut self) {
        self.ux_alive = true;
        self.ux_visible = true;
    }
}
