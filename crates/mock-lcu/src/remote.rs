//! 模拟的外部数据服务器：OP.GG、掌盟、国服战绩。一个只在本机的明文 HTTP 端口。
//!
//! 公开统计用的是 2026-12-23 存下的真实响应（已裁剪，不含玩家信息）；玩家战绩全是编的，
//! 体积按真实的来，每局约一百 KB。

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use http_body_util::Full;
use hyper::{Request, Response, body::Incoming, header, service::service_fn};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::data::{ALLIES, ME};

/// 让含有某段文字的请求出故障，直到取消。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Break {
    Status(u16),
    /// 收下请求但一直不答复
    Hang,
    /// 不是约定的格式
    Garbage,
    /// 掌盟的“这个版本还没有数据”
    NoData,
}

#[derive(Clone, Debug)]
pub struct Hit {
    /// 路径与参数
    pub target: String,
    /// 全部请求头，原样
    pub headers: String,
}

#[derive(Default)]
pub struct Remote {
    pub url: String,
    hits: Mutex<Vec<Hit>>,
    breaks: Mutex<Vec<(String, Break)>>,
    delay: AtomicU64,
    /// 令牌的第几版，战绩服务器只认最新的
    token: AtomicU64,
    now: AtomicUsize,
    peak: AtomicUsize,
    dropped: AtomicUsize,
}

pub fn puuid(id: i64) -> String {
    format!("00000000-0000-4000-8000-{id:012}")
}

/// 对面五个人的编号。
const FOES: [i64; 5] = [5001, 5002, 5003, 5004, 5005];
const FOE_CHAMPIONS: [i64; 5] = [266, 64, 103, 222, 412];
/// 每个人一共这么多局，用来试翻到头。
const HISTORY: usize = 45;

macro_rules! stored {
    ($name:literal) => {
        include_str!(concat!("../data/remote/", $name, ".json"))
    };
}

impl Remote {
    pub(crate) async fn start() -> std::io::Result<Arc<Self>> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let url = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
        let remote = Arc::new(Self { url, ..Default::default() });
        let weak = Arc::downgrade(&remote);
        tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else { continue };
                let Some(remote) = weak.upgrade() else { return };
                let service = service_fn(move |req| {
                    let remote = remote.clone();
                    async move { Ok::<_, std::convert::Infallible>(remote.serve(req).await) }
                });
                tokio::spawn(hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(tcp), service));
            }
        });
        Ok(remote)
    }

    pub fn hits(&self) -> Vec<Hit> {
        self.hits.lock().unwrap().clone()
    }

    pub fn count(&self, part: &str) -> usize {
        self.hits.lock().unwrap().iter().filter(|h| h.target.contains(part)).count()
    }

    pub fn fail(&self, part: &str, how: Break) {
        self.breaks.lock().unwrap().push((part.into(), how));
    }

    pub fn heal(&self) {
        self.breaks.lock().unwrap().clear();
    }

    /// 每个答复都晚这么久。
    pub fn slow(&self, ms: u64) {
        self.delay.store(ms, Ordering::Relaxed);
    }

    /// 同一时刻最多有多少个请求在等答复。
    pub fn peak(&self) -> usize {
        self.peak.load(Ordering::Relaxed)
    }

    /// 没等到答复就被对方断开的次数。
    pub fn dropped(&self) -> usize {
        self.dropped.load(Ordering::Relaxed)
    }

    /// 战绩服务器从此不认旧令牌，客户端后台给出新的。
    pub fn expire_token(&self) {
        self.token.fetch_add(1, Ordering::Relaxed);
    }

    fn token(&self) -> String {
        format!("mock-access-{}", self.token.load(Ordering::Relaxed))
    }

    async fn serve(&self, req: Request<Incoming>) -> Response<Full<Bytes>> {
        struct Busy<'a>(&'a Remote, bool);
        impl Drop for Busy<'_> {
            fn drop(&mut self) {
                self.0.now.fetch_sub(1, Ordering::Relaxed);
                if !self.1 {
                    self.0.dropped.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        let target = req.uri().to_string();
        self.hits.lock().unwrap().push(Hit { target: target.clone(), headers: format!("{:?}", RawHeaders(req.headers())) });
        self.peak.fetch_max(self.now.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
        let mut busy = Busy(self, false);

        let broken = self.breaks.lock().unwrap().iter().find(|b| target.contains(&b.0)).map(|b| b.1);
        tokio::time::sleep(Duration::from_millis(self.delay.load(Ordering::Relaxed))).await;
        if broken == Some(Break::Hang) {
            std::future::pending::<()>().await;
        }
        let allowed = req
            .headers()
            .get(header::AUTHORIZATION)
            .is_some_and(|v| v.as_bytes() == format!("Bearer {}", self.token()).as_bytes());
        let (status, body) = match broken {
            Some(Break::Status(status)) => (status, "{}".into()),
            Some(Break::Garbage) => (200, "<html>维护中</html>".into()),
            Some(Break::NoData) => (200, r#"{"code":0,"msg":"","data":{"result":""}}"#.into()),
            _ if target.starts_with("/match-history-query/") && !allowed => (401, "{}".into()),
            _ => answer(req.uri().path(), req.uri().query().unwrap_or_default()).map_or((404, "{}".into()), |b| (200, b)),
        };
        busy.1 = true;
        let reply = Response::builder().status(status).header(header::CONTENT_TYPE, "application/json");
        reply.body(Full::new(Bytes::from(body))).expect("响应合法")
    }

    /// 客户端后台里只有数据层会读的几个接口。
    pub(crate) fn client(&self, path: &str, query: &str) -> Option<(u16, Value)> {
        let args = args(query);
        if path == "/entitlements/v1/token" {
            return Some((
                200,
                json!({ "accessToken": self.token(), "entitlements": [], "issuer": "", "subject": "", "token": "" }),
            ));
        }
        if path == "/lol-gameflow/v1/session" {
            return Some((200, live()));
        }
        if path == "/lol-summoner/v1/alias/lookup" {
            let name = unescape(args.get("gameName").copied().unwrap_or_default());
            let found = ALLIES.iter().position(|a| a.0 == name && Some(&a.1) == args.get("tagLine"));
            return Some(match found {
                Some(i) => {
                    (200, json!({ "puuid": puuid(3001 + i as i64), "alias": { "game_name": name, "tag_line": ALLIES[i].1 } }))
                }
                None => (404, json!({ "httpStatus": 404, "message": "not found" })),
            });
        }
        if let Some(who) = path.strip_prefix("/lol-ranked/v1/ranked-stats/") {
            let n = number(who)?;
            let queue = |kind: &str, tier: &str| json!({ "queueType": kind, "tier": tier, "division": "II", "leaguePoints": n % 100, "wins": 40 + n % 50, "losses": 35 + n % 40 });
            return Some((200, json!({ "queues": [queue("RANKED_SOLO_5x5", "DIAMOND"), queue("RANKED_FLEX_SR", "NONE")] })));
        }
        if let Some(who) = path.strip_prefix("/lol-champion-mastery/v1/").and_then(|p| p.strip_suffix("/champion-mastery")) {
            let n = number(who)?;
            let one = |i: i64| json!({ "championId": champion(n, i), "championLevel": 12 - i, "championPoints": 300_000 / (i + 1), "puuid": who });
            return Some((200, (0..12).map(one).collect()));
        }
        let who = path.strip_prefix("/lol-match-history/v1/products/lol/")?.strip_suffix("/matches")?;
        number(who)?;
        let at = |key: &str| args.get(key).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        let games: Vec<Value> = (at("begIndex")..=at("endIndex")).filter(|i| *i < HISTORY).map(|i| old_style(who, i)).collect();
        Some((200, json!({ "accountId": 0, "platformId": "HN10", "games": { "gameCount": games.len(), "games": games } })))
    }
}

/// 模拟的世界里选人名单没有 puuid，这里按召唤师编号补上。
pub(crate) fn identify(path: &str, data: &mut Value) {
    if path != "/lol-champ-select/v1/session" {
        return;
    }
    for member in data["myTeam"].as_array_mut().into_iter().flatten() {
        if let Some(id) = member["summonerId"].as_i64().filter(|&id| id > 0) {
            member["puuid"] = puuid(id).into();
        }
    }
}

struct RawHeaders<'a>(&'a header::HeaderMap);
impl std::fmt::Debug for RawHeaders<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.iter().try_for_each(|(k, v)| writeln!(f, "{k}: {}", String::from_utf8_lossy(v.as_bytes())))
    }
}

fn args(query: &str) -> HashMap<&str, &str> {
    query.split('&').filter_map(|p| p.split_once('=')).collect()
}

fn unescape(text: &str) -> String {
    let mut out = Vec::new();
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        let hex = |b: Option<u8>| b.and_then(|b| (b as char).to_digit(16)).unwrap_or(0) as u8;
        out.push(if b == b'%' { hex(bytes.next()) << 4 | hex(bytes.next()) } else { b });
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn number(puuid: &str) -> Option<i64> {
    puuid.strip_prefix("00000000-0000-4000-8000-")?.parse().ok()
}

fn answer(path: &str, query: &str) -> Option<String> {
    let args = args(query);
    if let Some(rest) = path.strip_prefix("/api/global/champions/") {
        let parts: Vec<&str> = rest.split('/').collect();
        let text = match parts[..] {
            ["ranked"] => stored!("opgg-ranked"),
            ["aram"] => stored!("opgg-aram"),
            ["ranked", "777", "top", "counters"] => stored!("opgg-counters-777-top"),
            ["ranked", "266", "top", "counters"] => stored!("opgg-counters-266-top"),
            // 没存过的英雄：借用别人的名单，胜负按编号错开
            ["ranked", champion, _, "counters"] => return Some(shuffled(champion.parse().ok()?)),
            ["ranked", "266", "top"] if args.get("target_champion") == Some(&"54") => stored!("opgg-build-266-top-54"),
            ["ranked", _, _] => stored!("opgg-build-266-top"),
            _ => return None,
        };
        return Some(text.into());
    }
    let text = match path {
        "/go/database/versionlist" => stored!("qq-patches"),
        "/images/lol/act/img/js/kiwi/kiwi_augments.json" => stored!("qq-kiwi-names"),
        "/go/battle_info/odp_proxy/lol_101strategy" => stored!("qq-tiers"),
        "/go/battle_info/odp_proxy/hex_station_hero_rank" => stored!("qq-kiwi-heroes"),
        "/go/battle_info/odp_proxy/hex_hero_augment_performance" => stored!("qq-kiwi-augments-103"),
        "/go/battle_info/odp_proxy/hex_station_hero_shoes_core" => stored!("qq-kiwi-core-103"),
        "/go/battle_info/odp_proxy/hex_station_hero_equip_perf" => stored!("qq-kiwi-items-103"),
        "/go/battle_info/odp_proxy/hex_station_hero_summoner_skill" => stored!("qq-kiwi-spells-103"),
        _ => {
            let who = path.strip_prefix("/match-history-query/v1/products/lol/player/")?.strip_suffix("/SUMMARY")?;
            let at = |key: &str| args.get(key).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
            let queue = args.get("tag").and_then(|t| t.strip_prefix("q_")).and_then(|q| q.parse().ok());
            let last = (at("startIndex") + at("count")).min(HISTORY);
            let games: Vec<String> = (at("startIndex")..last).map(|i| game(who, i, queue)).collect();
            return Some(format!(r#"{{"games":[{}]}}"#, games.join(",")));
        }
    };
    Some(text.into())
}

fn shuffled(champion: i64) -> String {
    let mut all: Value = serde_json::from_str(stored!("opgg-counters-266-top")).expect("自带的数据");
    for row in all["data"].as_array_mut().into_iter().flatten() {
        let (id, play) = (row["champion_id"].as_i64().unwrap_or(0), row["play"].as_i64().unwrap_or(0));
        row["win"] = (play * (44 + (id * 7 + champion) % 13) / 100).into();
    }
    all.to_string()
}

fn champion(player: i64, i: i64) -> i64 {
    const POOL: [i64; 12] = [266, 103, 84, 222, 64, 86, 412, 157, 51, 99, 122, 777];
    POOL[((player * 5 + i) % 12) as usize]
}

/// 3002 和 3003 的前八局是一起打的，用来试组队识别。
fn duo(n: i64) -> (i64, i64) {
    if matches!(n, 3002 | 3003) { (3002, 3003) } else { (n, 0) }
}

const HOUR_MS: i64 = 3_600_000;
const NEWEST: i64 = 1_782_000_000_000;

fn game(who: &str, i: usize, only: Option<i64>) -> String {
    let n = number(who).unwrap_or(0);
    let together = i < 8 && duo(n).1 != 0;
    let owner = if together { duo(n).0 } else { n };
    let id = 7_000_000_000 + owner * 1_000 + i as i64;
    let queue = only.unwrap_or([420, 440, 2400, 450][i % 4]);
    let mode = [(2400, "KIWI"), (450, "ARAM")].iter().find(|m| m.0 == queue).map_or("CLASSIC", |m| m.1);
    let won = (id * 7 / 3) % 5 < 3;
    let person = |slot: i64| {
        let player = match slot {
            0 => owner,
            1 if together => duo(n).1,
            _ => 900_000 + (id % 100_000) * 10 + slot,
        };
        let name = match player {
            ME => "渡口听雨".into(),
            3001..=3004 => ALLIES[player as usize - 3001].0.into(),
            _ => format!("路人{player}"),
        };
        let win = won == (slot < 5);
        format!(
            r#"{{"puuid":"{}","riotIdGameName":"{name}","riotIdTagline":"{:04}","profileIcon":{},"championId":{},"teamId":{},"win":{win},"kills":{},"deaths":{},"assists":{},"champLevel":16,"totalMinionsKilled":{},"neutralMinionsKilled":8,"goldEarned":12345,"totalDamageDealtToChampions":{},"totalDamageTaken":23456,"visionScore":21,"item0":3153,"item1":3047,"item2":6333,"item3":0,"item4":0,"item5":0,"item6":3340,"spell1Id":4,"spell2Id":12,"teamPosition":"TOP","gameEndedInEarlySurrender":false,"teamEarlySurrendered":false,"playerAugment1":{},"perks":{{"statPerks":{{"defense":5011}},"styles":[{{"style":8000,"selections":[{{"perk":8010,"var1":1}},{{"perk":9111}}]}},{{"style":8400,"selections":[{{"perk":8444}}]}}]}},{}}}"#,
            puuid(player),
            player % 10_000,
            500 + player % 80,
            champion(player, i as i64 % 3 + slot),
            if slot < 5 { 100 } else { 200 },
            (id + slot * 3) % 13,
            1 + (id + slot) % 9,
            (id + slot * 5) % 17,
            120 + (id + slot) % 90,
            9_000 + (id * slot) % 25_000,
            if mode == "KIWI" { 1001 } else { 0 },
            padding(),
        )
    };
    let people: Vec<String> = (0..10).map(person).collect();
    format!(
        r#"{{"metadata":{{"product":"lol"}},"json":{{"gameId":{id},"queueId":{queue},"gameMode":"{mode}","gameType":"MATCHED_GAME","gameCreation":{},"gameDuration":1720,"endOfGameResult":"GameComplete","teams":[],"participants":[{}]}}}}"#,
        NEWEST - i as i64 * HOUR_MS,
        people.join(",")
    )
}

/// 真实响应里每个人还有几百个用不到的字段。
fn padding() -> &'static str {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TEXT.get_or_init(|| {
        let rest: Vec<String> = (0..260).map(|i| format!(r#""unusedStatisticField{i}":{}.5"#, i * 37)).collect();
        format!(r#""challenges":{{{}}}"#, rest.join(","))
    })
}

fn old_style(who: &str, i: usize) -> Value {
    let whole: Value = serde_json::from_str(&game(who, i, None)).expect("自己拼的数据");
    let mut game = whole["json"].clone();
    let me = game["participants"].as_array().and_then(|l| l.iter().find(|p| p["puuid"] == who)).cloned().unwrap_or_default();
    game["participantIdentities"] = json!([{ "participantId": 1, "player": {
        "puuid": who, "gameName": me["riotIdGameName"], "tagLine": me["riotIdTagline"], "profileIcon": me["profileIcon"] } }]);
    let mut stats = me.clone();
    (stats["perk0"], stats["perkSubStyle"]) = (8010.into(), 8400.into());
    game["participants"] = json!([{ "participantId": 1, "championId": me["championId"], "teamId": me["teamId"],
        "spell1Id": 4, "spell2Id": 12, "stats": stats }]);
    game
}

/// 进游戏后的两边名单。自己与 3001 是一队，对面前两个是一队。
fn live() -> Value {
    let one = |id: i64, champion: i64, group: i64| json!({ "puuid": puuid(id), "championId": champion, "summonerId": id, "teamParticipantId": group });
    let ours: Vec<Value> =
        [ME, 3001, 3002, 3003, 3004].iter().enumerate().map(|(i, id)| one(*id, champion(*id, 0), [1, 1, 2, 2, 3][i])).collect();
    let theirs: Vec<Value> = FOES.iter().enumerate().map(|(i, id)| one(*id, FOE_CHAMPIONS[i], [6, 6, 7, 8, 9][i])).collect();
    json!({ "phase": "InProgress", "gameData": { "gameId": 1, "queue": { "id": 420 }, "teamOne": ours, "teamTwo": theirs } })
}
