use std::collections::HashMap;

use lcu::{
    EngineEvent, HttpError, Method,
    json::{parse, parse_list},
    types::*,
    ws::EventKind,
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::{
    Millis,
    champ::{Board, Stage, SwapKind, deadline},
    deal::{DEAL_BIT, Deal, DealKind},
    goods::{self, Goods, Section},
    ops::{OpKey, OpState, Ops},
    runes::RuneDraft,
    ux::{UxGuard, UxMode},
};

pub mod uri {
    pub const PHASE: &str = "/lol-gameflow/v1/gameflow-phase";
    pub const ME: &str = "/lol-summoner/v1/current-summoner";
    pub const LOBBY: &str = "/lol-lobby/v2/lobby";
    pub const INVITES: &str = "/lol-lobby/v2/received-invitations";
    pub const SEARCH: &str = "/lol-matchmaking/v1/search";
    pub const READY: &str = "/lol-matchmaking/v1/ready-check";
    pub const SESSION: &str = "/lol-champ-select/v1/session";
    pub const PICKABLE: &str = "/lol-champ-select/v1/pickable-champion-ids";
    pub const BANNABLE: &str = "/lol-champ-select/v1/bannable-champion-ids";
    pub const SKINS: &str = "/lol-champ-select/v1/skin-carousel-skins";
    pub const FRIENDS: &str = "/lol-chat/v1/friends";
    pub const CONVERSATIONS: &str = "/lol-chat/v1/conversations";
    pub const CHAT_ME: &str = "/lol-chat/v1/me";
    pub const RANKED: &str = "/lol-ranked/v1/current-ranked-stats";
    pub const LP_CHANGE: &str = "/lol-ranked/v1/current-lp-change-notification";
    pub const PAGES: &str = "/lol-perks/v1/pages";
    pub const PERK_INVENTORY: &str = "/lol-perks/v1/inventory";
    pub const QUEUES: &str = "/lol-game-queues/v1/queues";
    pub const EOG: &str = "/lol-end-of-game/v1/eog-stats-block";
    pub const HONOR_STEP: &str = "/lol-pre-end-of-game/v1/currentSequenceEvent";
    pub const HISTORY: &str = "/lol-match-history/v1/products/lol/current-summoner/matches?begIndex=0&endIndex=19";
    pub const CHAMPIONS: &str = "/lol-game-data/assets/v1/champion-summary.json";
    pub const SPELLS: &str = "/lol-game-data/assets/v1/summoner-spells.json";
    pub const PERKS: &str = "/lol-game-data/assets/v1/perks.json";
    pub const STYLES: &str = "/lol-game-data/assets/v1/perkstyles.json";
    pub const ITEMS: &str = "/lol-game-data/assets/v1/items.json";
    pub const GAME: &str = "/lol-match-history/v1/games/";
    pub const SUMMONER: &str = "/lol-summoner/v1/summoners/";
}

/// 事件流里只解析这些前缀，其余直接丢弃。
pub fn wanted(u: &str) -> bool {
    const PREFIXES: [&str; 13] = [
        uri::PHASE,
        uri::ME,
        uri::LOBBY,
        uri::INVITES,
        uri::SEARCH,
        uri::READY,
        uri::FRIENDS,
        uri::CONVERSATIONS,
        uri::CHAT_ME,
        uri::RANKED,
        uri::LP_CHANGE,
        uri::EOG,
        uri::HONOR_STEP,
    ];
    const EXACT: [&str; 11] = [
        uri::SESSION,
        uri::PICKABLE,
        uri::BANNABLE,
        uri::SKINS,
        uri::PAGES,
        uri::PERK_INVENTORY,
        goods::uri::LOOT,
        goods::uri::MISSIONS,
        goods::uri::GRANTS_PUSH,
        goods::uri::EVENTS,
        goods::uri::WALLET_PUSH,
    ];
    EXACT.contains(&u) || PREFIXES.iter().any(|p| u.starts_with(p))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    None,
    Lobby,
    Matchmaking,
    ReadyCheck,
    ChampSelect,
    GameStart,
    InGame,
    Reconnect,
    WaitingForStats,
    PreEndOfGame,
    EndOfGame,
    Failed,
    Other,
}

impl Phase {
    fn parse(s: &str) -> Self {
        match s {
            "None" => Phase::None,
            "Lobby" => Phase::Lobby,
            "Matchmaking" => Phase::Matchmaking,
            "ReadyCheck" => Phase::ReadyCheck,
            "ChampSelect" => Phase::ChampSelect,
            "GameStart" => Phase::GameStart,
            "InProgress" | "WatchInProgress" => Phase::InGame,
            "Reconnect" => Phase::Reconnect,
            "WaitingForStats" => Phase::WaitingForStats,
            "PreEndOfGame" => Phase::PreEndOfGame,
            "EndOfGame" => Phase::EndOfGame,
            "FailedToLaunch" | "TerminatedInError" => Phase::Failed,
            _ => Phase::Other,
        }
    }

    pub fn in_game(self) -> bool {
        matches!(self, Phase::GameStart | Phase::InGame)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Fetch {
        uri: String,
        rev: u64,
    },
    Send {
        op: u64,
        method: Method,
        path: String,
        body: Option<Value>,
    },
    /// 检测官方界面的间隔（毫秒）
    Poll(u64),
    /// 游戏已拉起：关掉窗口，缩到托盘
    Hide,
    /// 需要用户看到：重新打开并提到前台
    Show,
}

/// 界面能发起的全部动作。没有任何一个会自动触发。
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    TakeOver,
    HandBack,
    CreateQueue(i64),
    /// 自定义房间，参数为是否征召（有禁用环节）
    CreateCustom {
        draft: bool,
    },
    StartCustom,
    LeaveLobby,
    Positions(String, String),
    StartSearch,
    CancelSearch,
    Accept,
    Decline,
    Hover(i64),
    Lock,
    Swap {
        kind: SwapKind,
        id: i64,
        verb: &'static str,
    },
    Bench(i64),
    Spell {
        slot: usize,
        id: i64,
    },
    Skin(i64),
    SelectPage(i64),
    SavePage(RuneDraft),
    DeletePage(i64),
    Dodge,
    Chat {
        conversation: String,
        body: String,
    },
    OpenChat(String),
    CloseChat,
    InviteFriend(i64),
    AnswerInvite {
        id: String,
        accept: bool,
    },
    Kick(i64),
    SkipHonor,
    PlayAgain,
    Reconnect,
    LoadHistory,
    OpenGame(i64),
    DismissToast(u64),
    /// 打开战利品、任务或商城页时读取
    Load(Section),
    LoadRecipes(String),
    LoadTrack(String),
    /// 准备一笔不可撤销的操作，先出确认单
    Prepare(DealKind),
    /// 在确认单上点了确认
    Commit,
    CloseDeal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub kind: ToastKind,
    pub text: String,
    pub until: Millis,
}

#[derive(Default)]
pub struct Model {
    pub connected: bool,
    pub ever_connected: bool,
    pub client_running: bool,
    pub ux_running: bool,
    pub ux_unreadable: bool,
    pub ux: UxGuard,

    pub phase: Phase,
    pub me: Option<Summoner>,
    pub lobby: Option<Lobby>,
    pub invites: Vec<ReceivedInvitation>,
    pub search: Option<Search>,
    /// 收到排队信息的时刻，用来本地推算已等待时间和惩罚剩余
    pub search_at: Millis,
    pub ready: Option<ReadyCheck>,
    pub ready_at: Millis,
    ready_seq: u64,

    pub session: Option<ChampSelectSession>,
    pub board: Option<Board>,
    /// 当前阶段截止时刻与总时长
    pub deadline: Option<Millis>,
    pub phase_total: Millis,
    pub pickable: Vec<i64>,
    pub bannable: Vec<i64>,
    pub skins: Vec<CarouselSkin>,
    /// 用户点了但后台还没确认的英雄：(动作编号, 英雄)
    pub hover: Option<(i64, i64)>,
    hover_op: Option<u64>,
    hover_next: Option<(i64, i64)>,

    pub friends: Vec<Friend>,
    pub conversations: Vec<Conversation>,
    pub messages: HashMap<String, Vec<ChatMessage>>,
    pub unread: HashMap<String, usize>,
    pub open_chat: Option<String>,
    pub chat_me: Option<ChatMe>,
    pub ranked: RankedStats,
    pub lp_change: Option<LpChange>,
    pub pages: Vec<PerkPage>,
    pub can_add_page: bool,
    pub queues: Vec<Queue>,
    pub eog: Option<EndOfGame>,
    pub honor_step: Option<String>,
    pub history: Option<Vec<Game>>,
    pub history_error: Option<String>,
    pub games: HashMap<i64, Game>,
    pub summoners: HashMap<i64, Summoner>,

    pub champions: HashMap<i64, Champion>,
    pub spells: HashMap<i64, SummonerSpell>,
    pub perks: HashMap<i64, Perk>,
    pub styles: Vec<PerkStyle>,
    pub items: HashMap<i64, Item>,

    pub goods: Goods,
    pub deal: Option<Deal>,
    pub(crate) deal_seq: u64,
    /// 做完一笔后再刷新一次的时刻
    pub(crate) goods_again: Option<Millis>,
    /// 墙上时间减单调时钟，判断限时折扣用
    epoch_offset: f64,

    pub ops: Ops,
    pub toasts: Vec<Toast>,
    next_toast: u64,
    chat_seq: u64,
    revs: HashMap<String, u64>,
    recheck_at: Millis,
    /// 静态数据没取到时重试的时刻
    static_retry: Option<Millis>,
}

pub(crate) type Effects = Vec<Effect>;

const TOAST_MS: Millis = 4_500;
const ERROR_MS: Millis = 9_000;
const RECHECK_MS: Millis = 1_000;
const STATIC: [&str; 7] = [uri::CHAMPIONS, uri::SPELLS, uri::PERKS, uri::STYLES, uri::ITEMS, uri::QUEUES, lcu::slim::SKINS];

impl Model {
    // ---------------------------------------------------------------- 输入

    pub fn on_event(&mut self, event: EngineEvent, now: Millis, epoch_ms: f64) -> Effects {
        let mut fx = Vec::new();
        self.epoch_offset = epoch_ms - now as f64;
        match event {
            EngineEvent::Probe(p) => {
                self.client_running = p.client_pid.is_some();
                self.ux_running = p.ux_running;
                self.ux_unreadable = p.ux_unreadable;
                self.guard_ux(now, &mut fx);
            }
            EngineEvent::Connected { .. } => {
                self.connected = true;
                self.ever_connected = true;
                for u in [
                    uri::PHASE,
                    uri::ME,
                    uri::LOBBY,
                    uri::INVITES,
                    uri::SEARCH,
                    uri::READY,
                    uri::SESSION,
                    uri::FRIENDS,
                    uri::CONVERSATIONS,
                    uri::CHAT_ME,
                    uri::RANKED,
                    uri::PAGES,
                    uri::PERK_INVENTORY,
                    uri::EOG,
                ] {
                    self.fetch(u, &mut fx);
                }
                self.fetch_static(&mut fx);
            }
            EngineEvent::Disconnected => self.reset_live(),
            EngineEvent::Pushed(e) => {
                *self.revs.entry(e.uri.clone()).or_default() += 1;
                let data = (e.kind != EventKind::Delete).then_some(e.data);
                self.resource(&e.uri, data, now, epoch_ms, false, &mut fx);
                self.deal_seen(&e.uri, true, now, &mut fx);
            }
            EngineEvent::Fetched { uri, rev, result } => {
                // 读取期间已经有更新的推送到达，这份结果就是旧的。
                if self.revs.get(&uri).copied().unwrap_or(0) != rev {
                    return fx;
                }
                let ok = result.is_ok();
                match result {
                    Ok(value) => self.resource(&uri, Some(value), now, epoch_ms, true, &mut fx),
                    Err(HttpError::Status { status: 404, .. }) => self.resource(&uri, None, now, epoch_ms, true, &mut fx),
                    Err(e) if uri == uri::HISTORY => self.history_error = Some(e.to_string()),
                    Err(e) if uri.starts_with(uri::GAME) => self.error(format!("对局详情读取失败：{e}"), now),
                    Err(_) if STATIC.contains(&uri.as_str()) => self.static_retry = Some(now + 2_000),
                    Err(e) => self.goods_failed(&uri, e.to_string()),
                }
                self.deal_seen(&uri, ok, now, &mut fx);
            }
            EngineEvent::Sent { op, result } => self.sent(op, result, now, &mut fx),
            EngineEvent::Asset { .. } => {}
        }
        fx
    }

    /// 定时器。没有事情要等的时候 [`Model::next_wake`] 返回 `None`，程序完全静止。
    pub fn tick(&mut self, now: Millis) -> Effects {
        let mut fx = Vec::new();
        self.toasts.retain(|t| t.until > now);
        self.guard_ux(now, &mut fx);
        if self.connected && now >= self.recheck_at && self.ops.checking().next().is_some() {
            self.recheck(now, &mut fx);
        }
        self.deal_tick(now, &mut fx);
        if self.connected && self.static_retry.is_some_and(|t| now >= t) {
            self.static_retry = None;
            self.fetch_static(&mut fx);
        }
        fx
    }

    pub fn next_wake(&self, now: Millis) -> Option<Millis> {
        let toast = self.toasts.iter().map(|t| t.until).min();
        let check = self.ops.checking().next().map(|_| self.recheck_at.max(now + 50));
        let ux = if self.connected { self.ux.next_check(now) } else { None };
        [toast, check, ux, self.static_retry, self.deal_wake(now)].into_iter().flatten().min()
    }

    // ---------------------------------------------------------------- 资源

    /// 让这个地址之前在途的读取全部作废。
    pub(crate) fn bump(&mut self, uri: &str) {
        *self.revs.entry(uri.into()).or_default() += 1;
    }

    pub(crate) fn epoch(&self, now: Millis) -> f64 {
        now as f64 + self.epoch_offset
    }

    pub(crate) fn fetch(&self, uri: &str, fx: &mut Effects) {
        let rev = self.revs.get(uri).copied().unwrap_or(0);
        fx.push(Effect::Fetch { uri: uri.into(), rev });
    }

    fn fetch_static(&self, fx: &mut Effects) {
        let missing = [
            self.champions.is_empty(),
            self.spells.is_empty(),
            self.perks.is_empty(),
            self.styles.is_empty(),
            self.items.is_empty(),
            self.queues.is_empty(),
            !self.goods.art.keys().any(|k| k.starts_with("skin:")),
        ];
        for (u, _) in STATIC.iter().zip(missing).filter(|(_, m)| *m) {
            self.fetch(u, fx);
        }
    }

    fn resource(&mut self, u: &str, mut data: Option<Value>, now: Millis, epoch_ms: f64, fetched: bool, fx: &mut Effects) {
        if self.goods_resource(u, &mut data, fetched, now, fx) {
            return;
        }
        match u {
            uri::PHASE => {
                let phase = data.as_ref().and_then(Value::as_str).map_or(Phase::None, Phase::parse);
                self.set_phase(phase, now, fx);
            }
            uri::ME => {
                self.me = self.take(data, now);
                if self.me.is_some() && self.ux.mode == UxMode::Pending {
                    // 能读到召唤师说明已登录完成，这时接管才安全。
                    self.ux.take_over();
                    self.guard_ux(now, fx);
                }
            }
            uri::LOBBY => {
                self.lobby = self.take(data, now);
                let ids = self
                    .lobby
                    .iter()
                    .flat_map(|l| l.members.iter().chain(&l.game_config.custom_team100).chain(&l.game_config.custom_team200));
                let ids: Vec<i64> = ids.filter(|m| !m.is_bot).map(|m| m.summoner_id).collect();
                self.need_summoners(&ids, fx);
            }
            uri::INVITES => {
                let had = self.invites.len();
                self.invites = parse_list(data.unwrap_or_default());
                self.invites.retain(|i| i.state == "Pending");
                let ids: Vec<i64> = self.invites.iter().map(|i| i.from_summoner_id).collect();
                self.need_summoners(&ids, fx);
                if !fetched && self.invites.len() > had && !self.phase.in_game() {
                    fx.push(Effect::Show);
                }
            }
            uri::SEARCH => {
                self.search = self.take(data, now);
                self.search_at = now;
            }
            uri::READY => self.set_ready(data, now, fetched, fx),
            uri::SESSION => self.set_session(data, now, epoch_ms, fetched, fx),
            uri::PICKABLE => self.pickable = ids(data),
            uri::BANNABLE => self.bannable = ids(data),
            uri::SKINS => self.skins = parse_list(data.unwrap_or_default()),
            uri::FRIENDS => self.friends = parse_list(data.unwrap_or_default()),
            uri::CONVERSATIONS => {
                self.conversations = parse_list(data.unwrap_or_default());
                self.fetch_room(fx);
            }
            uri::CHAT_ME => self.chat_me = self.take(data, now),
            uri::RANKED => self.ranked = self.take(data, now).unwrap_or_default(),
            uri::LP_CHANGE => self.lp_change = self.take(data, now),
            uri::PAGES => {
                self.pages = parse_list(data.unwrap_or_default());
                self.pages.sort_by_key(|p| p.order);
            }
            uri::PERK_INVENTORY => {
                self.can_add_page = self.take::<PerkInventory>(data, now).is_some_and(|i| i.can_add_custom_page)
            }
            uri::EOG => self.eog = self.take::<EndOfGame>(data, now).filter(|e| e.game_id > 0),
            uri::HONOR_STEP => {
                self.honor_step = self.take::<PreEndOfGameStep>(data, now).map(|s| s.name).filter(|n| !n.is_empty())
            }
            uri::HISTORY => {
                self.history_error = None;
                self.history = self.take::<MatchHistory>(data, now).map(|h| {
                    let mut games = h.games.games;
                    games.sort_by_key(|g| std::cmp::Reverse(g.game_creation));
                    games
                });
            }
            uri::QUEUES => {
                self.queues = parse_list(data.unwrap_or_default());
            }
            uri::CHAMPIONS => self.champions = by_id(data, |c: &Champion| c.id),
            uri::SPELLS => self.spells = by_id(data, |s: &SummonerSpell| s.id),
            uri::PERKS => self.perks = by_id(data, |p: &Perk| p.id),
            uri::ITEMS => self.items = by_id(data, |i: &Item| i.id),
            uri::STYLES => self.styles = self.take::<PerkStyles>(data, now).unwrap_or_default().styles,
            _ => self.child_resource(u, data, now, fx),
        }
    }

    /// 列表里的单项更新，路径形如 `/lol-chat/v1/friends/<id>`。
    fn child_resource(&mut self, u: &str, data: Option<Value>, now: Millis, fx: &mut Effects) {
        if let Some(rest) = child(u, uri::FRIENDS) {
            upsert(&mut self.friends, &unescape(rest), data, |f: &Friend| &f.id);
        } else if let Some(rest) = child(u, uri::CONVERSATIONS) {
            match rest.split_once('/') {
                None if rest != "active" && rest != "notify" => {
                    upsert(&mut self.conversations, &unescape(rest), data, |c: &Conversation| &c.id);
                    self.fetch_room(fx);
                }
                Some((id, "messages")) => {
                    let id = unescape(id);
                    self.messages.insert(id, parse_list(data.unwrap_or_default()));
                }
                Some((id, tail)) if tail.starts_with("messages/") => {
                    if let Some(message) = data.and_then(|d| parse::<ChatMessage>(d).ok()) {
                        self.receive(unescape(id), message);
                    }
                }
                _ => {}
            }
        } else if u.starts_with(uri::GAME) {
            if let Some(game) = self.take::<Game>(data, now) {
                self.games.insert(game.game_id, game);
            }
        } else if u.starts_with(uri::SUMMONER)
            && let Some(s) = data.and_then(|d| parse::<Summoner>(d).ok())
        {
            self.summoners.insert(s.summoner_id, s);
        }
    }

    fn receive(&mut self, conversation: String, message: ChatMessage) {
        let mine = self.is_mine(&message);
        let list = self.messages.entry(conversation.clone()).or_default();
        if list.iter().any(|m| !m.id.is_empty() && m.id == message.id) {
            return;
        }
        let countable = matches!(message.kind.as_str(), "chat" | "groupchat") && !mine;
        list.push(message);
        let watching = self.open_chat.as_deref() == Some(&conversation) || self.room_id() == Some(&conversation);
        if countable && !watching {
            *self.unread.entry(conversation).or_default() += 1;
        }
    }

    pub fn is_mine(&self, m: &ChatMessage) -> bool {
        let id = self.me.as_ref().map_or(0, |s| s.summoner_id);
        (m.from_summoner_id != 0 && m.from_summoner_id == id)
            || self.chat_me.as_ref().is_some_and(|c| !c.id.is_empty() && c.id == m.from_id)
    }

    /// 选人房间的聊天会话。
    pub fn room_id(&self) -> Option<&String> {
        self.session.as_ref()?;
        self.conversations.iter().find(|c| c.kind == "championSelect").map(|c| &c.id)
    }

    fn fetch_room(&self, fx: &mut Effects) {
        if let Some(id) = self.room_id().filter(|id| !self.messages.contains_key(*id)) {
            self.fetch(&format!("{}/{id}/messages", uri::CONVERSATIONS), fx);
        }
    }

    fn need_summoners(&self, ids: &[i64], fx: &mut Effects) {
        for id in ids.iter().filter(|&&id| id > 0 && !self.summoners.contains_key(&id)) {
            self.fetch(&format!("{}{id}", uri::SUMMONER), fx);
        }
    }

    pub(crate) fn take<T: DeserializeOwned>(&mut self, data: Option<Value>, now: Millis) -> Option<T> {
        match parse(data.filter(|d| !d.is_null())?) {
            Ok(value) => Some(value),
            Err(e) => {
                // 接口格式变化必须让人看见，否则只会表现为“莫名其妙空白”。
                self.error(format!("客户端数据和预期不一致：{e}"), now);
                None
            }
        }
    }

    // ---------------------------------------------------------------- 阶段

    fn set_phase(&mut self, phase: Phase, now: Millis, fx: &mut Effects) {
        let old = std::mem::replace(&mut self.phase, phase);
        if old == phase {
            return;
        }
        if phase == Phase::ChampSelect || phase.in_game() {
            self.deal_interrupt(now);
        }
        match phase {
            Phase::GameStart | Phase::InGame if !old.in_game() => {
                self.eog = None;
                self.lp_change = None;
                self.honor_step = None;
                fx.push(Effect::Poll(5_000));
                fx.push(Effect::Hide);
            }
            Phase::ReadyCheck | Phase::Reconnect | Phase::Failed => fx.push(Effect::Show),
            Phase::ChampSelect => {
                fx.push(Effect::Show);
                for u in [uri::SESSION, uri::PICKABLE, uri::BANNABLE, uri::SKINS, uri::CONVERSATIONS] {
                    self.fetch(u, fx);
                }
            }
            Phase::PreEndOfGame => self.fetch(uri::HONOR_STEP, fx),
            Phase::EndOfGame => {
                for u in [uri::EOG, uri::RANKED, uri::LP_CHANGE] {
                    self.fetch(u, fx);
                }
                self.history = None;
            }
            _ => {}
        }
        if old.in_game() && !phase.in_game() {
            fx.push(Effect::Poll(1_500));
            fx.push(Effect::Show);
        }
        if phase != Phase::ChampSelect && old == Phase::ChampSelect {
            self.end_champ_select();
        }
        if phase != Phase::EndOfGame && old == Phase::EndOfGame {
            self.eog = None;
        }
    }

    fn set_ready(&mut self, data: Option<Value>, now: Millis, fetched: bool, fx: &mut Effects) {
        let next: Option<ReadyCheck> = self.take(data, now);
        let live = |r: &Option<ReadyCheck>| r.as_ref().is_some_and(|r| r.state == "InProgress");
        if live(&next) && !live(&self.ready) {
            self.ready_seq += 1;
            self.ops.forget(|k| matches!(k, OpKey::ReadyCheck(_)));
            fx.push(Effect::Show);
        }
        self.ready = next;
        self.ready_at = now;
        let key = self.ready_key();
        let answered = self.ready.as_ref().is_none_or(|r| r.state != "InProgress" || r.player_response != "None");
        if answered || fetched {
            self.ops.settle(key, answered);
        }
    }

    pub fn ready_key(&self) -> OpKey {
        OpKey::ReadyCheck(self.ready_seq)
    }

    fn set_session(&mut self, data: Option<Value>, now: Millis, epoch_ms: f64, fetched: bool, fx: &mut Effects) {
        let next: Option<ChampSelectSession> = self.take(data, now);
        let Some(next) = next else {
            self.end_champ_select();
            return;
        };
        let fresh = self.session.is_none();
        if fresh {
            for u in [uri::PICKABLE, uri::BANNABLE, uri::SKINS, uri::CONVERSATIONS] {
                self.fetch(u, fx);
            }
        }
        let board = Board::build(&next);
        self.deadline = deadline(&next.timer, epoch_ms, now);
        self.phase_total = next.timer.total_time_in_phase.max(0.0) as Millis;

        // 核对“结果未知”的锁定。推送显示已完成可以直接认定；说“没生效”必须以重新读取为准。
        let checking: Vec<OpKey> = self.ops.checking().collect();
        for key in checking {
            if let OpKey::CompleteAction(id) = key {
                let done = next.actions.iter().flatten().any(|a| a.id == id && a.completed);
                if done || fetched {
                    self.ops.settle(key, done);
                    if !done {
                        self.error("刚才的锁定没有生效，请再点一次".into(), now);
                    }
                }
            }
        }

        let my_champion = |b: &Option<Board>| b.as_ref().and_then(|b| b.me()).filter(|m| m.locked).map(|m| m.champion);
        let before = my_champion(&self.board);
        // 本地高亮：后台已确认、或目标动作已结束时，就以后台为准。
        if let Some((action, champion)) = self.hover {
            let still = next.actions.iter().flatten().find(|a| a.id == action && !a.completed);
            if still.is_none_or(|a| a.champion_id == champion) {
                self.hover = None;
            }
        }
        self.session = Some(next);
        self.board = Some(board);
        if my_champion(&self.board).is_some_and(|c| Some(c) != before) {
            self.fetch(uri::SKINS, fx);
        }
        self.fetch_room(fx);
    }

    fn end_champ_select(&mut self) {
        let room = self.room_id().cloned();
        if let Some(room) = room {
            self.messages.remove(&room);
        }
        self.session = None;
        self.board = None;
        self.deadline = None;
        self.hover = None;
        self.hover_op = None;
        self.hover_next = None;
        self.skins.clear();
        self.ops.forget(|k| matches!(k, OpKey::CompleteAction(_) | OpKey::Swap(_) | OpKey::Bench(_)));
    }

    /// 断线：实时状态全部作废，静态数据和已读过的战绩保留。
    fn reset_live(&mut self) {
        self.connected = false;
        self.deal_offline();
        // 换账号也走这里，上一个账号的东西不能留
        let art = std::mem::take(&mut self.goods.art);
        self.goods = Goods { art, ..Default::default() };
        self.end_champ_select();
        self.phase = Phase::None;
        self.me = None;
        self.lobby = None;
        self.search = None;
        self.ready = None;
        self.invites.clear();
        self.friends.clear();
        self.conversations.clear();
        self.eog = None;
        self.honor_step = None;
        self.ops = Ops::default();
        self.revs.clear();
        if self.ux.mode != UxMode::Official {
            self.ux = UxGuard::default();
        }
    }

    fn guard_ux(&mut self, now: Millis, fx: &mut Effects) {
        let was = self.ux.mode;
        if self.connected && self.ux.observe(self.ux_running, now) {
            self.post(OpKey::KillUx, "/riotclient/kill-ux", None, now, fx);
        }
        if was != UxMode::GaveUp && self.ux.mode == UxMode::GaveUp {
            self.error("官方界面一分钟内反复弹回，已停止自动关闭。两个界面可以同时用。".into(), now);
        }
    }

    // ---------------------------------------------------------------- 动作

    pub fn act(&mut self, intent: Intent, now: Millis) -> Effects {
        let mut fx = Vec::new();
        let f = &mut fx;
        const CS: &str = "/lol-champ-select/v1/session";
        match intent {
            Intent::TakeOver => {
                self.ux.take_over();
                self.guard_ux(now, f);
            }
            Intent::HandBack => {
                self.ux.hand_back();
                self.post(OpKey::LaunchUx, "/riotclient/launch-ux", None, now, f);
            }
            Intent::CreateQueue(id) => self.post(OpKey::CreateLobby, uri::LOBBY, Some(json!({ "queueId": id })), now, f),
            Intent::CreateCustom { draft } => {
                let body = json!({
                    "customGameLobby": {
                        "configuration": {
                            "gameMode": "CLASSIC", "gameMutator": "", "gameServerRegion": "", "mapId": 11,
                            "mutators": { "id": if draft { 2 } else { 1 } },
                            "spectatorPolicy": "AllAllowed", "teamSize": 5
                        },
                        "lobbyName": self.me.as_ref().map_or("练习".into(), |m| format!("{}的练习", m.name())),
                        "lobbyPassword": format!("{:04}", now % 10_000)
                    },
                    "isCustom": true
                });
                self.post(OpKey::CreateLobby, uri::LOBBY, Some(body), now, f);
            }
            Intent::StartCustom => self.post(OpKey::StartSearch, "/lol-lobby/v1/lobby/custom/start-champ-select", None, now, f),
            Intent::LeaveLobby => self.request(OpKey::LeaveLobby, Method::Delete, uri::LOBBY, None, now, f),
            Intent::Positions(first, second) => {
                let second = if second == first && first != "FILL" { "UNSELECTED".into() } else { second };
                let body = json!({ "firstPreference": first, "secondPreference": second });
                let path = "/lol-lobby/v2/lobby/members/localMember/position-preferences";
                self.request(OpKey::Positions, Method::Put, path, Some(body), now, f);
            }
            Intent::StartSearch => self.post(OpKey::StartSearch, "/lol-lobby/v2/lobby/matchmaking/search", None, now, f),
            Intent::CancelSearch => {
                self.request(OpKey::CancelSearch, Method::Delete, "/lol-lobby/v2/lobby/matchmaking/search", None, now, f)
            }
            Intent::Accept | Intent::Decline => {
                // 只有确实在等待回应时才发，避免延迟的点击落到下一场。
                if self.ready.as_ref().is_some_and(|r| r.state == "InProgress" && r.player_response == "None") {
                    let verb = if intent == Intent::Accept { "accept" } else { "decline" };
                    self.post(self.ready_key(), &format!("{}/{verb}", uri::READY), None, now, f);
                }
            }
            Intent::Hover(champion) => self.hover_champion(champion, now, f),
            Intent::Lock => {
                if let Some((action, champion)) = self.lock_target() {
                    self.hover_next = None;
                    let body = json!({ "championId": champion, "completed": true, "type": action.kind });
                    self.request(
                        OpKey::CompleteAction(action.id),
                        Method::Patch,
                        &format!("{CS}/actions/{}", action.id),
                        Some(body),
                        now,
                        f,
                    );
                }
            }
            Intent::Swap { kind, id, verb } => {
                self.post(OpKey::Swap(id), &format!("{CS}/{}/{id}/{verb}", kind.path()), None, now, f)
            }
            Intent::Bench(champion) => self.post(OpKey::Bench(champion), &format!("{CS}/bench/swap/{champion}"), None, now, f),
            Intent::Spell { slot, id } => {
                if let Some(me) = self.board.as_ref().and_then(Board::me) {
                    let mut pair = me.spells;
                    // 选了另一格已有的技能，视为两格互换。
                    if pair[1 - slot] == id {
                        pair[1 - slot] = pair[slot];
                    }
                    pair[slot] = id;
                    let body = json!({ "spell1Id": pair[0], "spell2Id": pair[1] });
                    self.request(OpKey::Spells, Method::Patch, &format!("{CS}/my-selection"), Some(body), now, f);
                }
            }
            Intent::Skin(id) => self.request(
                OpKey::Skin,
                Method::Patch,
                &format!("{CS}/my-selection"),
                Some(json!({ "selectedSkinId": id })),
                now,
                f,
            ),
            Intent::SelectPage(id) => {
                self.request(OpKey::SelectPage, Method::Put, "/lol-perks/v1/currentpage", Some(json!(id)), now, f)
            }
            Intent::SavePage(draft) => {
                if !draft.complete() {
                    self.error("符文还没选满，不能保存".into(), now);
                    return fx;
                }
                let mut body = json!({
                    "name": draft.name, "primaryStyleId": draft.primary, "subStyleId": draft.sub,
                    "selectedPerkIds": draft.perk_ids(), "current": true
                });
                if draft.page_id > 0 {
                    body["id"] = json!(draft.page_id);
                    self.request(OpKey::SavePage, Method::Put, &format!("{}/{}", uri::PAGES, draft.page_id), Some(body), now, f);
                } else {
                    self.post(OpKey::SavePage, uri::PAGES, Some(body), now, f);
                }
            }
            Intent::DeletePage(id) => {
                self.request(OpKey::DeletePage, Method::Delete, &format!("{}/{id}", uri::PAGES), None, now, f)
            }
            Intent::Dodge => {
                // 正式对局沿用 LeagueAkari 在国服可用的退出方式。
                if self.session.as_ref().is_some_and(|s| s.is_custom_game) {
                    self.post(OpKey::Dodge, "/lol-lobby/v1/lobby/custom/cancel-champ-select", None, now, f);
                } else {
                    let path = concat!(
                        "/lol-login/v1/session/invoke?destination=lcdsServiceProxy&method=call",
                        "&args=%5B%22%22,%22teambuilder-draft%22,%22quitV2%22,%22%22%5D"
                    );
                    let body = json!({ "data": ["", "teambuilder-draft", "quitV2", ""] });
                    self.post(OpKey::Dodge, path, Some(body), now, f);
                }
            }
            Intent::Chat { conversation, body } => {
                let body = body.trim();
                if !body.is_empty() {
                    self.chat_seq += 1;
                    let id = self.me.as_ref().map_or(0, |m| m.summoner_id);
                    let message = json!({
                        "body": body, "fromId": id, "fromPid": "", "fromSummonerId": id, "id": conversation,
                        "isHistorical": false, "timestamp": "", "type": "chat"
                    });
                    self.post(
                        OpKey::Chat(self.chat_seq),
                        &format!("{}/{conversation}/messages", uri::CONVERSATIONS),
                        Some(message),
                        now,
                        f,
                    );
                }
            }
            Intent::OpenChat(id) => {
                self.unread.remove(&id);
                if !self.messages.contains_key(&id) {
                    self.fetch(&format!("{}/{id}/messages", uri::CONVERSATIONS), f);
                }
                self.open_chat = Some(id);
            }
            Intent::CloseChat => self.open_chat = None,
            Intent::InviteFriend(id) => self.post(
                OpKey::Invite(id),
                &format!("{}/invitations", uri::LOBBY),
                Some(json!([{ "toSummonerId": id }])),
                now,
                f,
            ),
            Intent::AnswerInvite { id, accept } => {
                let verb = if accept { "accept" } else { "decline" };
                self.post(OpKey::AnswerInvite, &format!("{}/{id}/{verb}", uri::INVITES), None, now, f);
            }
            Intent::Kick(id) => self.post(OpKey::Kick(id), &format!("{}/members/{id}/kick", uri::LOBBY), None, now, f),
            Intent::SkipHonor => {
                if let Some(step) = self.honor_step.clone() {
                    self.post(OpKey::SkipHonor, &format!("/lol-pre-end-of-game/v1/complete/{step}"), None, now, f);
                }
            }
            Intent::PlayAgain => self.post(OpKey::PlayAgain, "/lol-lobby/v2/play-again", None, now, f),
            Intent::Reconnect => self.post(OpKey::Reconnect, "/lol-gameflow/v1/reconnect", None, now, f),
            Intent::LoadHistory => {
                self.history_error = None;
                self.fetch(uri::HISTORY, f);
            }
            Intent::OpenGame(id) => {
                if !self.games.contains_key(&id) {
                    self.fetch(&format!("{}{id}", uri::GAME), f);
                }
            }
            Intent::DismissToast(id) => self.toasts.retain(|t| t.id != id),
            Intent::Load(section) => self.load_section(section, f),
            Intent::LoadRecipes(id) => self.fetch(&format!("{}{id}", goods::uri::RECIPES), f),
            Intent::LoadTrack(event) => {
                for part in ["items", "bonus-items", "xp"] {
                    self.fetch(&goods::uri::track(&event, part), f);
                }
            }
            Intent::Prepare(kind) => self.deal_open(kind, now, f),
            Intent::Commit => self.deal_commit(now, f),
            Intent::CloseDeal => self.deal_close(f),
        }
        fx
    }

    /// 现在点“锁定”会锁什么：必须轮到我，且已经选了英雄。
    pub fn lock_target(&self) -> Option<(Action, i64)> {
        let board = self.board.as_ref()?;
        if board.stage == Stage::Planning {
            return None;
        }
        let action = board.my_action.clone()?;
        let champion = self.selected().filter(|&c| c > 0 && !board.taken(c))?;
        Some((action, champion))
    }

    /// 界面上高亮的英雄：本地刚点的优先，否则取后台记录的。
    pub fn selected(&self) -> Option<i64> {
        let target = self.board.as_ref()?.hover_target.as_ref()?;
        self.hover.filter(|(id, _)| *id == target.id).map(|(_, c)| c).or(Some(target.champion_id)).filter(|&c| c > 0)
    }

    pub fn can_pick(&self, champion: i64) -> bool {
        let Some(board) = &self.board else { return false };
        let banning = board.my_action.as_ref().is_some_and(|a| a.kind == "ban");
        let pool = if banning { &self.bannable } else { &self.pickable };
        pool.contains(&champion) && !board.taken(champion)
    }

    /// 悬停请求同一时刻只有一个在途，连点时只补发最后一个。
    fn hover_champion(&mut self, champion: i64, now: Millis, fx: &mut Effects) {
        let Some(target) = self.board.as_ref().and_then(|b| b.hover_target.clone()) else { return };
        if self.ops.busy(OpKey::CompleteAction(target.id)) || !self.can_pick(champion) {
            return;
        }
        self.hover = Some((target.id, champion));
        if self.hover_op.is_some() {
            self.hover_next = Some((target.id, champion));
        } else {
            self.send_hover(target.id, champion, now, fx);
        }
    }

    fn send_hover(&mut self, action: i64, champion: i64, _now: Millis, fx: &mut Effects) {
        // 用一个不会和 Ops 冲突的编号空间。
        self.chat_seq += 1;
        let op = HOVER_BIT | self.chat_seq;
        self.hover_op = Some(op);
        fx.push(Effect::Send {
            op,
            method: Method::Patch,
            path: format!("/lol-champ-select/v1/session/actions/{action}"),
            body: Some(json!({ "championId": champion })),
        });
    }

    fn post(&mut self, key: OpKey, path: &str, body: Option<Value>, now: Millis, fx: &mut Effects) {
        self.request(key, Method::Post, path, body, now, fx);
    }

    fn request(&mut self, key: OpKey, method: Method, path: &str, body: Option<Value>, now: Millis, fx: &mut Effects) {
        if !self.connected {
            self.error(format!("{}失败：没有连上客户端", key.label()), now);
            return;
        }
        if let Some(op) = self.ops.begin(key, now) {
            fx.push(Effect::Send { op, method, path: path.into(), body });
        }
    }

    fn sent(&mut self, op: u64, result: Result<Value, HttpError>, now: Millis, fx: &mut Effects) {
        if op & HOVER_BIT != 0 {
            if self.hover_op != Some(op) {
                return;
            }
            self.hover_op = None;
            if let Some((action, champion)) = self.hover_next.take() {
                self.send_hover(action, champion, now, fx);
            } else if let Err(e) = result {
                self.hover = None;
                self.error(format!("选择英雄失败：{e}"), now);
            }
            return;
        }
        if op & DEAL_BIT != 0 {
            return self.deal_sent(op, result, now, fx);
        }
        let Some((key, state)) = self.ops.finish(op, result.as_ref().map(drop), now) else { return };
        match state {
            OpState::Checking { .. } => {
                self.error(format!("{}：没有收到结果，正在核对…", key.label()), now);
                self.recheck(now, fx);
            }
            OpState::Failed(why) => {
                self.error(format!("{}失败：{why}", key.label()), now);
                if key == OpKey::StartSearch {
                    self.fetch(uri::SEARCH, fx);
                }
            }
            OpState::Done => match key {
                OpKey::SavePage | OpKey::DeletePage | OpKey::SelectPage => self.fetch(uri::PAGES, fx),
                OpKey::Invite(_) => self.toast(ToastKind::Info, "邀请已发出".into(), now),
                _ => {}
            },
            OpState::InFlight { .. } => {}
        }
    }

    fn recheck(&mut self, now: Millis, fx: &mut Effects) {
        self.recheck_at = now + RECHECK_MS;
        let keys: Vec<OpKey> = self.ops.checking().collect();
        for key in keys {
            match key {
                OpKey::ReadyCheck(_) => self.fetch(uri::READY, fx),
                OpKey::CompleteAction(_) => self.fetch(uri::SESSION, fx),
                _ => {}
            }
        }
    }

    fn error(&mut self, text: String, now: Millis) {
        self.toast(ToastKind::Error, text, now);
    }

    pub fn toast(&mut self, kind: ToastKind, text: String, now: Millis) {
        let until = now + if kind == ToastKind::Error { ERROR_MS } else { TOAST_MS };
        if let Some(same) = self.toasts.iter_mut().find(|t| t.text == text) {
            same.until = until;
            return;
        }
        self.next_toast += 1;
        self.toasts.push(Toast { id: self.next_toast, kind, text, until });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    // ---------------------------------------------------------------- 查询

    /// 排队已等待毫秒数。后台每秒推送一次，中间由本地时钟补齐。
    pub fn queued_ms(&self, now: Millis) -> Millis {
        self.search.as_ref().map_or(0, |s| (s.time_in_queue.max(0.0) * 1000.0) as Millis + now.saturating_sub(self.search_at))
    }

    /// 不能排队的原因与剩余秒数（逃跑惩罚、低优先级队列等）。
    pub fn penalty(&self, now: Millis) -> Option<(String, u64)> {
        let s = self.search.as_ref()?;
        let elapsed = now.saturating_sub(self.search_at) as f64 / 1000.0;
        let low = (s.low_priority_data.penalty_time_remaining > 0.0)
            .then(|| ("低优先级队列".to_string(), s.low_priority_data.penalty_time_remaining));
        let error = s.errors.iter().max_by(|a, b| a.penalty_time_remaining.total_cmp(&b.penalty_time_remaining)).map(|e| {
            let text = match e.error_type.as_str() {
                "QUEUE_DODGER" => "多次退出选人或未接受对局".to_string(),
                "LEAVER_BUSTED" | "LEAVER_BUSTER_QUEUE_LOCKOUT" => "逃跑惩罚".to_string(),
                _ if e.message.is_empty() => e.error_type.clone(),
                _ => e.message.clone(),
            };
            (text, e.penalty_time_remaining)
        });
        let (text, left) = error.or(low)?;
        Some((text, (left - elapsed).max(0.0).ceil() as u64))
    }

    pub fn champion_name(&self, id: i64) -> &str {
        self.champions.get(&id).map_or("", |c| if c.name.is_empty() { &c.alias } else { &c.name })
    }

    pub fn current_page(&self) -> Option<&PerkPage> {
        self.pages.iter().find(|p| p.current)
    }
}

const HOVER_BIT: u64 = 1 << 63;

fn child<'a>(u: &'a str, parent: &str) -> Option<&'a str> {
    u.strip_prefix(parent)?.strip_prefix('/')
}

fn ids(data: Option<Value>) -> Vec<i64> {
    parse_list(data.unwrap_or_default())
}

fn by_id<T: DeserializeOwned>(data: Option<Value>, key: impl Fn(&T) -> i64) -> HashMap<i64, T> {
    parse_list(data.unwrap_or_default()).into_iter().map(|v| (key(&v), v)).collect()
}

fn upsert<T: DeserializeOwned>(list: &mut Vec<T>, id: &str, data: Option<Value>, key: impl Fn(&T) -> &String) {
    let Some(data) = data else {
        list.retain(|x| key(x) != id);
        return;
    };
    let Ok(item) = parse::<T>(data) else { return };
    match list.iter_mut().find(|x| key(x) == key(&item)) {
        Some(slot) => *slot = item,
        None => list.push(item),
    }
}

/// 会话编号里的 `@` 在路径中可能被写成 `%40`。
fn unescape(s: &str) -> String {
    let bytes = s.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}
