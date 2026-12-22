//! 后台线程。界面喂状态进来，这里决定现在需要哪些数据、先取哪个，取到后算好再送回去。
//!
//! 做法是“声明式”的：每次有变化都重新列一遍需要的键，正在取但不再需要的直接取消，
//! 需要但没有的按顺序补上。所以没有“谁负责取消谁”的问题。

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use flow::{Model, Phase};
use lcu::{Credentials, LcuHttp};
use tokio::{sync::mpsc, task::AbortHandle};

use crate::{
    Fault, Status,
    disk::Disk,
    draft::{self, DraftView, Lineup},
    hall::{HallBuild, HallMode, HallView},
    input::{Draft, Input, Mode, real_puuid},
    lane::Lane,
    loadout::{LoadoutQuery, LoadoutView, compare},
    net::{Net, Origin},
    notes::{Note, Notes},
    opgg::Ranked,
    own::{Client, HistoryQuery, Own, OwnFact, Who},
    players::{Live, PlayerCard, PlayersView, Rank, Source, parties},
    record::GameRecord,
    region::Region,
    web::{self, Got, Heroes, Web, WebFact},
};

/// 数据服务器的地址。平时用默认值，测试和模拟环境才换。
#[derive(Clone, Debug)]
pub struct Endpoints {
    pub opgg: String,
    pub qq: String,
    /// 海斗强化的中文名录
    pub names: String,
    /// 空表示按大区选
    pub sgp: Option<String>,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            opgg: "https://lol-api-champion.op.gg".into(),
            qq: "https://mlol.qt.qq.com".into(),
            names: "https://game.gtimg.cn".into(),
            sgp: None,
        }
    }
}

impl Endpoints {
    /// 全部指向模拟后台。明文地址只认 127.0.0.1。
    pub fn mock(url: &str) -> Self {
        Self { opgg: url.into(), qq: url.into(), names: url.into(), sgp: Some(url.into()) }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Config {
    /// 公开统计数据的缓存目录，空表示不落盘
    pub cache: Option<PathBuf>,
    /// 玩家备注文件，空表示不能写备注
    pub notes: Option<PathBuf>,
    pub endpoints: Endpoints,
}

/// 一份战绩页。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HistoryView {
    pub status: Status,
    pub query: Option<HistoryQuery>,
    /// 查到的人；写备注时用
    pub puuid: String,
    pub name: String,
    pub tag: String,
    pub source: Source,
    pub games: Arc<[GameRecord]>,
    /// 可能还有下一页
    pub more: bool,
    /// 只有查自己大区时有
    pub rank: Option<Rank>,
    pub note: Option<Note>,
}

/// 每条都是完整的一份，直接替换界面上旧的即可。
#[derive(Clone, Debug)]
pub enum Update {
    Draft(Arc<DraftView>),
    Loadout(Arc<LoadoutView>),
    Hall(Arc<HallView>),
    Players(Arc<PlayersView>),
    History(Arc<HistoryView>),
    /// 全部备注，键是 puuid。启动时先来一次
    Notes(Arc<HashMap<String, Note>>),
    /// 备注没存上，界面要保留用户输入的文字
    NoteFailed,
    /// 一行运行记录，不含玩家信息，可以直接写日志
    Trace(String),
}

enum Command {
    Client(Option<Box<(LcuHttp, Option<Region>)>>),
    Input(Box<Input>),
    Lane(i64, Option<Lane>),
    Loadout(Option<LoadoutQuery>),
    Hall(Option<i64>),
    History(Option<HistoryQuery>),
    Note { puuid: String, name: String, text: String },
}

/// 界面手里的把手。所有方法都立刻返回；丢掉它后台线程就结束。
pub struct Insights {
    commands: async_channel::Sender<Command>,
    last: Option<Input>,
}

impl Insights {
    pub fn spawn(config: Config) -> (Self, async_channel::Receiver<Update>) {
        let (commands, inbox) = async_channel::unbounded();
        let (out, updates) = async_channel::unbounded();
        std::thread::Builder::new()
            .name("insights".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("建立后台线程");
                runtime.block_on(Worker::new(config, out).run(inbox));
                // 正在进行的域名解析不等它
                runtime.shutdown_background();
            })
            .expect("建立后台线程");
        (Self { commands, last: None }, updates)
    }

    fn send(&self, command: Command) {
        let _ = self.commands.try_send(command);
    }

    /// 放进引擎的 `on_credentials` 回调里用，可以跨线程。
    pub fn link(&self) -> Link {
        Link(self.commands.downgrade())
    }

    /// 状态机每处理完一批消息就调用。没有相关变化时什么也不做。
    pub fn observe(&mut self, model: &Model) {
        let input = Input::read(model);
        if self.last.as_ref() != Some(&input) {
            self.last = Some(input.clone());
            self.send(Command::Input(input.into()));
        }
    }

    /// 用户手动改某个座位的分路，空表示恢复自动。换一局自动清掉。
    pub fn lane(&self, cell: i64, lane: Option<Lane>) {
        self.send(Command::Lane(cell, lane));
    }

    /// 看指定英雄的出装符文；空表示跟着自己当前的英雄、分路和对手走。
    pub fn loadout(&self, query: Option<LoadoutQuery>) {
        self.send(Command::Loadout(query));
    }

    /// 看指定英雄的海斗出装和强化；空表示跟着自己当前的英雄走。
    pub fn hall(&self, champion: Option<i64>) {
        self.send(Command::Hall(champion));
    }

    /// 打开、翻页或刷新战绩；空表示关掉，没取完的随即取消。
    pub fn history(&self, query: Option<HistoryQuery>) {
        self.send(Command::History(query));
    }

    /// 写备注，空文字表示删除。只存本机。
    pub fn note(&self, puuid: &str, name: &str, text: &str) {
        self.send(Command::Note { puuid: puuid.into(), name: name.into(), text: text.into() });
    }
}

/// 只用来通知客户端凭据变化。留着它不妨碍后台线程结束。
#[derive(Clone)]
pub struct Link(async_channel::WeakSender<Command>);

impl Link {
    /// 客户端连上、换端口或断开时调用。`region` 不知道就给空，会自己问客户端。
    pub fn client(&self, credentials: Option<&Credentials>, region: Option<Region>) {
        if let Some(commands) = self.0.upgrade() {
            let _ = commands.try_send(Command::Client(credentials.map(|c| Box::new((LcuHttp::new(c), region)))));
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Web(Web),
    Own(Own),
}

#[derive(Clone, Debug)]
enum Fact {
    Web(WebFact),
    Own(OwnFact),
}

#[derive(Default)]
struct Slot {
    fact: Option<Fact>,
    fault: Option<Fault>,
    fails: u32,
    /// 到这时该再取一次；空表示现在就要
    due: Option<Instant>,
}

struct Running {
    id: u64,
    abort: AbortHandle,
    since: Instant,
}

struct Report {
    id: u64,
    key: Key,
    /// 先交出来的旧数据，更新的还在路上
    early: bool,
    got: Got<Fact>,
}

/// 出现在这些阶段时玩家名单和出装要留着看。
fn playing(phase: Phase) -> bool {
    use Phase::*;
    matches!(phase, GameStart | InGame | Reconnect | WaitingForStats | PreEndOfGame | EndOfGame)
}

const FOREVER: Duration = Duration::from_secs(365 * 86_400);
/// 战绩、段位、熟练度在这段时间内不重复取。
const PLAYER_TTL: Duration = Duration::from_secs(600);
/// 进选人的头一会儿客户端自己最忙，先不去打扰。
const GRACE: Duration = Duration::from_millis(800);
/// 光标在英雄上扫过时不要每个都去取出装。
const SETTLE: Duration = Duration::from_millis(300);
const WEB_AT_ONCE: usize = 4;
const OWN_AT_ONCE: usize = 4;

struct Worker {
    out: async_channel::Sender<Update>,
    net: Arc<Net>,
    disk: Disk,
    opgg: Option<Origin>,
    qq: Option<Origin>,
    names: Option<Origin>,
    sgp: Option<Origin>,
    client: Option<Arc<Client>>,
    notes: Notes,

    input: Input,
    /// 大厅和选人时认出的模式，进游戏后沿用
    mode: Mode,
    lanes: HashMap<i64, Lane>,
    loadout: Option<LoadoutQuery>,
    /// 跟着自己走时最后看的，进游戏后沿用
    followed: Option<LoadoutQuery>,
    hall: Option<i64>,
    followed_hall: Option<i64>,
    history: Option<HistoryQuery>,
    draft_since: Option<Instant>,
    roster: Option<Arc<Live>>,

    slots: HashMap<Key, Slot>,
    running: HashMap<Key, Running>,
    wanted: HashMap<Key, Instant>,
    next_id: u64,
    reports: mpsc::UnboundedSender<Report>,
    inbox: Option<mpsc::UnboundedReceiver<Report>>,

    sent_draft: Arc<DraftView>,
    sent_loadout: Arc<LoadoutView>,
    sent_hall: Arc<HallView>,
    sent_players: Arc<PlayersView>,
    sent_history: Arc<HistoryView>,
}

impl Worker {
    fn new(config: Config, out: async_channel::Sender<Update>) -> Self {
        let (reports, inbox) = mpsc::unbounded_channel();
        let at = &config.endpoints;
        Self {
            net: Net::new().into(),
            disk: Disk(config.cache),
            opgg: Origin::parse(&at.opgg),
            qq: Origin::parse(&at.qq),
            names: Origin::parse(&at.names),
            sgp: at.sgp.as_deref().and_then(Origin::parse),
            client: None,
            notes: Notes::open(config.notes),
            input: Input::default(),
            mode: Mode::Other,
            lanes: HashMap::new(),
            loadout: None,
            followed: None,
            hall: None,
            followed_hall: None,
            history: None,
            draft_since: None,
            roster: None,
            slots: HashMap::new(),
            running: HashMap::new(),
            wanted: HashMap::new(),
            next_id: 0,
            reports,
            inbox: Some(inbox),
            sent_draft: Arc::default(),
            sent_loadout: Arc::default(),
            sent_hall: Arc::default(),
            sent_players: Arc::default(),
            sent_history: Arc::default(),
            out,
        }
    }

    async fn run(mut self, commands: async_channel::Receiver<Command>) {
        let mut inbox = self.inbox.take().expect("只运行一次");
        self.send_notes();
        loop {
            // 先算出能画的，再安排请求
            self.publish();
            let wake = self.plan().unwrap_or_else(|| Instant::now() + FOREVER);
            tokio::select! {
                command = commands.recv() => {
                    let Ok(command) = command else { return };
                    self.obey(command);
                    // 选人时消息成批来，合在一起只算一次
                    while let Ok(command) = commands.try_recv() {
                        self.obey(command);
                    }
                }
                Some(report) = inbox.recv() => {
                    self.accept(report);
                    while let Ok(report) = inbox.try_recv() {
                        self.accept(report);
                    }
                }
                _ = tokio::time::sleep_until(wake.into()) => {}
            }
        }
    }

    fn send(&self, update: Update) {
        let _ = self.out.try_send(update);
    }

    fn send_notes(&self) {
        self.send(Update::Notes(self.notes.all.clone().into()));
    }

    fn obey(&mut self, command: Command) {
        match command {
            Command::Client(client) => {
                self.client = client.map(|c| Arc::new(Client::new(c.0, c.1, self.sgp.clone())));
                // 可能换了账号，旧的玩家数据一条不留
                self.slots.retain(|key, _| matches!(key, Key::Web(_)));
                self.stop(|key| matches!(key, Key::Own(_)));
                self.roster = None;
            }
            Command::Input(input) => self.turn(*input),
            Command::Lane(cell, lane) => {
                match lane {
                    Some(lane) => self.lanes.insert(cell, lane),
                    None => self.lanes.remove(&cell),
                };
            }
            Command::Loadout(query) => self.loadout = query.filter(|q| q.champion > 0),
            Command::Hall(champion) => self.hall = champion.filter(|&c| c > 0),
            Command::History(query) => {
                // 再点一次就是刷新
                if let Some(key) = query.as_ref().map(|q| Key::Own(Own::Page(self.resolve(q)))) {
                    self.expire(|k| *k == key);
                }
                self.history = query;
            }
            Command::Note { puuid, name, text } => {
                if real_puuid(&puuid) && self.notes.set(&puuid, &name, &text) {
                    self.send_notes();
                } else {
                    self.send(Update::NoteFailed);
                }
            }
        }
    }

    /// 换了一份选人状态。
    fn turn(&mut self, input: Input) {
        let (was, now) = (self.input.draft.is_some(), input.draft.is_some());
        if now && !was {
            self.draft_since = Some(Instant::now());
            self.lanes.clear();
            (self.loadout, self.followed, self.hall, self.followed_hall, self.roster) = (None, None, None, None, None);
            let now = Instant::now();
            // 上一局的名单作废；玩家数据太旧的也重取
            self.slots.retain(|key, slot| match key {
                Key::Own(Own::Live) => false,
                Key::Own(_) => slot.due.is_some_and(|due| now < due),
                Key::Web(_) => true,
            });
        }
        if input.phase == Phase::EndOfGame && self.input.phase != Phase::EndOfGame {
            // 刚打完一局，正开着的战绩页要更新
            self.expire(|k| matches!(k, Key::Own(Own::Page(_))));
        }
        if !playing(input.phase) && !now {
            (self.roster, self.followed, self.followed_hall) = (None, None, None);
        }
        if input.mode != Mode::Other || !playing(input.phase) {
            self.mode = input.mode;
        }
        self.input = input;
    }

    fn expire(&mut self, which: impl Fn(&Key) -> bool) {
        self.slots.iter_mut().filter(|(k, _)| which(k)).for_each(|(_, slot)| slot.due = None);
    }

    fn stop(&mut self, which: impl Fn(&Key) -> bool) {
        self.running.retain(|key, run| {
            let stop = which(key);
            if stop {
                run.abort.abort();
            }
            !stop
        });
    }

    fn accept(&mut self, report: Report) {
        let Report { id, key, early, got } = report;
        // 取消之前已经在路上的结果，不要
        let Some(run) = self.running.get(&key).filter(|r| r.id == id) else { return };
        let took = run.since.elapsed().as_millis();
        if !early {
            self.running.remove(&key);
        }
        let slot = self.slots.entry(key.clone()).or_default();
        let (fact, fault) = match got {
            Ok((fact, fault)) => (Some(fact), fault),
            Err(fault) => (None, Some(fault)),
        };
        if early {
            // 已有更新的就不要倒退
            slot.fact = slot.fact.take().or(fact);
            return;
        }
        let after = match (&fault, &key, &fact) {
            (Some(_), ..) => {
                slot.fails += 1;
                Duration::from_secs([5, 15, 60][(slot.fails as usize - 1).min(2)])
            }
            // 名单还没齐，过一会儿再看
            (_, _, Some(Fact::Own(OwnFact::Live(live)))) if !live.complete() => Duration::from_secs(2),
            (_, Key::Web(web), _) => web.ttl(),
            (_, Key::Own(Own::Games(_) | Own::Rank(_) | Own::Mastery(_)), _) => PLAYER_TTL,
            _ => FOREVER,
        };
        if fault.is_none() {
            slot.fails = 0;
        }
        (slot.fault, slot.due) = (fault, Some(Instant::now() + after));
        let old = self.opgg_patch();
        let old_qq = self.qq_patches().to_vec();
        if fact.is_some() {
            self.slots.entry(key.clone()).or_default().fact = fact;
        }
        self.new_patch(old, old_qq);
        let what = match &key {
            Key::Web(web) => web.name(),
            Key::Own(Own::Live) => "对局名单".into(),
            Key::Own(Own::Games(_)) => "玩家战绩".into(),
            Key::Own(Own::Rank(_)) => "玩家段位".into(),
            Key::Own(Own::Mastery(_)) => "玩家熟练度".into(),
            Key::Own(Own::Page(_)) => "战绩页".into(),
        };
        let outcome = fault.map_or("好了".into(), |f| f.to_string());
        self.send(Update::Trace(format!("{what}：{outcome}，{took} 毫秒")));
    }

    /// 游戏版本换了，按旧版本取的都要重取，磁盘上的旧目录也清掉。
    fn new_patch(&mut self, old: Option<String>, old_qq: Vec<String>) {
        if let Some(patch) = self.opgg_patch().filter(|p| Some(p) != old.as_ref()) {
            if old.is_some() {
                self.expire(|k| matches!(k, Key::Web(w) if w.versioned() && !w.on_qq()));
            }
            self.disk.prune("opgg", &[patch]);
        }
        let patches = self.qq_patches().to_vec();
        if patches != old_qq {
            if !old_qq.is_empty() {
                self.expire(|k| matches!(k, Key::Web(w) if w.versioned() && w.on_qq()));
            }
            self.disk.prune("qq", &patches);
        }
    }

    fn resolve(&self, query: &HistoryQuery) -> HistoryQuery {
        let mut query = query.clone();
        if query.who == Who::Me && real_puuid(&self.input.me) {
            query.who = Who::Puuid(self.input.me.clone());
        }
        query
    }

    // ---- 已有的数据 ----

    fn web(&self, key: Web) -> Option<&WebFact> {
        match self.slots.get(&Key::Web(key))?.fact.as_ref()? {
            Fact::Web(fact) => Some(fact),
            Fact::Own(_) => None,
        }
    }

    fn own(&self, key: Own) -> Option<&OwnFact> {
        match self.slots.get(&Key::Own(key))?.fact.as_ref()? {
            Fact::Own(fact) => Some(fact),
            Fact::Web(_) => None,
        }
    }

    fn opgg_patch(&self) -> Option<String> {
        match self.web(Web::Ranked)? {
            WebFact::Ranked(r) => Some(r.patch.clone()),
            _ => None,
        }
    }

    fn qq_patches(&self) -> &[String] {
        match self.web(Web::Patches) {
            Some(WebFact::Patches(p)) => p,
            _ => &[],
        }
    }

    fn state(&self, key: Key) -> Status {
        let offline = self.client.is_none() && matches!(key, Key::Own(_));
        match self.slots.get(&key) {
            Some(Slot { fact: Some(_), fault: None, .. }) => Status::Ready,
            Some(Slot { fact: Some(_), fault: Some(fault), .. }) => Status::Stale(*fault),
            _ if offline => Status::Failed(Fault::NoClient),
            Some(Slot { fault: Some(fault), .. }) => Status::Failed(*fault),
            _ => Status::Loading,
        }
    }

    fn web_state(&self, key: Web) -> Status {
        // 版本都没拿到，就不会去取它
        if key.versioned() {
            let root = if key.on_qq() { Web::Patches } else { Web::Ranked };
            if let failed @ Status::Failed(_) = self.state(Key::Web(root)) {
                return failed;
            }
        }
        self.state(Key::Web(key))
    }

    // ---- 需要什么 ----

    fn lineup(&self) -> Option<(&Draft, &Ranked, Lineup)> {
        let draft = self.input.draft.as_ref().filter(|_| self.mode == Mode::Rift)?;
        let Some(WebFact::Ranked(ranked)) = self.web(Web::Ranked) else { return None };
        Some((draft, ranked, Lineup::new(draft, &self.lanes, ranked)))
    }

    fn follow(&mut self) {
        let Some(draft) = &self.input.draft else { return };
        if let Some(me) = draft.allies.iter().find(|m| m.me).filter(|m| m.champion > 0) {
            self.followed_hall = Some(me.champion);
        }
        if let Some((draft, _, lineup)) = self.lineup()
            && let Some(at) = draft.allies.iter().position(|m| m.me)
            && let Some((lane, _)) = lineup.allies[at]
            && draft.allies[at].champion > 0
        {
            let versus = lineup.foes(draft).iter().find(|f| f.1 == lane).map(|f| f.0);
            self.followed = Some(LoadoutQuery { champion: draft.allies[at].champion, lane, versus });
        }
    }

    fn loadout_query(&self) -> Option<LoadoutQuery> {
        self.loadout.or(self.followed)
    }

    fn hall_focus(&self) -> Option<i64> {
        self.hall.or(self.followed_hall.filter(|_| self.mode == Mode::Kiwi))
    }

    /// 从急到缓。
    fn needs(&self) -> Vec<Key> {
        let mut web = Vec::new();
        let mut own = Vec::new();
        let loadout = self.loadout_query();
        let builds = |q: LoadoutQuery| {
            let build = |versus| Web::Build { champion: q.champion, lane: q.lane, versus };
            std::iter::once(build(None)).chain(q.versus.map(|foe| build(Some(foe))))
        };
        match self.mode {
            Mode::Rift => {
                web.push(Web::Ranked);
                if let Some((draft, _, lineup)) = self.lineup() {
                    web.extend(lineup.foes(draft).into_iter().map(|(foe, lane)| Web::Counters(foe, lane)));
                }
                web.extend(loadout.into_iter().flat_map(builds));
                web.extend([Web::Patches, Web::Tiers]);
            }
            Mode::Aram => web.push(Web::Aram),
            Mode::Kiwi => web.extend([Web::Patches, Web::KiwiHeroes, Web::KiwiNames]),
            Mode::Other => {}
        }
        if loadout.is_some() && self.mode != Mode::Rift {
            web.push(Web::Ranked);
            web.extend(loadout.into_iter().flat_map(builds));
        }
        if let Some(c) = self.hall_focus() {
            web.extend([Web::Patches, Web::KiwiHeroes, Web::KiwiNames]);
            web.extend([Web::KiwiAugments(c), Web::KiwiCore(c), Web::KiwiItems(c), Web::KiwiSpells(c)]);
        }
        if self.opgg_patch().is_none() {
            web.retain(|w| !w.versioned() || w.on_qq());
        }
        if self.qq_patches().is_empty() {
            web.retain(|w| !w.versioned() || !w.on_qq());
        }

        if let Some(query) = &self.history {
            let query = self.resolve(query);
            if query.who != Who::Me {
                if let Some(OwnFact::Page(page)) = self.own(Own::Page(query.clone()))
                    && page.home
                {
                    own.push(Own::Rank(page.puuid.clone()));
                }
                own.insert(0, Own::Page(query));
            }
        }
        if playing(self.input.phase) && self.input.draft.is_none() {
            own.push(Own::Live);
        }
        let people = self.people();
        own.extend(people.iter().map(|p| Own::Games(p.clone())));
        own.extend(people.iter().flat_map(|p| [Own::Rank(p.clone()), Own::Mastery(p.clone())]));

        let mut seen = HashSet::new();
        web.into_iter().map(Key::Web).chain(own.into_iter().map(Key::Own)).filter(|k| seen.insert(k.clone())).collect()
    }

    /// 要查近况的人：队友在前，自己最后。
    fn people(&self) -> Vec<String> {
        let mut people: Vec<String> = match (&self.input.draft, &self.roster) {
            (Some(draft), _) => draft.allies.iter().map(|m| m.puuid.clone()).collect(),
            (None, Some(live)) => {
                let mine = usize::from(live.teams[1].iter().any(|p| p.puuid == self.input.me));
                // 队友多半在选人时已经查过，对面的先来
                live.teams[1 - mine].iter().chain(&live.teams[mine]).map(|p| p.puuid.clone()).collect()
            }
            _ => Vec::new(),
        };
        people.retain(|p| real_puuid(p));
        people.sort_by_key(|p| *p == self.input.me);
        people
    }

    /// 取消不要的，补上要的。返回最早该再看一次的时间。
    fn plan(&mut self) -> Option<Instant> {
        self.follow();
        let needs = self.needs();
        let set: HashSet<&Key> = needs.iter().collect();
        self.stop(|key| !set.contains(key));
        self.wanted.retain(|key, _| set.contains(key));

        let now = Instant::now();
        let mut wake: Option<Instant> = None;
        let mut later = |at: Instant| wake = Some(wake.map_or(at, |w: Instant| w.min(at)));
        let busy = self.input.draft.as_ref().is_some_and(|d| d.my_turn);
        let quiet = self.draft_since.filter(|_| self.input.draft.is_some()).map(|at| at + GRACE).filter(|&at| now < at);
        let mut load = [0, 0];
        self.running.keys().for_each(|k| load[usize::from(matches!(k, Key::Own(_)))] += 1);
        // 轮到自己操作时客户端要专心处理选人，查别人的先慢下来
        let room = [WEB_AT_ONCE, if busy { 1 } else { OWN_AT_ONCE }];

        for key in needs {
            let since = *self.wanted.entry(key.clone()).or_insert(now);
            if self.running.contains_key(&key) {
                continue;
            }
            let mine = matches!(key, Key::Own(_));
            let mut at = self.slots.get(&key).and_then(|s| s.due).unwrap_or(now);
            if matches!(
                key,
                Key::Web(Web::Build { .. } | Web::KiwiAugments(_) | Web::KiwiCore(_) | Web::KiwiItems(_) | Web::KiwiSpells(_))
            ) {
                at = at.max(since + SETTLE);
            }
            if mine {
                if self.client.is_none() {
                    continue;
                }
                at = at.max(quiet.unwrap_or(at));
            }
            if at > now {
                later(at);
            } else if load[usize::from(mine)] < room[usize::from(mine)] {
                load[usize::from(mine)] += 1;
                self.start(key);
            }
        }
        wake
    }

    fn start(&mut self, key: Key) {
        self.next_id += 1;
        let (id, reports, net) = (self.next_id, self.reports.clone(), self.net.clone());
        let task = match &key {
            Key::Web(web) => {
                let (disk, web) = (self.disk.clone(), web.clone());
                let origin = match &web {
                    Web::KiwiNames => self.names.clone(),
                    w if w.on_qq() => self.qq.clone(),
                    _ => self.opgg.clone(),
                };
                let patches = if web.on_qq() { self.qq_patches().to_vec() } else { self.opgg_patch().into_iter().collect() };
                tokio::spawn(async move {
                    let tell = |early, got: Got<WebFact>| {
                        let got = got.map(|(fact, fault)| (Fact::Web(fact), fault));
                        let _ = reports.send(Report { id, key: Key::Web(web.clone()), early, got });
                    };
                    let early = |fact| tell(true, Ok((fact, None)));
                    let got = web::fetch(&net, &disk, origin.as_ref(), &web, &patches, early).await;
                    tell(false, got);
                })
            }
            Key::Own(own) => {
                let Some(client) = self.client.clone() else { return };
                let own = own.clone();
                tokio::spawn(async move {
                    let got = client.fetch(&net, &own).await.map(|fact| (Fact::Own(fact), None));
                    let _ = reports.send(Report { id, key: Key::Own(own), early: false, got });
                })
            }
        };
        self.running.insert(key, Running { id, abort: task.abort_handle(), since: Instant::now() });
    }

    // ---- 送给界面 ----

    fn publish(&mut self) {
        self.follow();
        if playing(self.input.phase)
            && self.input.draft.is_none()
            && let Some(OwnFact::Live(live)) = self.own(Own::Live)
            && live.teams.iter().any(|t| !t.is_empty())
        {
            self.roster = Some(live.clone());
        }
        macro_rules! send {
            ($sent:ident, $kind:ident, $view:expr) => {
                let view = $view;
                if *self.$sent != view {
                    self.$sent = Arc::new(view);
                    self.send(Update::$kind(self.$sent.clone()));
                }
            };
        }
        send!(sent_draft, Draft, self.draft_view());
        send!(sent_loadout, Loadout, self.loadout_view());
        send!(sent_hall, Hall, self.hall_view());
        send!(sent_players, Players, self.players_view());
        send!(sent_history, History, self.history_view());
    }

    fn draft_view(&self) -> DraftView {
        if self.input.draft.is_none() || self.mode != Mode::Rift {
            return DraftView::default();
        }
        let status = self.web_state(Web::Ranked);
        let Some((draft, ranked, lineup)) = self.lineup() else { return DraftView { status, ..Default::default() } };
        let mut matchups = HashMap::new();
        let mut trouble = None;
        for foe in lineup.foes(draft) {
            let key = Web::Counters(foe.0, foe.1);
            if let Some(WebFact::Counters(table)) = self.web(key.clone()) {
                matchups.insert(foe, table.clone());
            }
            if let Status::Failed(fault) | Status::Stale(fault) = self.web_state(key) {
                trouble = Some(fault);
            }
        }
        let cn = match self.web(Web::Tiers) {
            Some(WebFact::Tiers(tiers)) => Some(&**tiers),
            _ => None,
        };
        let status = trouble.map_or(status, Status::Stale);
        DraftView { status, ..draft::compute(draft, &lineup, ranked, &matchups, cn) }
    }

    fn loadout_view(&self) -> LoadoutView {
        let Some(query) = self.loadout_query() else { return LoadoutView::default() };
        let key = |versus| Web::Build { champion: query.champion, lane: query.lane, versus };
        let get = |versus| match self.web(key(versus)) {
            Some(WebFact::Build(build)) => Some(build.clone()),
            _ => None,
        };
        let status = self.web_state(key(None));
        let Some(general) = get(None) else { return LoadoutView { status, query: Some(query), ..Default::default() } };
        // 对位数据没到之前先画通用的
        let status = match query.versus.map(|foe| self.web_state(key(Some(foe)))) {
            Some(Status::Failed(fault) | Status::Stale(fault)) => Status::Stale(fault),
            Some(Status::Loading) => Status::Loading,
            _ => status,
        };
        let versus = query.versus.and_then(|foe| get(Some(foe)));
        LoadoutView { status, ..compare(query, &general, versus.as_deref()) }
    }

    fn hall_view(&self) -> HallView {
        let (mode, key) = match self.mode {
            Mode::Kiwi => (HallMode::Kiwi, Web::KiwiHeroes),
            Mode::Aram => (HallMode::Aram, Web::Aram),
            _ if self.hall.is_some() => (HallMode::Kiwi, Web::KiwiHeroes),
            _ => return HallView::default(),
        };
        let status = self.web_state(key.clone());
        let heroes = match self.web(key) {
            Some(WebFact::Heroes(heroes)) => heroes.clone(),
            _ => Arc::new(Heroes::default()),
        };
        let build = self.hall_focus().filter(|_| mode == HallMode::Kiwi).map(|champion| self.hall_build(champion));
        HallView { status, mode: Some(mode), patch: heroes.patch.clone(), rates: heroes.rates.clone(), build }
    }

    fn hall_build(&self, champion: i64) -> HallBuild {
        let picks = |key| match self.web(key) {
            Some(WebFact::Picks(picks)) => Some(&picks[..]),
            _ => None,
        };
        let core = match self.web(Web::KiwiCore(champion)) {
            Some(WebFact::Core(core)) => Some(&**core),
            _ => None,
        };
        let augments = match self.web(Web::KiwiAugments(champion)) {
            Some(WebFact::Augments(list)) => Some(&list[..]),
            _ => None,
        };
        let names = match self.web(Web::KiwiNames) {
            Some(WebFact::Names(names)) => Some(&**names),
            _ => None,
        };
        let parts = [Web::KiwiAugments(champion), Web::KiwiCore(champion), Web::KiwiItems(champion), Web::KiwiSpells(champion)];
        let states = parts.map(|key| self.web_state(key));
        let fault = states.iter().find_map(|s| match s {
            Status::Failed(fault) | Status::Stale(fault) => Some(*fault),
            _ => None,
        });
        let any = states.iter().any(|s| matches!(s, Status::Ready | Status::Stale(_)));
        let status = match fault {
            Some(fault) if any => Status::Stale(fault),
            Some(fault) => Status::Failed(fault),
            None if states.contains(&Status::Loading) => Status::Loading,
            None => Status::Ready,
        };
        let build =
            HallBuild::new(champion, core, picks(Web::KiwiItems(champion)), picks(Web::KiwiSpells(champion)), augments, names);
        HallBuild { status, ..build }
    }

    fn card(&self, puuid: &str, champion: i64) -> PlayerCard {
        let mut card = PlayerCard {
            puuid: puuid.into(),
            champion,
            me: !puuid.is_empty() && puuid == self.input.me,
            hidden: !real_puuid(puuid),
            ..Default::default()
        };
        if card.hidden {
            return card;
        }
        card.note = self.notes.all.get(puuid).cloned();
        card.status = self.state(Key::Own(Own::Games(puuid.into())));
        if let Some(OwnFact::Rank(rank)) = self.own(Own::Rank(puuid.into())) {
            card.rank = Some((**rank).clone());
        }
        let mastery = match self.own(Own::Mastery(puuid.into())) {
            Some(OwnFact::Mastery(list)) => &list[..],
            _ => &[],
        };
        let games = match self.own(Own::Games(puuid.into())) {
            Some(OwnFact::Games(games, source)) => {
                card.source = *source;
                &games[..]
            }
            _ => &[],
        };
        card.fill(games, mastery);
        card
    }

    fn players_view(&self) -> PlayersView {
        let mut sure = vec![self.input.lobby.clone()];
        let mut view = PlayersView::default();
        if let Some(draft) = &self.input.draft {
            let card = |m: &crate::input::Member| {
                let mut card = self.card(&m.puuid, m.champion);
                (card.cell, card.me) = (Some(m.cell), m.me);
                if !m.name.is_empty() {
                    (card.name, card.tag) = (m.name.clone(), m.tag.clone());
                }
                card
            };
            view.allies = draft.allies.iter().map(card).collect();
        } else if let Some(live) = &self.roster {
            let mine = usize::from(live.teams[1].iter().any(|p| p.puuid == self.input.me));
            let team = |i: usize| live.teams[i].iter().map(|p| self.card(&p.puuid, p.champion_id)).collect();
            (view.allies, view.enemies) = (team(mine), team(1 - mine));
            for side in &live.teams {
                let mut groups: HashMap<i64, Vec<String>> = HashMap::new();
                for p in side.iter().filter(|p| p.team_participant_id > 0 && real_puuid(&p.puuid)) {
                    groups.entry(p.team_participant_id).or_default().push(p.puuid.clone());
                }
                sure.extend(groups.into_values());
            }
        } else {
            return view;
        }
        let ids = |cards: &[PlayerCard]| -> Vec<String> { cards.iter().filter(|c| !c.hidden).map(|c| c.puuid.clone()).collect() };
        let teams = [ids(&view.allies), ids(&view.enemies)];
        let games: Vec<&GameRecord> = teams
            .iter()
            .flatten()
            .filter_map(|p| match self.own(Own::Games(p.clone())) {
                Some(OwnFact::Games(games, _)) => Some(games.iter()),
                _ => None,
            })
            .flatten()
            .collect();
        let found = parties([&teams[0], &teams[1]], &sure, &games);
        for card in view.allies.iter_mut().chain(&mut view.enemies) {
            card.party = found.get(&card.puuid).copied();
        }
        view
    }

    fn history_view(&self) -> HistoryView {
        let Some(query) = &self.history else { return HistoryView::default() };
        let key = Own::Page(self.resolve(query));
        let mut view =
            HistoryView { status: self.state(Key::Own(key.clone())), query: Some(query.clone()), ..Default::default() };
        if let Some(OwnFact::Page(page)) = self.own(key) {
            view.puuid = page.puuid.clone();
            (view.name, view.tag) = (page.name.clone(), page.tag.clone());
            (view.source, view.games, view.more) = (page.source, page.games.clone(), page.more);
            view.note = self.notes.all.get(&page.puuid).cloned();
            if let Some(OwnFact::Rank(rank)) = self.own(Own::Rank(page.puuid.clone())).filter(|_| page.home) {
                view.rank = Some((**rank).clone());
            }
        }
        view
    }
}
