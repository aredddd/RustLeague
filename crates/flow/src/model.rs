use std::collections::{HashMap, HashSet, VecDeque};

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
    champ::{Board, Form, Stage, SwapKind, deadline},
    deal::{DEAL_BIT, Deal, DealKind},
    goods::{self, ClaimJob, Goods, Section},
    ops::{OpKey, OpState, Ops},
    runes::RuneDraft,
    tft::{self, TftLoadout, TftSlot},
    ux::{Seen, UxAct, UxGuard, UxMode, Zone},
};

pub mod uri {
    pub const PHASE: &str = "/lol-gameflow/v1/gameflow-phase";
    pub const ME: &str = "/lol-summoner/v1/current-summoner";
    /// 玩家自己选的个人主页背景皮肤，大厅拿它当画面
    pub const PROFILE: &str = "/lol-summoner/v1/current-summoner/summoner-profile";
    pub const LOBBY: &str = "/lol-lobby/v2/lobby";
    pub const INVITES: &str = "/lol-lobby/v2/received-invitations";
    pub const SEARCH: &str = "/lol-matchmaking/v1/search";
    pub const READY: &str = "/lol-matchmaking/v1/ready-check";
    pub const SESSION: &str = "/lol-champ-select/v1/session";
    pub const PICKABLE: &str = "/lol-champ-select/v1/pickable-champion-ids";
    pub const BANNABLE: &str = "/lol-champ-select/v1/bannable-champion-ids";
    pub const SKINS: &str = "/lol-champ-select/v1/skin-carousel-skins";
    /// 大乱斗发到手的几张英雄卡片。会话里没有这份数据，推送也来得很晚，要在进选人时主动读。
    pub const CARDS: &str = "/lol-lobby-team-builder/champ-select/v1/subset-champion-list";
    /// 后台要求官方界面露面时会推送，只用来写日志
    pub const UX_REQUEST: &str = "/riotclient/ux-state/request";
    pub const FRIENDS: &str = "/lol-chat/v1/friends";
    pub const FRIEND_GROUPS: &str = "/lol-chat/v1/friend-groups";
    pub const FRIEND_REQUESTS: &str = "/lol-chat/v1/friend-requests";
    pub const CONVERSATIONS: &str = "/lol-chat/v1/conversations";
    pub const CHAT_ME: &str = "/lol-chat/v1/me";
    pub const RANKED: &str = "/lol-ranked/v1/current-ranked-stats";
    pub const LP_CHANGE: &str = "/lol-ranked/v1/current-lp-change-notification";
    pub const PAGES: &str = "/lol-perks/v1/pages";
    pub const PERK_INVENTORY: &str = "/lol-perks/v1/inventory";
    /// 每个英雄常去的分路，选人时按分路筛选用
    pub const LANES: &str = "/lol-perks/v1/recommended-champion-positions";
    pub const QUEUES: &str = "/lol-game-queues/v1/queues";
    pub const CUSTOM_QUEUES: &str = "/lol-game-queues/v1/custom";
    pub const CUSTOM_QUEUES_NON_DEFAULT: &str = "/lol-game-queues/v1/custom-non-default";
    pub const EOG: &str = "/lol-end-of-game/v1/eog-stats-block";
    pub const HONOR_STEP: &str = "/lol-pre-end-of-game/v1/currentSequenceEvent";
    pub const HONOR_PREFIX: &str = "/lol-honor-v2/v1/";
    pub const HONOR_BALLOT: &str = "/lol-honor-v2/v1/ballot";
    pub const HONOR_ACK: &str = "/lol-honor-v2/v1/latest-ack-eog-data";
    pub const HONOR_RECOGNITION: &str = "/lol-honor-v2/v1/recognition";
    pub const HONOR_PLAYER: &str = "/lol-honor-v2/v1/honor-player";
    pub const EOG_REPORTS: &str = "/lol-player-report-sender/v1/end-of-game-reports";
    pub const HISTORY: &str = "/lol-match-history/v1/products/lol/current-summoner/matches?begIndex=0&endIndex=19";
    pub const CHAMPIONS: &str = "/lol-game-data/assets/v1/champion-summary.json";
    pub const SPELLS: &str = "/lol-game-data/assets/v1/summoner-spells.json";
    pub const PERKS: &str = "/lol-game-data/assets/v1/perks.json";
    pub const STYLES: &str = "/lol-game-data/assets/v1/perkstyles.json";
    pub const ITEMS: &str = "/lol-game-data/assets/v1/items.json";
    pub const GAME: &str = "/lol-match-history/v1/games/";
    pub const SUMMONER: &str = "/lol-summoner/v1/summoners/";
    pub const REPLAY_METADATA_PREFIX: &str = "/lol-replays/v1/metadata/";
    pub const REPLAY_ROFLS_PREFIX: &str = "/lol-replays/v1/rofls/";
    pub const VOICE_SESSIONS: &str = "/lol-voice/v1/sessions";
    pub const VOICE_SETTINGS: &str = "/lol-voice/v1/settings";
}

/// 事件流里只解析这些前缀，其余直接丢弃。
pub fn wanted(u: &str) -> bool {
    const PREFIXES: [&str; 19] = [
        uri::PHASE,
        uri::ME,
        uri::LOBBY,
        uri::INVITES,
        uri::SEARCH,
        uri::READY,
        uri::FRIENDS,
        uri::FRIEND_GROUPS,
        uri::CONVERSATIONS,
        uri::CHAT_ME,
        uri::RANKED,
        uri::LP_CHANGE,
        uri::EOG,
        uri::HONOR_STEP,
        uri::HONOR_PREFIX,
        uri::REPLAY_METADATA_PREFIX,
        uri::VOICE_SESSIONS,
        tft::uri::LOADOUTS_PREFIX,
        tft::uri::SELECTION_PREFIX,
    ];
    const EXACT: [&str; 15] = [
        uri::SESSION,
        uri::CARDS,
        uri::UX_REQUEST,
        uri::PICKABLE,
        uri::BANNABLE,
        uri::SKINS,
        uri::PAGES,
        uri::PERK_INVENTORY,
        uri::QUEUES,
        uri::VOICE_SETTINGS,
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
    /// 立刻探测一次官方界面状态
    ProbeNow,
    /// 游戏已拉起：关掉窗口，缩到托盘
    Hide,
    /// 需要用户看到：窗口关着就重新打开；`focus` 为真才提到前台
    Show {
        focus: bool,
    },
}

/// 界面能发起的全部动作。没有任何一个会自动触发。
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    TakeOver,
    HandBack,
    /// 官方界面只收起、不关闭
    KeepUx(bool),
    /// 正常请求官方客户端后台与界面一同退出（仅对局外可用，绝不碰游戏进程）
    QuitClient,
    CreateQueue(i64),
    /// 训练模式快捷入口（召唤师峡谷单人/可加电脑）
    CreatePractice,
    /// 自定义房间，参数为是否征召（有禁用环节）
    CreateCustom {
        draft: bool,
    },
    /// 自定义极地大乱斗
    CreateCustomAram,
    AddBot {
        team: u16,
        champion: i64,
    },
    RemoveBot(String),
    SwitchTeams,
    StartCustom,
    LeaveLobby,
    Positions(String, String),
    StartSearch,
    CancelSearch,
    Accept,
    Decline,
    Hover(i64),
    /// 从发到手的卡片里直接选定一张
    Take(i64),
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
    /// 转移房主给房间内其他成员
    Promote(i64),
    SkipHonor,
    /// 赛后给队友点赞
    HonorPlayer {
        game_id: i64,
        summoner_id: i64,
        puuid: String,
        category: String,
    },
    /// 赛后加好友
    AddFriend {
        summoner_id: i64,
        puuid: String,
        game_name: String,
        tag_line: String,
    },
    /// 赛后举报玩家
    ReportPlayer {
        game_id: i64,
        summoner_id: i64,
        puuid: String,
        categories: Vec<String>,
    },
    PlayAgain,
    /// 从结算 / 等待结算 / 点赞页安全退回大厅或主页（走 dismiss-stats / skip-pre-end-of-game，不发 DELETE lobby）
    ExitPostgame,
    Reconnect,
    LoadHistory,
    OpenGame(i64),
    DismissToast(u64),
    /// 打开战利品、任务或商城页时读取
    Load(Section),
    LoadRecipes(String),
    LoadTrack(String),
    /// 一键领取全部无多选歧义的已达成任务/通行证奖励
    ClaimAllRewards,
    /// 开关“自动领取无多选歧义的任务与活动奖励”
    SetAutoClaimRewards(bool),
    /// 准备一笔不可撤销的操作，先出确认单
    Prepare(DealKind),
    /// 在确认单上点了确认
    Commit,
    CloseDeal,
    /// 切换云顶之弈装扮（小小英雄 / 棋盘 / 进攻特效）
    EquipTft {
        slot: TftSlot,
        item_id: i64,
    },
    /// 查询单局回放元数据
    LoadReplay(i64),
    /// 下载单局回放
    DownloadReplay(i64),
    /// 观看已下载回放
    WatchReplay(i64),
    /// 切换队内语音麦克风静音
    SetVoiceMicMuted(bool),
    /// 切换队内语音扬声器静音
    SetVoiceSpeakerMuted(bool),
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

#[derive(Clone, Debug)]
struct PendingCreate {
    op: u64,
    intent: Intent,
    legacy: bool,
    tried_fallback: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PostgameStep {
    SkipPreEog,
    CompleteHonor,
    DismissStats,
    DeclinePlayAgain,
}

#[derive(Default)]
pub struct Model {
    pub connected: bool,
    pub ever_connected: bool,
    pub client_running: bool,
    pub ux_running: bool,
    pub ux_unreadable: bool,
    ux_seen: Seen,
    pub ux: UxGuard,
    client_pid: Option<u32>,

    pub phase: Phase,
    /// 连上后还没读到阶段时，`phase` 只是默认值，不能据此动官方界面
    phase_known: bool,
    /// 第几段忙碌期，每次进入就位确认、选人或结算加一
    stretch: u32,
    /// 这次选人已经到了末尾。会话会先于阶段消失，不能只看会话
    late: bool,
    pub me: Option<Summoner>,
    /// 个人主页背景皮肤编号，没设置过或读不到时为 0
    pub backdrop: i64,
    pub lobby: Option<Lobby>,
    pub(crate) switch: crate::room::Switch,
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
    /// 后台给的可选、可禁用英雄。没给出过真英雄时为空，见 [`Model::offered`]
    pub pickable: Vec<i64>,
    pub bannable: Vec<i64>,
    /// 轮到我了清单还没来，下次再读的时刻
    pool_retry: Option<Millis>,
    /// 后台说锁定成功了，到这时再看会话里是不是真的完成了
    verify: Option<(i64, Millis)>,
    pub skins: Vec<CarouselSkin>,
    /// 这一局发到手的英雄卡片
    pub cards: Vec<i64>,
    cards_retry: Option<Millis>,
    /// 在这之前不理会卡片和皮肤上的点击：画面刚换过，手里多出来的那一下不是冲着它们来的
    calm_until: Millis,
    /// 进入选人的时刻
    select_at: Millis,
    /// 用户点了但后台还没确认的英雄：(动作编号, 英雄)
    pub hover: Option<(i64, i64)>,
    hover_op: Option<u64>,
    hover_next: Option<(i64, i64)>,

    pub friends: Vec<Friend>,
    pub friend_groups: Vec<FriendGroup>,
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
    pub custom_queues: Option<CustomGameQueues>,
    pub custom_non_default: Option<CustomGameQueues>,
    pending_create: Option<PendingCreate>,
    pub(crate) exiting_postgame: bool,
    pending_postgame: Option<(u64, PostgameStep)>,
    pub eog: Option<EndOfGame>,
    pub honor_step: Option<String>,
    pub honor_ballot: Option<HonorBallot>,
    pub honors_received: usize,
    pub honored_players: HashSet<i64>,
    pub added_friends: HashSet<i64>,
    pub reported_players: HashSet<i64>,
    pending_honor: Option<i64>,
    pub auto_claim_rewards: bool,
    claim_queue: VecDeque<ClaimJob>,
    claim_active: Option<ClaimJob>,
    claim_claimed: usize,
    claim_failed: HashSet<String>,
    claim_auto_booted: bool,
    pub history: Option<Vec<Game>>,
    pub history_error: Option<String>,
    pub games: HashMap<i64, Game>,
    pub replays: HashMap<i64, ReplayMetadata>,
    pub voice_session_id: Option<String>,
    pub voice_active: bool,
    pub voice_available: bool,
    pub voice_mic_muted: bool,
    pub voice_speaker_muted: bool,
    pub voice_participants: usize,
    pending_voice: Option<(u64, bool, bool, bool)>,
    pub summoners: HashMap<i64, Summoner>,

    pub champions: HashMap<i64, Champion>,
    pub spells: HashMap<i64, SummonerSpell>,
    pub perks: HashMap<i64, Perk>,
    pub styles: Vec<PerkStyle>,
    pub items: HashMap<i64, Item>,
    /// 英雄常去的分路，后台没有这份数据时为空
    pub lanes: HashMap<i64, Vec<String>>,

    pub goods: Goods,
    pub tft: TftLoadout,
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
    /// 最近一次发出的聊天
    last_chat: u64,
    revs: HashMap<String, u64>,
    recheck_at: Millis,
    /// 静态数据没取到时重试的时刻
    static_retry: Option<Millis>,
}

pub(crate) type Effects = Vec<Effect>;

const TOAST_MS: Millis = 4_500;
const ERROR_MS: Millis = 9_000;
/// 进选人后这么久还缺关键数据，就告诉用户并给出退路。
const PATIENCE: Millis = 4_000;
const RECHECK_MS: Millis = 1_000;
/// 锁定成功后，会话最多这么久就该显示已完成
const VERIFY_MS: Millis = 1_500;
/// 就位确认时探测官方界面的间隔：匹配到人时后台常把原生客户端提到最前，要尽快收起
const READY_POLL: u64 = 250;
/// 排队和选人时探测官方界面的间隔，它冒出来要尽快收
const SELECT_POLL: u64 = 300;
/// 换过画面后多久才接受点击
const CALM: Millis = 500;
const STATIC: [&str; 7] = [uri::CHAMPIONS, uri::SPELLS, uri::PERKS, uri::STYLES, uri::ITEMS, uri::QUEUES, lcu::slim::SKINS];

impl Model {
    // ---------------------------------------------------------------- 输入

    pub fn on_event(&mut self, event: EngineEvent, now: Millis, epoch_ms: f64) -> Effects {
        let mut fx = Vec::new();
        self.epoch_offset = epoch_ms - now as f64;
        match event {
            EngineEvent::Probe(p) => {
                if self.client_pid.is_some() && self.client_pid != p.client_pid {
                    self.ux.restart();
                }
                self.client_pid = p.client_pid;
                self.client_running = p.client_pid.is_some();
                self.ux_running = p.ux_running;
                self.ux_seen = Seen { running: p.ux_running, visible: p.ux_visible };
                self.ux_unreadable = p.ux_unreadable;
                self.guard_ux(now, &mut fx);
            }
            EngineEvent::Connected { .. } => {
                self.connected = true;
                self.ever_connected = true;
                for u in [
                    uri::PHASE,
                    uri::ME,
                    uri::PROFILE,
                    uri::LOBBY,
                    uri::INVITES,
                    uri::SEARCH,
                    uri::READY,
                    uri::SESSION,
                    uri::FRIENDS,
                    uri::FRIEND_GROUPS,
                    uri::CONVERSATIONS,
                    uri::CHAT_ME,
                    uri::RANKED,
                    uri::PAGES,
                    uri::PERK_INVENTORY,
                    uri::QUEUES,
                    uri::CUSTOM_QUEUES,
                    uri::CUSTOM_QUEUES_NON_DEFAULT,
                    uri::EOG,
                    uri::LANES,
                    uri::VOICE_SESSIONS,
                    uri::VOICE_SETTINGS,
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
                // 没有英雄资料，格子和禁用的兜底都是空的，不能读一次就算了
                if uri == uri::CHAMPIONS && self.champions.is_empty() {
                    self.static_retry = Some(now + 2_000);
                }
                self.deal_seen(&uri, ok, now, &mut fx);
            }
            EngineEvent::Sent { op, result } => self.sent(op, result, now, &mut fx),
            EngineEvent::Asset { .. } => {}
        }
        self.settle_room(now, &mut fx);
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
        self.warm_store(now, &mut fx);
        self.settle_room(now, &mut fx);
        if self.connected && self.cards_retry.is_some_and(|t| now >= t) {
            self.cards_retry = Some(now + 1_000);
            self.fetch(uri::CARDS, &mut fx);
        }
        if self.connected && self.pool_retry.is_some_and(|t| now >= t) {
            let missing = self.missing_pool();
            self.pool_retry = missing.map(|_| now + 1_000);
            if let Some(uri) = missing {
                self.fetch(uri, &mut fx);
            }
        }
        if let Some((id, _)) = self.verify.take_if(|(_, at)| now >= *at)
            && self.board.as_ref().and_then(|b| b.my_action.as_ref()).is_some_and(|a| a.id == id)
        {
            // 重新读会话来判断，没生效就让用户能再点，不自动重发
            self.ops.doubt(OpKey::CompleteAction(id), now);
            self.recheck(now, &mut fx);
        }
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
        let patience = self.session.as_ref().map(|_| self.select_at + PATIENCE).filter(|&t| t > now);
        [
            toast,
            check,
            ux,
            self.static_retry,
            self.cards_retry,
            self.pool_retry,
            self.verify.map(|(_, at)| at),
            patience,
            self.deal_wake(now),
            self.warm_wake(),
            self.room_wake(now),
        ]
        .into_iter()
        .flatten()
        .min()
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
        if self.tft_resource(u, data.as_ref()) {
            return;
        }
        if self.goods_resource(u, &mut data, fetched, now, fx) {
            if matches!(u, goods::uri::MISSIONS | goods::uri::GRANTS | goods::uri::EVENTS) || u.contains("/reward-track/") {
                self.maybe_auto_claim(now, fx);
            }
            return;
        }
        match u {
            uri::PHASE => {
                let name = data.as_ref().and_then(Value::as_str);
                self.phase_known = name.is_some();
                let phase = name.map_or(Phase::None, Phase::parse);
                self.set_phase(phase, now, fx);
                self.guard_ux(now, fx);
            }
            uri::ME => {
                self.me = self.take(data, now);
                if self.me.is_some() && *self.goods.load(goods::Section::Store) == goods::Load::Idle && self.goods.warm.is_none()
                {
                    self.goods.warm = Some((now + goods::WARM_AFTER, goods::WARM_TRIES));
                }
                if self.me.is_some() && self.ux.mode == UxMode::Pending {
                    // 能读到召唤师说明已登录完成，这时接管才安全。
                    self.ux.begin();
                    self.guard_ux(now, fx);
                }
                if self.me.is_some() && self.auto_claim_rewards && !self.claim_auto_booted {
                    self.claim_auto_booted = true;
                    self.load_section(Section::Missions, fx);
                }
            }
            uri::PROFILE => {
                self.backdrop = data.and_then(|d| d["backgroundSkinId"].as_i64()).unwrap_or(0);
                // 没设过背景，就用最近一局的英雄
                if self.backdrop == 0 {
                    self.fetch(uri::HISTORY, fx);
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
                self.ensure_tft(fx);
                self.fetch_room(fx);
                if self.lobby.is_some() {
                    self.fetch(uri::VOICE_SESSIONS, fx);
                }
            }
            uri::INVITES => {
                let had = self.invites.len();
                self.invites = parse_list(data.unwrap_or_default());
                self.invites.retain(|i| i.state == "Pending");
                let ids: Vec<i64> = self.invites.iter().map(|i| i.from_summoner_id).collect();
                self.need_summoners(&ids, fx);
                let engaged = matches!(self.phase, Phase::ReadyCheck | Phase::ChampSelect | Phase::Reconnect);
                if !fetched && self.invites.len() > had && !self.phase.in_game() && !engaged {
                    self.show(fx);
                }
            }
            uri::SEARCH => {
                self.search = self.take(data, now);
                self.search_at = now;
            }
            uri::READY => self.set_ready(data, now, fetched, fx),
            uri::SESSION => self.set_session(data, now, epoch_ms, fetched, fx),
            uri::PICKABLE => keep_real(&mut self.pickable, data),
            uri::BANNABLE => keep_real(&mut self.bannable, data),
            uri::CARDS => {
                // 选定之后后台会清掉这份清单，但选人阶段换备战席还要用它判断，所以空的不覆盖
                let list = ids(data);
                if !list.is_empty() && (self.session.is_some() || self.phase == Phase::ChampSelect) {
                    if self.cards.is_empty() {
                        self.calm_until = now + CALM;
                    }
                    self.cards = list;
                    self.cards_retry = None;
                }
            }
            uri::UX_REQUEST => {
                // 后台请求官方界面露面（匹配成功、进选人、轮到自己选等）：往往早于阶段推送一步到达
                let state = data.as_ref().and_then(|d| d["state"].as_str().or_else(|| d.as_str())).unwrap_or_default();
                if state.starts_with("Show") && self.zone() != Zone::HandsOff && self.ux.mode == UxMode::Ours {
                    self.ux.nudge(now);
                    fx.push(Effect::ProbeNow);
                    self.guard_ux(now, fx);
                }
            }
            uri::SKINS => self.skins = parse_list(data.unwrap_or_default()),
            uri::FRIENDS => self.friends = parse_list(data.unwrap_or_default()),
            uri::FRIEND_GROUPS => {
                self.friend_groups = parse_list(data.unwrap_or_default());
                self.friend_groups.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
            }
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
            uri::EOG => {
                self.eog = self.take::<EndOfGame>(data, now).filter(|e| e.game_id > 0);
                self.fetch_room(fx);
            }
            uri::HONOR_STEP => {
                self.honor_step = self.take::<PreEndOfGameStep>(data, now).map(|s| s.name).filter(|n| !n.is_empty())
            }
            uri::HONOR_BALLOT => {
                self.honor_ballot = data.and_then(|d| parse::<HonorBallot>(d).ok()).filter(|b| !b.candidates().is_empty());
            }
            uri::HONOR_ACK | uri::HONOR_RECOGNITION => {
                if let Some(d) = data {
                    let count = parse_honors_received(&d);
                    if count > self.honors_received {
                        self.honors_received = count;
                    }
                }
            }
            uri::HISTORY => {
                self.history_error = None;
                self.history = self.take::<MatchHistory>(data, now).map(|h| {
                    let mut games = h.games.games;
                    games.sort_by_key(|g| std::cmp::Reverse(g.game_creation));
                    games
                });
                if self.backdrop == 0 {
                    let last = self.history.iter().flatten().find_map(|g| g.participants.first());
                    self.backdrop = last.map_or(0, |p| p.champion_id * 1000);
                }
            }
            uri::QUEUES => {
                self.queues = parse_list(data.unwrap_or_default());
            }
            uri::CUSTOM_QUEUES => {
                self.custom_queues = data.and_then(|d| parse(d).ok());
            }
            uri::CUSTOM_QUEUES_NON_DEFAULT => {
                self.custom_non_default = data.and_then(|d| parse(d).ok());
            }
            uri::CHAMPIONS => self.champions = by_id(data, |c: &Champion| c.id),
            uri::SPELLS => self.spells = by_id(data, |s: &SummonerSpell| s.id),
            uri::PERKS => self.perks = by_id(data, |p: &Perk| p.id),
            uri::ITEMS => self.items = by_id(data, |i: &Item| i.id),
            uri::LANES => self.lanes = lanes(data),
            uri::STYLES => self.styles = self.take::<PerkStyles>(data, now).unwrap_or_default().styles,
            uri::VOICE_SESSIONS => self.apply_voice_sessions(data.as_ref()),
            uri::VOICE_SETTINGS => {
                if let Some(s) = data.and_then(|d| parse::<VoiceSettings>(d).ok()) {
                    self.voice_available = true;
                    if !self.voice_active {
                        self.voice_speaker_muted = s.is_muted;
                        self.voice_mic_muted = s.is_transmit_muted;
                    }
                }
            }
            _ => self.child_resource(u, data, now, fx),
        }
    }

    /// 列表里的单项更新，路径形如 `/lol-chat/v1/friends/<id>`。
    fn child_resource(&mut self, u: &str, data: Option<Value>, now: Millis, fx: &mut Effects) {
        if let Some(rest) = child(u, uri::FRIENDS) {
            upsert(&mut self.friends, &unescape(rest), data, |f: &Friend| &f.id);
        } else if let Some(rest) = child(u, uri::FRIEND_GROUPS) {
            if let Ok(id) = rest.parse::<i64>() {
                match data.and_then(|d| parse::<FriendGroup>(d).ok()) {
                    Some(group) => match self.friend_groups.iter_mut().find(|g| g.id == id) {
                        Some(slot) => *slot = group,
                        None => self.friend_groups.push(group),
                    },
                    None => self.friend_groups.retain(|g| g.id != id),
                }
                self.friend_groups.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
            }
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
        } else if let Some(rest) = u.strip_prefix(uri::REPLAY_METADATA_PREFIX) {
            if let Ok(game_id) = rest.trim_matches('/').parse::<i64>() {
                if let Some(mut meta) = data.and_then(|d| parse::<ReplayMetadata>(d).ok()) {
                    if meta.game_id == 0 {
                        meta.game_id = game_id;
                    }
                    self.replays.insert(game_id, meta);
                } else {
                    self.replays.remove(&game_id);
                }
            }
        } else if let Some(rest) = child(u, uri::VOICE_SESSIONS) {
            let sid = unescape(rest.split('/').next().unwrap_or_default());
            match data.and_then(|d| parse::<VoiceSession>(d).ok()) {
                Some(mut s) => {
                    if s.id.is_empty() {
                        s.id = sid;
                    }
                    self.apply_voice_session(s);
                }
                None if self.voice_session_id.as_deref() == Some(sid.as_str()) => {
                    self.voice_session_id = None;
                    self.voice_active = false;
                    self.voice_participants = 0;
                }
                None => {}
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
        let watching = self.open_chat.as_deref() == Some(&conversation)
            || self.room_id() == Some(&conversation)
            || self.lobby_chat_id() == Some(&conversation)
            || self.postgame_chat_id() == Some(&conversation);
        if countable && !watching {
            *self.unread.entry(conversation).or_default() += 1;
        }
    }

    pub fn is_mine(&self, m: &ChatMessage) -> bool {
        let id = self.me.as_ref().map_or(0, |s| s.summoner_id);
        (m.from_summoner_id != 0 && m.from_summoner_id == id)
            || self.chat_me.as_ref().is_some_and(|c| !c.id.is_empty() && c.id == m.from_id)
    }

    /// 最近一次发出的聊天，输入框据此决定清空还是留着。
    pub fn last_chat(&self) -> OpKey {
        OpKey::Chat(self.last_chat)
    }

    /// 选人房间的聊天会话。
    pub fn room_id(&self) -> Option<&String> {
        self.session.as_ref()?;
        self.conversations.iter().find(|c| c.kind == "championSelect").map(|c| &c.id)
    }

    /// 组队大厅（party / customGame）的队内聊天会话。
    pub fn lobby_chat_id(&self) -> Option<&String> {
        let lobby = self.lobby.as_ref()?;
        if !lobby.multi_user_chat_id.is_empty() {
            return Some(&lobby.multi_user_chat_id);
        }
        self.conversations.iter().find(|c| matches!(c.kind.as_str(), "party" | "customGame")).map(|c| &c.id)
    }

    /// 赛后结算页的聊天会话。
    pub fn postgame_chat_id(&self) -> Option<&String> {
        if self.eog.is_none() && !matches!(self.phase, Phase::PreEndOfGame | Phase::EndOfGame) {
            return None;
        }
        if let Some(eog) = &self.eog
            && !eog.multi_user_chat_id.is_empty()
        {
            return Some(&eog.multi_user_chat_id);
        }
        self.conversations.iter().find(|c| c.kind == "postGame").map(|c| &c.id)
    }

    fn fetch_room(&self, fx: &mut Effects) {
        for id in [self.room_id(), self.lobby_chat_id(), self.postgame_chat_id()].into_iter().flatten() {
            if !self.messages.contains_key(id) {
                self.fetch(&format!("{}/{id}/messages", uri::CONVERSATIONS), fx);
            }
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
        let after = |p| matches!(p, Phase::WaitingForStats | Phase::PreEndOfGame | Phase::EndOfGame);
        if !after(phase) {
            self.exiting_postgame = false;
            self.pending_postgame = None;
            self.honor_ballot = None;
            self.honors_received = 0;
            self.honored_players.clear();
            self.added_friends.clear();
            self.reported_players.clear();
            self.pending_honor = None;
            self.ops.forget(|k| {
                matches!(
                    k,
                    OpKey::ExitPostgame
                        | OpKey::PlayAgain
                        | OpKey::SkipHonor
                        | OpKey::Honor
                        | OpKey::AddFriend(_)
                        | OpKey::Report(_)
                )
            });
        }
        if !(after(old) && after(phase)) {
            self.stretch += 1;
        }
        self.late = false;
        let mut shown = false;
        match phase {
            Phase::GameStart | Phase::InGame if !old.in_game() => {
                self.eog = None;
                self.lp_change = None;
                self.honor_step = None;
                self.honor_ballot = None;
                self.honors_received = 0;
                self.honored_players.clear();
                self.added_friends.clear();
                self.reported_players.clear();
                self.pending_honor = None;
                fx.push(Effect::Poll(5_000));
                fx.push(Effect::Hide);
                if phase == Phase::InGame {
                    fx.push(Effect::ProbeNow);
                }
            }
            Phase::InGame => {
                // GameStart -> InGame：立刻探测原生界面是否在运行，以便稳定 8 秒后释放内存
                fx.push(Effect::ProbeNow);
            }
            Phase::None | Phase::Lobby if old.in_game() || after(old) => {
                fx.push(Effect::ProbeNow);
            }
            Phase::Matchmaking => {
                fx.push(Effect::Poll(SELECT_POLL));
            }
            Phase::ReadyCheck => {
                fx.push(Effect::Poll(READY_POLL));
                fx.push(Effect::ProbeNow);
                self.ux.nudge(now);
                // 就位确认推送先到时已经提过一次前台，不重复发聚焦
                if !self.ready.as_ref().is_some_and(|r| r.state == "InProgress") {
                    self.show(fx);
                    shown = true;
                }
            }
            Phase::Reconnect | Phase::Failed => {
                self.show(fx);
                shown = true;
            }
            Phase::ChampSelect => {
                fx.push(Effect::Poll(SELECT_POLL));
                fx.push(Effect::ProbeNow);
                self.ux.nudge(now);
                self.show(fx);
                shown = true;
                for u in [uri::SESSION, uri::CARDS, uri::PICKABLE, uri::BANNABLE, uri::SKINS, uri::CONVERSATIONS] {
                    self.fetch(u, fx);
                }
                if self.lanes.is_empty() {
                    self.fetch(uri::LANES, fx);
                }
            }
            Phase::PreEndOfGame => {
                self.fetch(uri::HONOR_STEP, fx);
                self.fetch(uri::HONOR_BALLOT, fx);
            }
            Phase::EndOfGame => {
                if self.exiting_postgame {
                    if !self.ops.busy(OpKey::ExitPostgame) {
                        self.exiting_postgame = false;
                        self.send_postgame(PostgameStep::DismissStats, "/lol-end-of-game/v1/state/dismiss-stats", now, fx);
                    }
                } else {
                    for u in [
                        uri::EOG,
                        uri::RANKED,
                        uri::LP_CHANGE,
                        uri::HONOR_BALLOT,
                        uri::HONOR_ACK,
                        uri::HONOR_RECOGNITION,
                        uri::CONVERSATIONS,
                    ] {
                        self.fetch(u, fx);
                    }
                }
                self.history = None;
            }
            _ => {}
        }
        if old.in_game() && !phase.in_game() && !shown {
            self.show(fx);
        }
        let fast = |p| matches!(p, Phase::Matchmaking | Phase::ReadyCheck | Phase::ChampSelect);
        if (old.in_game() || fast(old)) && !phase.in_game() && !fast(phase) {
            fx.push(Effect::Poll(1_500));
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
            // 阶段推送先到时已经提过一次前台了
            if self.phase != Phase::ReadyCheck {
                self.show(fx);
            }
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
            self.select_at = now;
            self.cards_retry = next.allow_subset_champion_picks.then_some(now + 1_000).filter(|_| self.cards.is_empty());
            for u in [uri::CARDS, uri::PICKABLE, uri::BANNABLE, uri::SKINS, uri::CONVERSATIONS] {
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
                        self.drop_card();
                        self.error("刚才的锁定没有生效，请再点一次".into(), now);
                    }
                }
            }
        }

        let my_champion = |b: &Option<Board>| b.as_ref().and_then(|b| b.me()).filter(|m| m.locked).map(|m| m.champion);
        let received_swaps = |b: &Option<Board>| {
            b.as_ref().map_or(0, |b| {
                b.allies.iter().flat_map(|s| &s.swaps).filter(|s| s.state == crate::champ::SwapState::Received).count()
            })
        };
        let before = my_champion(&self.board);
        let prev_stage = self.board.as_ref().map(|b| b.stage);
        let prev_swaps = received_swaps(&self.board);
        // 本地高亮：后台已确认、或目标动作已结束时，就以后台为准。
        if let Some((action, champion)) = self.hover {
            let still = next.actions.iter().flatten().find(|a| a.id == action && !a.completed);
            if still.is_none_or(|a| a.champion_id == champion) {
                self.hover = None;
            }
        }
        // 仅在真正拉起游戏前的 GAME_STARTING 阶段彻底停手；FINALIZATION（约 25-30 秒）仍保持只收起不关闭，
        // 避免最后 10 秒原生客户端弹出并固定盖住画面，同时绝不调用 kill-ux，无秒退风险。
        self.late |= next.timer.phase == "GAME_STARTING";
        let now_stage = board.stage;
        self.session = Some(next);
        self.board = Some(board);
        if my_champion(&self.board).is_some_and(|c| Some(c) != before) {
            self.fetch(uri::SKINS, fx);
        }
        // 轮到自己禁用、选人、收到交换请求或进入最后调整时，原生客户端常主动跳到前台；立刻加速探测与收起
        let new_swap = received_swaps(&self.board) > prev_swaps;
        if (new_swap || (Some(now_stage) != prev_stage && matches!(now_stage, Stage::MyBan | Stage::MyPick | Stage::Finalizing)))
            && !self.late
            && self.ux.mode == UxMode::Ours
        {
            self.ux.nudge(now);
            fx.push(Effect::ProbeNow);
        }
        self.fetch_room(fx);
        if self.pool_retry.is_none() && self.missing_pool().is_some() {
            self.pool_retry = Some(now);
        }
        self.guard_ux(now, fx);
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
        self.pickable.clear();
        self.bannable.clear();
        self.pool_retry = None;
        self.verify = None;
        self.cards.clear();
        self.cards_retry = None;
        self.calm_until = 0;
        // 上一局还在路上的读取结果不能带进下一局
        for u in [uri::CARDS, uri::PICKABLE, uri::BANNABLE] {
            self.bump(u);
        }
        self.ops.forget(|k| matches!(k, OpKey::CompleteAction(_) | OpKey::Swap(_) | OpKey::Bench(_)));
    }

    /// 断线：实时状态全部作废，静态数据和已读过的战绩保留。
    fn reset_live(&mut self) {
        self.connected = false;
        self.deal_offline();
        // 换账号也走这里，上一个账号的东西不能留
        let art = std::mem::take(&mut self.goods.art);
        self.goods = Goods { art, ..Default::default() };
        self.tft.clear_live();
        self.end_champ_select();
        self.phase = Phase::None;
        self.phase_known = false;
        self.me = None;
        self.backdrop = 0;
        self.lobby = None;
        self.switch = Default::default();
        self.pending_create = None;
        self.exiting_postgame = false;
        self.pending_postgame = None;
        self.search = None;
        self.ready = None;
        self.invites.clear();
        self.friends.clear();
        self.friend_groups.clear();
        self.conversations.clear();
        self.eog = None;
        self.honor_step = None;
        self.honor_ballot = None;
        self.honors_received = 0;
        self.honored_players.clear();
        self.added_friends.clear();
        self.reported_players.clear();
        self.pending_honor = None;
        self.claim_queue.clear();
        self.claim_active = None;
        self.claim_claimed = 0;
        self.claim_failed.clear();
        self.claim_auto_booted = false;
        self.replays.clear();
        self.voice_session_id = None;
        self.voice_active = false;
        self.voice_available = false;
        self.voice_mic_muted = false;
        self.voice_speaker_muted = false;
        self.voice_participants = 0;
        self.pending_voice = None;
        self.ops = Ops::default();
        self.revs.clear();
        self.ux.offline();
    }

    /// 让用户看到本程序。用户正在用官方界面，或两边并存时，不抢前台。
    fn show(&self, fx: &mut Effects) {
        fx.push(Effect::Show { focus: self.ux.may_steal_focus() });
    }

    fn zone(&self) -> Zone {
        match self.phase {
            _ if !self.phase_known => Zone::Unknown,
            // 会话还在就说明选人没真正结束，阶段推送可能只是早到了一步
            Phase::None | Phase::Lobby if self.session.is_none() => Zone::Calm,
            Phase::ChampSelect if self.late => Zone::HandsOff,
            Phase::Matchmaking
            | Phase::ReadyCheck
            | Phase::ChampSelect
            | Phase::WaitingForStats
            | Phase::PreEndOfGame
            | Phase::EndOfGame => Zone::Busy(self.stretch),
            Phase::InGame => Zone::InGame,
            Phase::GameStart | Phase::Reconnect => Zone::HandsOff,
            _ => Zone::Unknown,
        }
    }

    /// 当前是否应启用 Windows 事件驱动毫秒级压制原生客户端窗口：
    /// 接管期间一直接管窗口显示（选人末尾和进对局瞬间也不撤掉）：进对局时后台会重新拉起并显示官方界面，
    /// 撤掉压制它就会直接弹到加载/游戏画面上。压制只做纯窗口隐藏，不关进程、不碰游戏本体。
    pub fn should_suppress_ux(&self) -> bool {
        self.connected && self.ux.mode == UxMode::Ours && !self.ux.yielded
    }

    /// 人在大厅、没有排队也没有对局，可以趁空做点不急的事。
    pub(crate) fn at_ease(&self) -> bool {
        self.connected && self.zone() == Zone::Calm
    }

    fn guard_ux(&mut self, now: Millis, fx: &mut Effects) {
        let was = self.ux.mode;
        if !self.connected {
            return;
        }
        match self.ux.observe(self.ux_seen, self.zone(), now) {
            Some(UxAct::Kill) => self.post(OpKey::KillUx, "/riotclient/kill-ux", None, now, fx),
            Some(UxAct::Minimize) => {
                // 只收起官方界面，不再反复发 Show { focus: true }，避免与原生客户端来回互抢焦点
                self.post(OpKey::MinimizeUx, "/riotclient/ux-minimize", None, now, fx);
            }
            None => {}
        }
        if was != UxMode::GaveUp && self.ux.mode == UxMode::GaveUp {
            self.error("官方界面没能关掉".into(), now);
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
                if self.ux_running && !self.ux.in_calm() {
                    let text = "官方界面已收起";
                    self.toast(ToastKind::Info, text.into(), now);
                }
            }
            Intent::HandBack => {
                self.ux.hand_back();
                if self.ux_running {
                    self.post(OpKey::ShowUx, "/riotclient/ux-show", None, now, f);
                } else {
                    self.post(OpKey::LaunchUx, "/riotclient/launch-ux", None, now, f);
                }
            }
            Intent::KeepUx(keep) => {
                self.ux.keep = keep;
                self.guard_ux(now, f);
            }
            Intent::QuitClient => {
                if !self.phase.in_game() {
                    self.ux.hand_back();
                    self.post(OpKey::QuitClient, "/process-control/v1/process/quit", None, now, f);
                }
            }
            Intent::CreateQueue(_) | Intent::CreatePractice | Intent::CreateCustom { .. } | Intent::CreateCustomAram => {
                self.enter_room(intent, now, f)
            }
            Intent::AddBot { team, champion } => {
                let body = json!({ "botDifficulty": "MEDIUM", "championId": champion, "teamId": team.to_string() });
                self.post(OpKey::AddBot, "/lol-lobby/v1/lobby/custom/bots", Some(body), now, f);
            }
            Intent::RemoveBot(internal) => {
                if !internal.is_empty() {
                    self.request(
                        OpKey::RemoveBot,
                        Method::Delete,
                        &format!("/lol-lobby/v1/lobby/custom/bots/{internal}"),
                        None,
                        now,
                        f,
                    );
                }
            }
            Intent::SwitchTeams => self.post(OpKey::SwitchTeams, "/lol-lobby/v1/lobby/custom/switch-teams", None, now, f),
            Intent::StartCustom => self.post(OpKey::StartSearch, "/lol-lobby/v1/lobby/custom/start-champ-select", None, now, f),
            Intent::LeaveLobby => {
                if matches!(self.phase, Phase::WaitingForStats | Phase::PreEndOfGame | Phase::EndOfGame) {
                    self.exit_postgame(now, f);
                } else {
                    self.request(OpKey::LeaveLobby, Method::Delete, uri::LOBBY, None, now, f);
                    self.leave_room(now);
                }
            }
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
            Intent::Take(champion) => {
                let action = self.board.as_ref().and_then(|b| b.my_action.as_ref()).map(|a| a.id);
                let free = |id| {
                    !self.ops.busy(OpKey::CompleteAction(id))
                        && !matches!(self.ops.state(OpKey::CompleteAction(id)), Some(OpState::Done))
                };
                if let Some(id) = action.filter(|&id| now >= self.calm_until && free(id) && self.can_pick(champion)) {
                    self.hover = Some((id, champion));
                    self.calm_until = now + CALM;
                    return self.act(Intent::Lock, now);
                }
            }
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
            Intent::Bench(champion) => {
                if self.bench_open(champion) {
                    self.post(OpKey::Bench(champion), &format!("{CS}/bench/swap/{champion}"), None, now, f);
                }
            }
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
            Intent::Skin(_) if now < self.calm_until => {}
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
                    self.last_chat = self.chat_seq;
                    // 发送人由后台自己填。fromId 要的是文字，曾经误发成数字，整条被拒
                    let message = json!({ "body": body, "type": "chat" });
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
            Intent::Promote(id) => self.post(OpKey::Promote(id), &format!("{}/members/{id}/promote", uri::LOBBY), None, now, f),
            Intent::SkipHonor => {
                if let Some(step) = self.honor_step.clone() {
                    self.post(OpKey::SkipHonor, &format!("/lol-pre-end-of-game/v1/complete/{step}"), None, now, f);
                } else if self.phase == Phase::PreEndOfGame {
                    self.post(OpKey::SkipHonor, "/lol-pre-end-of-game/v1/skip-pre-end-of-game", None, now, f);
                }
            }
            Intent::HonorPlayer { game_id, summoner_id, puuid, category } => {
                let category = if category.is_empty() { "HEART".into() } else { category };
                let body = json!({
                    "gameId": game_id,
                    "honorCategory": category,
                    "summonerId": summoner_id,
                    "puuid": puuid
                });
                self.pending_honor = Some(summoner_id);
                self.post(OpKey::Honor, uri::HONOR_PLAYER, Some(body), now, f);
            }
            Intent::AddFriend { summoner_id, puuid, game_name, tag_line } => {
                let body = json!({
                    "gameName": game_name,
                    "tagLine": tag_line,
                    "puuid": puuid,
                    "summonerId": summoner_id
                });
                self.post(OpKey::AddFriend(summoner_id), uri::FRIEND_REQUESTS, Some(body), now, f);
            }
            Intent::ReportPlayer { game_id, summoner_id, puuid, categories } => {
                if !categories.is_empty() {
                    let body = json!({
                        "gameId": game_id,
                        "offenderSummonerId": summoner_id,
                        "offenderPuuid": puuid,
                        "categories": categories,
                        "comment": ""
                    });
                    self.post(OpKey::Report(summoner_id), uri::EOG_REPORTS, Some(body), now, f);
                }
            }
            Intent::PlayAgain => self.post(OpKey::PlayAgain, "/lol-lobby/v2/play-again", None, now, f),
            Intent::ExitPostgame => self.exit_postgame(now, f),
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
            Intent::ClaimAllRewards => self.start_batch_claim(false, now, f),
            Intent::SetAutoClaimRewards(on) => {
                self.auto_claim_rewards = on;
                if on {
                    self.claim_failed.clear();
                    if self.connected && self.me.is_some() {
                        if *self.goods.load(Section::Missions) == goods::Load::Idle {
                            self.claim_auto_booted = true;
                            self.load_section(Section::Missions, f);
                        } else {
                            self.maybe_auto_claim(now, f);
                        }
                    }
                }
            }
            Intent::Prepare(kind) => self.deal_open(kind, now, f),
            Intent::Commit => self.deal_commit(now, f),
            Intent::CloseDeal => self.deal_close(f),
            Intent::EquipTft { slot, item_id } => self.equip_tft(slot, item_id, now, f),
            Intent::LoadReplay(game_id) => {
                if self.connected && game_id > 0 {
                    self.fetch(&format!("{}{game_id}", uri::REPLAY_METADATA_PREFIX), f);
                }
            }
            Intent::DownloadReplay(game_id) => {
                if game_id > 0 {
                    self.post(
                        OpKey::ReplayDownload(game_id),
                        &format!("{}{game_id}/download", uri::REPLAY_ROFLS_PREFIX),
                        Some(json!({ "componentType": "match-history" })),
                        now,
                        f,
                    );
                }
            }
            Intent::WatchReplay(game_id) => {
                if game_id > 0 {
                    self.post(
                        OpKey::ReplayWatch(game_id),
                        &format!("{}{game_id}/watch", uri::REPLAY_ROFLS_PREFIX),
                        Some(json!({ "componentType": "match-history" })),
                        now,
                        f,
                    );
                }
            }
            Intent::SetVoiceMicMuted(muted) => self.send_voice_mute(true, muted, false, now, f),
            Intent::SetVoiceSpeakerMuted(muted) => self.send_voice_mute(false, muted, false, now, f),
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
        if board.form == Form::Cards {
            return board.my_action.is_some() && self.cards.contains(&champion);
        }
        self.offered(champion) && !board.taken(champion)
    }

    /// 这个英雄该不该出现在格子里：轮到禁用时看可禁用的，否则看可选的。
    ///
    /// 可禁用清单在点下第一个英雄之前往往只有一个 -1（空禁）。照着它画，格子就是空的，
    /// 用户点不了第一下，清单也就永远不来。所以没有真清单时先列出全部英雄，能不能禁由后台判断。
    pub fn offered(&self, champion: i64) -> bool {
        if self.guessing_bans() {
            return ORDINARY.contains(&champion) && self.champions.contains_key(&champion);
        }
        let banning = self.board.as_ref().is_some_and(Board::banning);
        (if banning { &self.bannable } else { &self.pickable }).contains(&champion)
    }

    /// 正用全部英雄顶替可禁用清单。
    pub fn guessing_bans(&self) -> bool {
        self.bannable.is_empty() && self.board.as_ref().is_some_and(Board::banning)
    }

    /// 轮到我了，却还没有对应的英雄清单。
    fn missing_pool(&self) -> Option<&'static str> {
        let board = self.board.as_ref().filter(|b| b.form == Form::Grid)?;
        match board.stage {
            Stage::MyBan if self.bannable.is_empty() => Some(uri::BANNABLE),
            Stage::MyPick if self.pickable.is_empty() => Some(uri::PICKABLE),
            _ => None,
        }
    }

    /// 备战席上的这个英雄现在能不能换。选卡片阶段只能换回自己那几张，之后全都可以；不做前端冷却限制，直接交由后台响应。
    pub fn bench_open(&self, champion: i64) -> bool {
        self.bench_allowed(champion) && !self.bench_busy()
    }

    fn bench_allowed(&self, champion: i64) -> bool {
        let (Some(s), Some(board)) = (&self.session, &self.board) else { return false };
        s.bench_enabled
            && s.bench_champions.iter().any(|b| b.champion_id == champion)
            && board.my_action.is_none()
            && board.me().is_some_and(|m| m.champion > 0)
            && board.stage != Stage::Starting
            && self.bench_unsealed(champion)
            && (self.pickable.is_empty() || self.pickable.contains(&champion))
    }

    pub fn bench_busy(&self) -> bool {
        self.session.iter().flat_map(|s| &s.bench_champions).any(|b| self.ops.busy(OpKey::Bench(b.champion_id)))
    }

    fn bench_unsealed(&self, champion: i64) -> bool {
        let Some(board) = &self.board else { return false };
        board.stage == Stage::Finalizing || board.form == Form::Bench || self.cards.contains(&champion)
    }

    /// 卡片没选成：取消高亮，几张都恢复可点。
    fn drop_card(&mut self) {
        if self.board.as_ref().is_some_and(|b| b.form == Form::Cards) {
            self.hover = None;
        }
    }

    /// 当前对局模式，例如 CLASSIC、ARAM、KIWI、PRACTICETOOL、TFT。
    pub fn game_mode(&self) -> &str {
        let config = self.lobby.as_ref().map(|l| &l.game_config);
        let queue = self.session.as_ref().map(|s| s.queue_id).filter(|&q| q > 0).or(config.map(|c| c.queue_id)).unwrap_or(0);
        config
            .map(|c| c.game_mode.as_str())
            .filter(|m| !m.is_empty())
            .or_else(|| self.queues.iter().find(|q| q.id == queue).map(|q| q.game_mode.as_str()))
            .unwrap_or("CLASSIC")
    }

    /// 当前选人是否使用局外符文页。海克斯大乱斗（KIWI / 2400）使用局内强化符文，不显示符文页选择。
    pub fn has_runes(&self) -> bool {
        let queue = self
            .session
            .as_ref()
            .map(|s| s.queue_id)
            .filter(|&q| q > 0)
            .or_else(|| self.lobby.as_ref().map(|l| l.game_config.queue_id))
            .unwrap_or(0);
        self.game_mode() != "KIWI" && queue != 2400
    }

    /// 选人界面缺了关键的东西，用户在这里选不了英雄。界面据此说明，并给出切回官方界面的按钮。
    pub fn trouble(&self, now: Millis) -> Option<&'static str> {
        let (s, board) = (self.session.as_ref()?, self.board.as_ref()?);
        const KNOWN: [&str; 3] = ["ban", "pick", "ten_bans_reveal"];
        let mine = |a: &&Action| a.actor_cell_id == s.local_player_cell_id && a.actor_cell_id >= 0;
        if s.is_spectating || board.stage == Stage::Starting {
            return None;
        }
        if s.actions.iter().flatten().filter(mine).any(|a| a.is_in_progress && !a.completed && !KNOWN.contains(&a.kind.as_str()))
        {
            return Some("暂不支持这个模式");
        }
        if now < self.select_at + PATIENCE {
            return None;
        }
        let picking = board.stage == Stage::MyPick;
        let empty = board.me().is_none_or(|m| m.champion == 0);
        let no_pick = !s.actions.iter().flatten().filter(mine).any(|a| a.kind == "pick");
        match board.form {
            Form::Cards if picking && self.cards.is_empty() => Some("没有读到英雄卡片"),
            Form::Grid if self.guessing_bans() && self.champions.is_empty() => Some("没有读到英雄"),
            Form::Grid if picking && self.pickable.is_empty() => Some("没有读到可选英雄"),
            Form::Grid if no_pick && empty && board.stage != Stage::Planning => Some("暂不支持这个模式"),
            Form::Bench if empty => Some("没有读到你的英雄"),
            _ => None,
        }
    }

    /// 悬停请求同一时刻只有一个在途，连点时只补发最后一个。
    fn hover_champion(&mut self, champion: i64, now: Millis, fx: &mut Effects) {
        let Some(target) = self.board.as_ref().and_then(|b| b.hover_target.clone()) else { return };
        if self.ops.busy(OpKey::CompleteAction(target.id)) || !self.can_pick(champion) {
            return;
        }
        if self.board.as_ref().is_some_and(|b| b.form == Form::Cards) {
            // 卡片点一下就是选定，走 `Take`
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

    pub(crate) fn create_room(&mut self, intent: &Intent, tried_fallback: bool, now: Millis, fx: &mut Effects) {
        match *intent {
            Intent::CreateQueue(id) => {
                self.send_create_queue(id, tried_fallback, now, fx);
            }
            Intent::CreatePractice | Intent::CreateCustom { .. } | Intent::CreateCustomAram => {
                let (body, legacy) = self.build_custom_lobby_body(intent, now, None);
                self.send_create_custom(intent.clone(), body, legacy, tried_fallback, now, fx);
            }
            _ => {}
        }
    }

    fn send_create_queue(&mut self, id: i64, tried_fallback: bool, now: Millis, fx: &mut Effects) {
        if !self.connected {
            self.error(format!("{}失败：没有连上客户端", OpKey::CreateLobby.label()), now);
            return;
        }
        if let Some(op) = self.ops.begin(OpKey::CreateLobby, now) {
            self.pending_create = Some(PendingCreate { op, intent: Intent::CreateQueue(id), legacy: false, tried_fallback });
            fx.push(Effect::Send { op, method: Method::Post, path: uri::LOBBY.into(), body: Some(json!({ "queueId": id })) });
        }
    }

    fn send_create_custom(
        &mut self,
        intent: Intent,
        body: Value,
        legacy: bool,
        tried_fallback: bool,
        now: Millis,
        fx: &mut Effects,
    ) {
        if !self.connected {
            self.error(format!("{}失败：没有连上客户端", OpKey::CreateLobby.label()), now);
            return;
        }
        if let Some(op) = self.ops.begin(OpKey::CreateLobby, now) {
            self.pending_create = Some(PendingCreate { op, intent, legacy, tried_fallback });
            fx.push(Effect::Send { op, method: Method::Post, path: uri::LOBBY.into(), body: Some(body) });
        }
    }

    /// 构造训练模式 / 自定义房间建房请求体：
    /// 优先按实时 16.x 官方客户端（`rcp-fe-lol-parties`）协议发送 `queueId` + `customGameLobby`（并从 `/lol-game-queues/v1/custom` 动态读取模式与 mutator）；
    /// 若服务端明确返回旧版小号 mutator（< 1000）或触发一次降级重试，则切换为旧版 `isCustom: true` 结构。
    fn build_custom_lobby_body(&self, intent: &Intent, now: Millis, force_legacy: Option<bool>) -> (Value, bool) {
        let base = self.me.as_ref().map(|m| sanitize_lobby_owner(m.name())).unwrap_or_default();
        let suffix = (now / 100) % 1_000;
        let policy = self.custom_spectator_policy();
        let region = self.custom_server_region();
        let (map_id, game_mode, default_queue, default_legacy_mutator, practice) = match *intent {
            Intent::CreatePractice => (11, "PRACTICETOOL", 3140, 1, true),
            Intent::CreateCustom { draft: true } => (11, "CLASSIC", 3110, 2, false),
            Intent::CreateCustom { draft: false } => (11, "CLASSIC", 3100, 1, false),
            Intent::CreateCustomAram => (12, "ARAM", 3220, 4, false),
            _ => return (Value::Null, false),
        };
        let discovered = self.resolve_custom_mutator(intent, map_id, game_mode);
        let legacy = force_legacy.unwrap_or_else(|| discovered.is_some_and(|id| id > 0 && id < 1_000) && !practice);
        let lobby_name = if practice {
            if base.is_empty() { format!("训练房间 {suffix:03}") } else { format!("{base}的训练 {suffix:03}") }
        } else if base.is_empty() {
            format!("自定义房间 {suffix:03}")
        } else {
            format!("{base}的房间 {suffix:03}")
        };
        let password = if practice { Value::Null } else { json!(format!("{:04}", now % 10_000)) };
        if legacy {
            let mutator_id = discovered.filter(|&id| id > 0 && id < 1_000).unwrap_or(default_legacy_mutator);
            let legacy_pw = if practice { json!("") } else { password };
            let body = json!({
                "customGameLobby": {
                    "configuration": {
                        "gameMode": game_mode,
                        "gameMutator": "",
                        "gameServerRegion": region,
                        "mapId": map_id,
                        "mutators": { "id": mutator_id },
                        "spectatorPolicy": policy,
                        "teamSize": 5
                    },
                    "lobbyName": lobby_name,
                    "lobbyPassword": legacy_pw
                },
                "isCustom": true
            });
            return (body, true);
        }
        let queue_id = if practice {
            self.resolve_practice_queue_id().unwrap_or(default_queue)
        } else {
            discovered.filter(|&id| id >= 1_000).unwrap_or(default_queue)
        };
        let mutator_id = if practice { 1 } else { queue_id };
        let mut config = json!({
            "gameMode": game_mode,
            "gameMutator": "",
            "gameServerRegion": region,
            "mapId": map_id,
            "mutators": { "id": mutator_id },
            "spectatorDelayEnabled": false,
            "spectatorPolicy": policy,
            "teamSize": 5,
            "hidePublicly": true
        });
        if !practice {
            config["aramMapMutator"] = json!("NONE");
        }
        let body = json!({
            "queueId": queue_id,
            "customGameLobby": {
                "configuration": config,
                "lobbyName": lobby_name,
                "hidePublicly": true,
                "lobbyPassword": password
            }
        });
        (body, false)
    }

    fn custom_subcategories(&self) -> impl Iterator<Item = &CustomGameSubcategory> {
        self.custom_queues.iter().chain(&self.custom_non_default).flat_map(|c| c.subcategories.iter())
    }

    fn resolve_practice_queue_id(&self) -> Option<i64> {
        self.custom_subcategories()
            .filter(|s| s.game_mode == "PRACTICETOOL")
            .flat_map(|s| s.mutators.iter())
            .map(|m| m.id)
            .find(|&id| id >= 1_000)
            .or_else(|| self.queues.iter().find(|q| q.game_mode == "PRACTICETOOL" && q.id >= 1_000).map(|q| q.id))
    }

    fn resolve_custom_mutator(&self, intent: &Intent, map_id: i64, game_mode: &str) -> Option<i64> {
        let mutators: Vec<&CustomGameMutator> = self
            .custom_subcategories()
            .filter(|s| s.map_id == map_id && s.game_mode == game_mode)
            .flat_map(|s| s.mutators.iter())
            .collect();
        if mutators.is_empty() {
            return None;
        }
        let matches = |m: &&CustomGameMutator| -> bool {
            let n = m.name.as_str();
            let p = m.pick_mode.as_str();
            match *intent {
                Intent::CreateCustom { draft: true } => {
                    matches!(n, "GAME_CFG_DRAFT_STD" | "GAME_CFG_TEAM_BUILDER_DRAFT" | "TeamBuilderDraftPickStrategy")
                        || matches!(p, "DraftModePickStrategy" | "TeamBuilderDraftPickStrategy")
                }
                Intent::CreateCustom { draft: false } => {
                    matches!(n, "GAME_CFG_PICK_BLIND" | "GAME_CFG_TEAM_BUILDER_BLIND" | "SimulPickStrategy")
                        || matches!(p, "SimulPickStrategy" | "BlindPickStrategy")
                }
                Intent::CreateCustomAram => {
                    matches!(n, "GAME_CFG_PICK_RANDOM" | "GAME_CFG_TEAM_BUILDER_RANDOM" | "AllRandomPickStrategy")
                        || p == "AllRandomPickStrategy"
                }
                Intent::CreatePractice => true,
                _ => false,
            }
        };
        mutators.iter().copied().find(matches).map(|m| m.id)
    }

    fn custom_spectator_policy(&self) -> &str {
        let policies = self.custom_queues.as_ref().map(|c| c.spectator_policies.as_slice()).unwrap_or_default();
        if policies.is_empty() || policies.iter().any(|p| p == "AllAllowed") {
            "AllAllowed"
        } else {
            policies.first().map_or("AllAllowed", String::as_str)
        }
    }

    fn custom_server_region(&self) -> &str {
        self.custom_queues.as_ref().and_then(|c| c.game_server_regions.iter().find(|r| !r.is_empty())).map_or("", String::as_str)
    }

    pub(crate) fn exit_postgame(&mut self, now: Millis, fx: &mut Effects) {
        match self.phase {
            Phase::PreEndOfGame => {
                self.exiting_postgame = true;
                self.send_postgame(PostgameStep::SkipPreEog, "/lol-pre-end-of-game/v1/skip-pre-end-of-game", now, fx);
            }
            Phase::EndOfGame | Phase::WaitingForStats => {
                self.exiting_postgame = false;
                self.send_postgame(PostgameStep::DismissStats, "/lol-end-of-game/v1/state/dismiss-stats", now, fx);
            }
            Phase::Lobby => {
                self.request(OpKey::LeaveLobby, Method::Delete, uri::LOBBY, None, now, fx);
                self.leave_room(now);
            }
            _ => {}
        }
    }

    fn send_postgame(&mut self, step: PostgameStep, path: &str, now: Millis, fx: &mut Effects) {
        if !self.connected {
            self.error(format!("{}失败：没有连上客户端", OpKey::ExitPostgame.label()), now);
            return;
        }
        if let Some(op) = self.ops.begin(OpKey::ExitPostgame, now) {
            self.pending_postgame = Some((op, step));
            fx.push(Effect::Send { op, method: Method::Post, path: path.into(), body: None });
        }
    }

    fn post(&mut self, key: OpKey, path: &str, body: Option<Value>, now: Millis, fx: &mut Effects) {
        self.request(key, Method::Post, path, body, now, fx);
    }

    pub(crate) fn request(&mut self, key: OpKey, method: Method, path: &str, body: Option<Value>, now: Millis, fx: &mut Effects) {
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
            } else if self.missing_pool().is_some() {
                // 点下第一个英雄后，后台才给出真清单
                self.pool_retry = Some(now);
            }
            return;
        }
        if op & DEAL_BIT != 0 {
            return self.deal_sent(op, result, now, fx);
        }
        let (status_code, status_message) = match &result {
            Err(HttpError::Status { status, message }) => (Some(*status), message.as_str()),
            _ => (None, ""),
        };
        let Some((key, state)) = self.ops.finish(op, result.as_ref().map(drop), now) else { return };
        let pending_create = self.pending_create.take_if(|p| p.op == op);
        let pending_postgame = self.pending_postgame.take_if(|(id, _)| *id == op).map(|(_, step)| step);
        let pending_voice = self.pending_voice.take_if(|(id, ..)| *id == op);
        match state {
            OpState::Checking { .. } => {
                self.error(format!("{}：没有收到结果，正在核对…", key.label()), now);
                self.recheck(now, fx);
            }
            // 收不起来就让它留着，不值得打断用户；结果已经写进日志
            OpState::Failed(_) if key == OpKey::MinimizeUx => {}
            // 离开房间时后台回 404 / LOBBY_NOT_FOUND 说明后台已无房间（对照官方 rcp-fe-lol-parties 处理：直接清本地状态并放行后续建房）
            OpState::Failed(_)
                if key == OpKey::LeaveLobby
                    && (status_code == Some(404) || status_message.to_ascii_lowercase().contains("lobby_not_found")) =>
            {
                self.ops.forget(|k| k == OpKey::LeaveLobby);
                self.clear_missing_lobby();
            }
            // 仅在后台明确以 4xx 拒绝 kill-ux（常见于部分外服环境）时自动降级为只收起；瞬时超时/连接波动不锁死
            OpState::Failed(_) if key == OpKey::KillUx => {
                if status_code.is_some_and(|s| (400..500).contains(&s)) {
                    self.ux.kill_failed(now);
                    self.guard_ux(now, fx);
                }
            }
            OpState::Failed(_) if matches!(key, OpKey::TftCosmetic(_)) && self.tft_sent(op, false, now, fx) => {}
            // 常规/云顶队列建房若因旧房/跨模式状态冲突被拒，自动执行一次“先退旧房再重建”恢复
            OpState::Failed(_)
                if key == OpKey::CreateLobby
                    && pending_create
                        .as_ref()
                        .is_some_and(|p| matches!(p.intent, Intent::CreateQueue(_)) && !p.tried_fallback)
                    && is_lobby_conflict_error(status_code, status_message, self.lobby.is_some()) =>
            {
                let p = pending_create.expect("已检查存在");
                self.retry_create_after_leave(p.intent, now, fx);
            }
            // 训练模式/自定义建房若遭服务端状态码拒绝，自动在 16.x queueId 与旧版 isCustom 协议之间降级重试一次
            OpState::Failed(_)
                if key == OpKey::CreateLobby
                    && status_code.is_some()
                    && pending_create
                        .as_ref()
                        .is_some_and(|p| !matches!(p.intent, Intent::CreateQueue(_)) && !p.tried_fallback) =>
            {
                let p = pending_create.expect("已检查存在");
                let (body, next_legacy) = self.build_custom_lobby_body(&p.intent, now, Some(!p.legacy));
                self.send_create_custom(p.intent, body, next_legacy, true, now, fx);
            }
            // 结算页点击“再来一局”在自定义/训练模式或已关闭队列中会被后台拒绝，按官方客户端做法自动降级退回大厅
            OpState::Failed(_)
                if key == OpKey::PlayAgain
                    && status_code.is_some()
                    && matches!(self.phase, Phase::WaitingForStats | Phase::PreEndOfGame | Phase::EndOfGame) =>
            {
                self.exit_postgame(now, fx);
            }
            // 结算/点赞页“回到大厅”链路容错降级
            OpState::Failed(_)
                if key == OpKey::ExitPostgame
                    && status_code.is_some()
                    && pending_postgame.is_some()
                    && self.retry_exit_postgame(pending_postgame.unwrap(), now, fx) => {}
            // 队内语音 PUT /sessions/{id} 在部分版本返回 404/405 时降级到 /settings
            OpState::Failed(_)
                if matches!(key, OpKey::VoiceMic | OpKey::VoiceSpeaker)
                    && matches!(status_code, Some(404 | 405))
                    && pending_voice.is_some_and(|(_, _, _, used_session)| used_session) =>
            {
                let (_, is_mic, target_muted, _) = pending_voice.expect("已检查存在");
                self.send_voice_mute(is_mic, target_muted, true, now, fx);
            }
            OpState::Failed(why) => {
                let text = if key == OpKey::CreateLobby {
                    let is_custom = pending_create.as_ref().is_some_and(|p| !matches!(p.intent, Intent::CreateQueue(_)));
                    format_create_lobby_error(status_code, &why, is_custom)
                } else {
                    format!("{}失败：{why}", key.label())
                };
                self.error(text, now);
                if matches!(key, OpKey::CompleteAction(_)) {
                    self.drop_card();
                }
                if key == OpKey::StartSearch {
                    self.fetch(uri::SEARCH, fx);
                }
                if key == OpKey::ExitPostgame {
                    self.exiting_postgame = false;
                    self.fetch(uri::PHASE, fx);
                    self.fetch(uri::LOBBY, fx);
                }
                if key == OpKey::Honor {
                    self.pending_honor = None;
                }
                if key == OpKey::ClaimReward {
                    if let Some(job) = self.claim_active.take() {
                        self.claim_failed.insert(job.key());
                    }
                    self.pump_claim_queue(now, fx);
                }
            }
            OpState::Done => match key {
                OpKey::SavePage | OpKey::DeletePage | OpKey::SelectPage => self.fetch(uri::PAGES, fx),
                OpKey::CompleteAction(id) => self.verify = Some((id, now + VERIFY_MS)),
                OpKey::Invite(_) => self.toast(ToastKind::Info, "邀请已发出".into(), now),
                OpKey::Promote(_) => self.toast(ToastKind::Info, "已转移房主".into(), now),
                OpKey::Honor => {
                    if let Some(sid) = self.pending_honor.take() {
                        self.honored_players.insert(sid);
                    }
                    self.toast(ToastKind::Info, "已点赞".into(), now);
                    self.fetch(uri::HONOR_ACK, fx);
                }
                OpKey::AddFriend(sid) => {
                    self.added_friends.insert(sid);
                    self.toast(ToastKind::Info, "好友申请已发送".into(), now);
                }
                OpKey::Report(sid) => {
                    self.reported_players.insert(sid);
                    self.toast(ToastKind::Info, "已提交举报".into(), now);
                }
                OpKey::ClaimReward => {
                    self.claim_active = None;
                    self.claim_claimed += 1;
                    self.pump_claim_queue(now, fx);
                }
                OpKey::TftCosmetic(_) => {
                    self.tft_sent(op, true, now, fx);
                }
                OpKey::ReplayDownload(game_id) => {
                    self.replays.entry(game_id).or_insert_with(|| ReplayMetadata {
                        game_id,
                        state: "downloading".into(),
                        download_progress: 0,
                    });
                    self.fetch(&format!("{}{game_id}", uri::REPLAY_METADATA_PREFIX), fx);
                }
                OpKey::ReplayWatch(_) => {
                    self.toast(ToastKind::Info, "正在打开回放".into(), now);
                }
                OpKey::VoiceMic | OpKey::VoiceSpeaker => {
                    if let Some((_, is_mic, muted, _)) = pending_voice {
                        self.voice_available = true;
                        if is_mic {
                            self.voice_mic_muted = muted;
                        } else {
                            self.voice_speaker_muted = muted;
                        }
                    }
                    self.fetch(uri::VOICE_SESSIONS, fx);
                    self.fetch(uri::VOICE_SETTINGS, fx);
                }
                OpKey::ExitPostgame => match pending_postgame {
                    Some(PostgameStep::SkipPreEog | PostgameStep::CompleteHonor)
                        if self.exiting_postgame && matches!(self.phase, Phase::EndOfGame | Phase::WaitingForStats) =>
                    {
                        self.exiting_postgame = false;
                        self.send_postgame(PostgameStep::DismissStats, "/lol-end-of-game/v1/state/dismiss-stats", now, fx);
                    }
                    Some(PostgameStep::DismissStats | PostgameStep::DeclinePlayAgain) => {
                        self.fetch(uri::PHASE, fx);
                        self.fetch(uri::LOBBY, fx);
                    }
                    _ => {}
                },
                _ => {}
            },
            OpState::InFlight { .. } => {}
        }
    }

    fn retry_exit_postgame(&mut self, failed: PostgameStep, now: Millis, fx: &mut Effects) -> bool {
        match failed {
            PostgameStep::SkipPreEog => {
                if let Some(step) = self.honor_step.clone() {
                    self.send_postgame(PostgameStep::CompleteHonor, &format!("/lol-pre-end-of-game/v1/complete/{step}"), now, fx);
                    true
                } else {
                    self.exiting_postgame = false;
                    self.send_postgame(PostgameStep::DismissStats, "/lol-end-of-game/v1/state/dismiss-stats", now, fx);
                    true
                }
            }
            PostgameStep::CompleteHonor => {
                self.exiting_postgame = false;
                self.send_postgame(PostgameStep::DismissStats, "/lol-end-of-game/v1/state/dismiss-stats", now, fx);
                true
            }
            PostgameStep::DismissStats => {
                self.send_postgame(PostgameStep::DeclinePlayAgain, "/lol-lobby/v2/play-again-decline", now, fx);
                true
            }
            PostgameStep::DeclinePlayAgain => false,
        }
    }

    fn maybe_auto_claim(&mut self, now: Millis, fx: &mut Effects) {
        if !self.auto_claim_rewards || !self.connected || self.phase.in_game() {
            return;
        }
        self.start_batch_claim(true, now, fx);
    }

    fn start_batch_claim(&mut self, auto: bool, now: Millis, fx: &mut Effects) {
        if !self.connected {
            if !auto {
                self.error(format!("{}失败：没有连上客户端", OpKey::ClaimReward.label()), now);
            }
            return;
        }
        if !auto {
            self.claim_failed.clear();
        }
        for job in self.unambiguous_claims() {
            let key = job.key();
            if auto && self.claim_failed.contains(&key) {
                continue;
            }
            if self.claim_active.as_ref().is_some_and(|a| a.key() == key) || self.claim_queue.iter().any(|q| q.key() == key) {
                continue;
            }
            self.claim_queue.push_back(job);
        }
        if !self.ops.busy(OpKey::ClaimReward) && !self.claim_queue.is_empty() {
            self.claim_claimed = 0;
            self.pump_claim_queue(now, fx);
        }
    }

    fn pump_claim_queue(&mut self, now: Millis, fx: &mut Effects) {
        if self.ops.busy(OpKey::ClaimReward) {
            return;
        }
        if let Some(job) = self.claim_queue.pop_front() {
            let (method, path, body) = match &job {
                ClaimJob::Mission { id, groups } => {
                    (Method::Put, format!("/lol-missions/v1/player/{id}"), Some(json!({ "rewardGroups": groups })))
                }
                ClaimJob::Grant { id, reward_group_id, picks } => (
                    Method::Post,
                    format!("/lol-rewards/v1/grants/{id}/select"),
                    Some(json!({ "grantId": id, "rewardGroupId": reward_group_id, "selections": picks })),
                ),
                ClaimJob::Track { event } => (Method::Post, goods::uri::track(event, "claim-all"), None),
            };
            self.claim_active = Some(job);
            self.request(OpKey::ClaimReward, method, &path, body, now, fx);
            return;
        }
        if self.claim_claimed > 0 {
            let count = self.claim_claimed;
            self.claim_claimed = 0;
            self.toast(ToastKind::Info, format!("已领取 {count} 项奖励"), now);
            self.fetch(goods::uri::MISSIONS, fx);
            self.fetch(goods::uri::GRANTS, fx);
            self.fetch(goods::uri::EVENTS, fx);
            for event in self.goods.events.iter().map(|e| e.event_id.clone()).collect::<Vec<_>>() {
                self.fetch(&goods::uri::track(&event, "items"), fx);
                self.fetch(&goods::uri::track(&event, "bonus-items"), fx);
            }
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

    pub(crate) fn error(&mut self, text: String, now: Millis) {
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

    fn apply_voice_sessions(&mut self, data: Option<&Value>) {
        let Some(data) = data else {
            self.voice_session_id = None;
            self.voice_active = false;
            self.voice_participants = 0;
            return;
        };
        self.voice_available = true;
        let list: Vec<VoiceSession> = if let Some(arr) = data.as_array() {
            arr.iter().filter_map(|v| parse::<VoiceSession>(v.clone()).ok()).collect()
        } else if let Some(map) = data.as_object() {
            map.iter()
                .filter_map(|(k, v)| {
                    let mut s = parse::<VoiceSession>(v.clone()).ok()?;
                    if s.id.is_empty() {
                        s.id = k.clone();
                    }
                    Some(s)
                })
                .collect()
        } else {
            Vec::new()
        };
        let active = list
            .into_iter()
            .find(|s| matches!(s.status.as_str(), "connected" | "active" | "onHold") || !s.participants.is_empty());
        match active {
            Some(s) => self.apply_voice_session(s),
            None => {
                self.voice_session_id = None;
                self.voice_active = false;
                self.voice_participants = 0;
            }
        }
    }

    fn apply_voice_session(&mut self, s: VoiceSession) {
        self.voice_available = true;
        let live = !matches!(s.status.as_str(), "disconnected" | "ended");
        self.voice_session_id = live.then_some(s.id).filter(|id| !id.is_empty());
        self.voice_active = live && self.voice_session_id.is_some();
        self.voice_speaker_muted = s.is_muted;
        self.voice_mic_muted = s.is_transmit_muted;
        self.voice_participants = s.participants.len();
    }

    fn send_voice_mute(&mut self, is_mic: bool, muted: bool, force_settings: bool, now: Millis, fx: &mut Effects) {
        let key = if is_mic { OpKey::VoiceMic } else { OpKey::VoiceSpeaker };
        let (mic, speaker) = if is_mic { (muted, self.voice_speaker_muted) } else { (self.voice_mic_muted, muted) };
        let body = json!({ "isMuted": speaker, "isTransmitMuted": mic });
        let (path, used_session) = match self.voice_session_id.as_deref().filter(|_| !force_settings) {
            Some(id) => (format!("{}/{id}", uri::VOICE_SESSIONS), true),
            None => (uri::VOICE_SETTINGS.to_string(), false),
        };
        let before = fx.len();
        self.request(key, Method::Put, &path, Some(body), now, fx);
        if let Some(Effect::Send { op, .. }) = fx.get(before) {
            self.pending_voice = Some((*op, is_mic, muted, used_session));
        }
    }
}

const HOVER_BIT: u64 = 1 << 63;

/// 判断建房被拒是否由残留旧房间 / 跨模式 party 冲突引起，适合做一次“先 DELETE 再重试”。
fn is_lobby_conflict_error(status: Option<u16>, message: &str, had_lobby: bool) -> bool {
    let lower = message.to_ascii_lowercase();
    let permanent = lower.contains("queue_disabled")
        || lower.contains("queue_not_available")
        || lower.contains("queue_unavailable")
        || lower.contains("queue_unsupported")
        || lower.contains("invalid_queue")
        || lower.contains("unknown_queue")
        || lower.contains("player_not_eligible")
        || lower.contains("not_eligible")
        || lower.contains("gatekeeper_restricted")
        || lower.contains("rejected")
        || matches!(status, Some(401 | 403 | 423 | 435 | 503));
    if permanent {
        return false;
    }
    let explicit_conflict = lower.contains("invalid_lobby")
        || lower.contains("already_in_lobby")
        || lower.contains("lobby_exists")
        || lower.contains("cannot_change_queue")
        || lower.contains("not_leader")
        || lower.contains("not_party_leader")
        || lower.contains("gameflow prevented")
        || lower.contains("party_remake")
        || lower.contains("cross_game")
        || lower.contains("incompatible_party");
    explicit_conflict || (had_lobby && matches!(status, Some(400 | 409 | 500)))
}

/// 将建房失败的状态码和错误说明组织为清晰中文提示；已翻译过的错误优先保留。
fn format_create_lobby_error(status: Option<u16>, why: &str, is_custom: bool) -> String {
    if why != "客户端没有接受" {
        return format!("创建房间失败：{why}");
    }
    let detail = match status {
        Some(401) => "当前账号受到限制，无法进入该模式",
        Some(403) => "当前账号暂不满足该模式条件或受到限制",
        Some(409) if is_custom => "房间名已被占用，请重试",
        Some(409) => "房间状态冲突，请先离开旧房间后重试",
        Some(423) => "客户端正在更新或当前阶段已锁定，请稍候",
        Some(430 | 530) => "当前处于对局或结算流程中，请先退出当前状态",
        Some(431 | 432 | 434) => "当前队伍人数超出该模式上限",
        Some(433) => "当前队伍人数不足",
        Some(435) => "该模式暂未开放或已下线",
        Some(437) => "房间名不符合规范",
        Some(438 | 531) => "客户端版本不一致，请稍候",
        Some(503) => "客户端组队服务暂时不可用，请稍后重试",
        _ => why,
    };
    format!("创建房间失败：{detail}")
}

/// 只保留自定义房间名允许的中文、字母和数字，去掉标点并截短，避免触发 InvalidCustomGameNameException (437)。
fn sanitize_lobby_owner(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '\u{4e00}'..='\u{9fff}')).take(10).collect()
}

/// 正式英雄的编号都在一千以内，更大的是特殊模式里的变体，不能禁。
const ORDINARY: std::ops::Range<i64> = 1..1000;

fn parse_honors_received(data: &Value) -> usize {
    if let Some(arr) = data.as_array() {
        return arr.len();
    }
    if let Ok(ack) = parse::<HonorEogData>(data.clone()) {
        let len = ack.honors.len();
        let total = ack.total_honors.max(0) as usize;
        if len > 0 || total > 0 {
            return len.max(total);
        }
    }
    if data.get("honorCategory").and_then(Value::as_str).is_some_and(|s| !s.is_empty()) {
        return 1;
    }
    0
}

fn child<'a>(u: &'a str, parent: &str) -> Option<&'a str> {
    u.strip_prefix(parent)?.strip_prefix('/')
}

fn ids(data: Option<Value>) -> Vec<i64> {
    parse_list(data.unwrap_or_default())
}

/// 清单里的 -1 是“空禁”，不是英雄。只剩它的清单等于没给，留着这一局之前拿到的。
fn keep_real(list: &mut Vec<i64>, data: Option<Value>) {
    let real: Vec<i64> = ids(data).into_iter().filter(|&id| id > 0).collect();
    if !real.is_empty() {
        *list = real;
    }
}

/// 形如 `{ "266": { "recommendedPositions": ["TOP"] } }`。只是锦上添花，格式不对就当没有。
fn lanes(data: Option<Value>) -> HashMap<i64, Vec<String>> {
    let list = |v: &Value| -> Vec<String> {
        let names = v["recommendedPositions"].as_array().into_iter().flatten();
        names.filter_map(Value::as_str).map(str::to_ascii_uppercase).collect()
    };
    let map = data.as_ref().and_then(Value::as_object).into_iter().flatten();
    map.filter_map(|(id, v)| Some((id.parse().ok()?, list(v)))).filter(|(_, l): &(i64, Vec<String>)| !l.is_empty()).collect()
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn lanes_are_empty_unless_the_backend_really_has_them() {
        for odd in [None, Some(json!([])), Some(json!("x")), Some(json!({ "1": {}, "2": { "recommendedPositions": [] } }))] {
            assert!(super::lanes(odd).is_empty());
        }
        let good = super::lanes(Some(json!({ "266": { "recommendedPositions": ["top"] } })));
        assert_eq!(good[&266], ["TOP"]);
    }

    #[test]
    fn kiwi_hides_runes_while_other_modes_keep_them() {
        let mut m = super::Model::default();
        assert!(m.has_runes());
        m.session = Some(lcu::types::ChampSelectSession { queue_id: 2400, ..Default::default() });
        assert!(!m.has_runes());
        m.session = Some(lcu::types::ChampSelectSession { queue_id: 450, ..Default::default() });
        assert!(m.has_runes());
        m.session = None;
        m.lobby = Some(lcu::types::Lobby {
            game_config: lcu::types::GameConfig { game_mode: "KIWI".into(), ..Default::default() },
            ..Default::default()
        });
        assert!(!m.has_runes());
    }

    #[test]
    fn suppression_stays_on_through_champ_select_tail_and_game_entry() {
        let mut m = super::Model { connected: true, phase_known: true, ..Default::default() };
        m.ux.mode = super::UxMode::Ours;
        for phase in [super::Phase::Lobby, super::Phase::ReadyCheck, super::Phase::ChampSelect] {
            m.phase = phase;
            assert!(m.should_suppress_ux());
        }
        // 选人末尾（GAME_STARTING）与进对局后后台会重新拉起官方界面，压制不能撤
        m.phase = super::Phase::ChampSelect;
        m.late = true;
        assert!(m.should_suppress_ux());
        for phase in [super::Phase::GameStart, super::Phase::InGame] {
            m.phase = phase;
            assert!(m.should_suppress_ux());
        }
        // 切回官方、让出或断线后立即停手
        m.ux.yielded = true;
        assert!(!m.should_suppress_ux());
        m.ux.yielded = false;
        m.ux.mode = super::UxMode::Official;
        assert!(!m.should_suppress_ux());
        m.ux.mode = super::UxMode::Ours;
        m.connected = false;
        assert!(!m.should_suppress_ux());
    }

    #[test]
    fn bench_swap_is_immediate_without_cooldown_or_calm_block() {
        use lcu::{
            EngineEvent,
            types::{BenchChampion, ChampSelectSession, TeamMember, Timer},
        };
        let mut m = super::Model { connected: true, ..Default::default() };
        m.calm_until = 5_000;
        let session = ChampSelectSession {
            local_player_cell_id: 0,
            bench_enabled: true,
            allow_subset_champion_picks: true,
            my_team: vec![TeamMember { cell_id: 0, champion_id: 1, ..Default::default() }],
            bench_champions: vec![
                BenchChampion { champion_id: 2, is_priority: false },
                BenchChampion { champion_id: 3, is_priority: false },
            ],
            timer: Timer { phase: "FINALIZATION".into(), ..Default::default() },
            ..Default::default()
        };
        m.board = Some(crate::champ::Board::build(&session));
        m.session = Some(session);

        // 刚进最后调整且仍处于 CALM 窗口内，备战席立即可换
        assert!(m.bench_open(2));
        let fx = m.act(super::Intent::Bench(2), 1_000);
        let Some(super::Effect::Send { op, .. }) = fx.first() else {
            panic!("备战席点击应立即发出换人请求");
        };
        // 在途期间去重，不重复发第二笔
        assert!(!m.bench_open(3));
        assert!(m.act(super::Intent::Bench(3), 1_010).is_empty());

        // 收到回复后立刻恢复可换，不再额外等待 3 秒冷却
        let _ = m.on_event(EngineEvent::Sent { op: *op, result: Ok(json!({})) }, 1_020, 0.0);
        assert!(m.bench_open(3));
        let fx2 = m.act(super::Intent::Bench(3), 1_020);
        assert!(matches!(fx2.first(), Some(super::Effect::Send { .. })));
    }

    #[test]
    fn custom_and_practice_payloads_match_live_lcu_schema() {
        let mut m = super::Model { connected: true, ..Default::default() };
        m.me = Some(lcu::types::Summoner { game_name: "半夏の微凉1".into(), ..Default::default() });
        for (intent, want_q, want_mut, want_mode, want_map, pw_null) in [
            (super::Intent::CreatePractice, 3140, 1, "PRACTICETOOL", 11, true),
            (super::Intent::CreateCustom { draft: false }, 3100, 3100, "CLASSIC", 11, false),
            (super::Intent::CreateCustom { draft: true }, 3110, 3110, "CLASSIC", 11, false),
            (super::Intent::CreateCustomAram, 3220, 3220, "ARAM", 12, false),
        ] {
            let (body, legacy) = m.build_custom_lobby_body(&intent, 12_345, None);
            assert!(!legacy);
            assert_eq!(body["queueId"], want_q);
            assert!(body.get("isCustom").is_none());
            let cfg = &body["customGameLobby"]["configuration"];
            assert_eq!(cfg["gameMode"], want_mode);
            assert_eq!(cfg["mapId"], want_map);
            assert_eq!(cfg["mutators"]["id"], want_mut);
            assert_eq!(cfg["spectatorPolicy"], "AllAllowed");
            assert_eq!(cfg["hidePublicly"], true);
            assert_eq!(body["customGameLobby"]["lobbyPassword"].is_null(), pw_null);
            let name = body["customGameLobby"]["lobbyName"].as_str().unwrap();
            assert!(!name.contains('の') && name.chars().count() <= 25, "房间名应已清洗且不超长：{name}");
        }
    }

    #[test]
    fn exit_postgame_handles_pre_eog_race_in_both_orders() {
        use lcu::{
            EngineEvent,
            ws::{EventKind, WsEvent},
        };
        // 情况 A：Pushed(EndOfGame) 先于 Sent(skip-pre-end-of-game, Ok) 到达
        let mut m = super::Model { connected: true, phase: super::Phase::PreEndOfGame, phase_known: true, ..Default::default() };
        let fx = m.act(super::Intent::ExitPostgame, 100);
        let Some(super::Effect::Send { op, path, .. }) = fx.first() else { panic!("应发 skip-pre-end-of-game") };
        assert_eq!(path, "/lol-pre-end-of-game/v1/skip-pre-end-of-game");

        let fx_push = m.on_event(
            EngineEvent::Pushed(WsEvent { uri: super::uri::PHASE.into(), kind: EventKind::Update, data: json!("EndOfGame") }),
            150,
            0.0,
        );
        assert!(fx_push.iter().all(|e| !matches!(e, super::Effect::Send { .. })), "在途时不抢发");

        let fx_done = m.on_event(EngineEvent::Sent { op: *op, result: Ok(json!(null)) }, 200, 0.0);
        assert!(
            fx_done
                .iter()
                .any(|e| matches!(e, super::Effect::Send { path, .. } if path == "/lol-end-of-game/v1/state/dismiss-stats")),
            "skip 完成后立刻补发 dismiss-stats：{fx_done:?}"
        );
    }

    #[test]
    fn kill_ux_only_latches_auto_keep_on_4xx_refusal() {
        use lcu::{EngineEvent, HttpError, discover::Probe};
        let mut m = super::Model { connected: true, phase: super::Phase::Lobby, phase_known: true, ..Default::default() };
        m.ux.begin();
        let _ = m.on_event(
            EngineEvent::Probe(Probe {
                client_pid: Some(1),
                ux_running: true,
                ux_visible: Some(true),
                ux_unreadable: false,
                creds: None,
            }),
            1_000,
            0.0,
        );
        let fx = m.tick(4_500);
        let Some(super::Effect::Send { op, path, .. }) = fx.first() else { panic!("应发出 kill-ux") };
        assert_eq!(path, "/riotclient/kill-ux");
        // 瞬时超时（Unknown）不应锁死 auto_keep
        let fx_err = m.on_event(EngineEvent::Sent { op: *op, result: Err(HttpError::Unknown) }, 4_600, 0.0);
        assert!(fx_err.iter().all(|e| !matches!(e, super::Effect::Send { path, .. } if path == "/riotclient/ux-minimize")));

        // 30 秒退避后再次尝试 kill-ux，若服务端明确 403 拒绝才降级为只收起
        let fx2 = m.tick(35_000);
        let Some(super::Effect::Send { op: op2, path: path2, .. }) = fx2.first() else { panic!("应再次尝试 kill-ux") };
        assert_eq!(path2, "/riotclient/kill-ux");
        let fx_refuse = m.on_event(
            EngineEvent::Sent { op: *op2, result: Err(HttpError::Status { status: 403, message: "FORBIDDEN".into() }) },
            35_100,
            0.0,
        );
        assert!(
            fx_refuse.iter().any(|e| matches!(e, super::Effect::Send { path, .. } if path == "/riotclient/ux-minimize")),
            "明确 4xx 拒绝后应降级为收起：{fx_refuse:?}"
        );
    }

    #[test]
    fn tft_lobby_creation_pre_leaves_cross_mode_and_exits_postgame() {
        use lcu::{
            EngineEvent, HttpError, Method,
            types::{GameConfig, Lobby, LobbyMember, Queue},
            ws::{EventKind, WsEvent},
        };
        let mut m = super::Model { connected: true, phase: super::Phase::Lobby, phase_known: true, ..Default::default() };
        m.queues = vec![
            Queue {
                id: 420,
                game_mode: "CLASSIC".into(),
                map_id: 11,
                is_visible: true,
                queue_availability: "Available".into(),
                ..Default::default()
            },
            Queue {
                id: 1100,
                game_mode: "TFT".into(),
                map_id: 22,
                is_visible: true,
                queue_availability: "Available".into(),
                ..Default::default()
            },
        ];
        m.lobby = Some(Lobby {
            party_id: "lol-party-1".into(),
            local_member: LobbyMember { summoner_id: 1, is_leader: true, ..Default::default() },
            game_config: GameConfig { queue_id: 420, game_mode: "CLASSIC".into(), map_id: 11, ..Default::default() },
            ..Default::default()
        });

        // 1) 从峡谷房间直接切云顶：必须先 DELETE /lol-lobby/v2/lobby，完成后再发 POST { queueId: 1100 }
        let fx = m.act(super::Intent::CreateQueue(1100), 100);
        let Some(super::Effect::Send { op: del_op, method: Method::Delete, path, .. }) = fx.first() else {
            panic!("跨模式切云顶必须先退出旧房间：{fx:?}");
        };
        assert_eq!(path, super::uri::LOBBY);
        // 即使后台回 404 LOBBY_NOT_FOUND 也应视作已清干净，不弹报错且立刻发起云顶建房
        let fx2 = m.on_event(
            EngineEvent::Sent { op: *del_op, result: Err(HttpError::Status { status: 404, message: "LOBBY_NOT_FOUND".into() }) },
            150,
            0.0,
        );
        assert!(m.toasts.is_empty(), "404 LOBBY_NOT_FOUND 不应弹错误提示：{:?}", m.toasts);
        assert!(
            fx2.iter().any(|e| matches!(
                e,
                super::Effect::Send { method: Method::Post, path, body: Some(b), .. }
                    if path == super::uri::LOBBY && b["queueId"] == 1100
            )),
            "离开旧房后应立即发云顶建房请求：{fx2:?}"
        );

        // 2) 处于结算页时发起云顶建房：必须先 dismiss-stats，再建云顶房
        let mut m2 = super::Model { connected: true, phase: super::Phase::EndOfGame, phase_known: true, ..Default::default() };
        let fx = m2.act(super::Intent::CreateQueue(1100), 200);
        let Some(super::Effect::Send { op: dismiss_op, path, .. }) = fx.first() else {
            panic!("结算页建房应先退结算：{fx:?}");
        };
        assert_eq!(path, "/lol-end-of-game/v1/state/dismiss-stats");
        let _ = m2.on_event(EngineEvent::Sent { op: *dismiss_op, result: Ok(json!(null)) }, 250, 0.0);
        let fx_phase = m2.on_event(
            EngineEvent::Pushed(WsEvent { uri: super::uri::PHASE.into(), kind: EventKind::Update, data: json!("None") }),
            260,
            0.0,
        );
        assert!(
            fx_phase.iter().any(|e| matches!(
                e,
                super::Effect::Send { method: Method::Post, path, body: Some(b), .. }
                    if path == super::uri::LOBBY && b["queueId"] == 1100
            )),
            "退完结算后应自动建云顶房：{fx_phase:?}"
        );
    }

    #[test]
    fn tft_lobby_conflict_auto_remakes_once_and_permanent_errors_show_clear_chinese() {
        use lcu::{EngineEvent, HttpError, Method};
        // 情况 A：本地以为无房间，后台报 INVALID_LOBBY -> 自动 DELETE + 重试 POST 一次
        let mut m = super::Model { connected: true, phase: super::Phase::None, phase_known: true, ..Default::default() };
        let fx = m.act(super::Intent::CreateQueue(1090), 100);
        let Some(super::Effect::Send { op: post1, method: Method::Post, .. }) = fx.first() else { panic!("应发建房") };
        let fx_conflict = m.on_event(
            EngineEvent::Sent { op: *post1, result: Err(HttpError::Status { status: 400, message: "INVALID_LOBBY".into() }) },
            150,
            0.0,
        );
        let Some(super::Effect::Send { op: del_op, method: Method::Delete, path, .. }) = fx_conflict.first() else {
            panic!("遇到 INVALID_LOBBY 应自动先 DELETE 旧房：{fx_conflict:?}");
        };
        assert_eq!(path, super::uri::LOBBY);
        assert!(m.toasts.is_empty(), "自动重试期间不弹报错");
        let fx_retry = m.on_event(EngineEvent::Sent { op: *del_op, result: Ok(json!(null)) }, 200, 0.0);
        let Some(super::Effect::Send { op: post2, method: Method::Post, body: Some(b), .. }) = fx_retry.first() else {
            panic!("DELETE 完成后应自动重试建房：{fx_retry:?}");
        };
        assert_eq!(b["queueId"], 1090);
        // 若第二次仍失败，不再死循环，直接给出清晰中文原因
        let fx_fail2 = m.on_event(
            EngineEvent::Sent { op: *post2, result: Err(HttpError::Status { status: 400, message: "INVALID_LOBBY".into() }) },
            250,
            0.0,
        );
        assert!(fx_fail2.iter().all(|e| !matches!(e, super::Effect::Send { .. })), "最多只自动重试一次");
        assert_eq!(m.toasts.last().unwrap().text, "创建房间失败：房间状态冲突，请先离开旧房间后重试");

        // 情况 B：队列禁用 / 无资格 / 人数超限 / 403 / 503 不做无意义重试，直接展示清晰中文原因
        for (status, msg, want) in [
            (400, "QUEUE_DISABLED", "创建房间失败：该模式暂未开放或已下线"),
            (400, "PLAYER_NOT_ELIGIBLE", "创建房间失败：当前账号暂不满足该模式条件或受到限制"),
            (400, "MAXIMUM_PARTY_SIZE", "创建房间失败：当前队伍人数超出该模式上限"),
            (403, "FORBIDDEN", "创建房间失败：当前账号暂不满足该模式条件或受到限制"),
            (503, "SERVICE_UNAVAILABLE", "创建房间失败：客户端组队服务暂时不可用，请稍后重试"),
        ] {
            let mut m = super::Model { connected: true, phase: super::Phase::None, phase_known: true, ..Default::default() };
            let fx = m.act(super::Intent::CreateQueue(1100), 100);
            let Some(super::Effect::Send { op, .. }) = fx.first() else { panic!("应发建房") };
            let fx_err = m.on_event(
                EngineEvent::Sent { op: *op, result: Err(HttpError::Status { status, message: msg.into() }) },
                150,
                0.0,
            );
            assert!(fx_err.iter().all(|e| !matches!(e, super::Effect::Send { .. })), "{msg} 不应重试");
            assert_eq!(m.toasts.last().unwrap().text, want);
        }
    }
}
