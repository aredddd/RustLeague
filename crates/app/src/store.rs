//! 界面与后台引擎之间的唯一连接点：持有状态机、执行副作用、缓存图片。

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeSet, HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use flow::{Effect, Intent, Millis, Model, Phase, Stage, model::uri};
use gpui::{App, AppContext, Context, EventEmitter, RenderImage, Task};
use image::Frame;
use lcu::{Command, Engine, EngineEvent, HttpError, ws::EventKind};
use smallvec::smallvec;

use crate::{
    diag, frames,
    sound::{self, BgmScene, Sound},
    trace,
};

/// 状态机要求窗口做的事，由 `app` 层落实。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowRequest {
    /// 参数为真才提到前台
    Show(bool),
    Hide,
}

enum Picture {
    Loading,
    Ready(Arc<RenderImage>),
    Missing,
    /// 没连上时请求的，重连后可以再要
    Retry,
}

struct Thumb {
    picture: Picture,
    used: u64,
    side: u32,
}

pub struct Store {
    pub model: Model,
    engine: Engine,
    start: Instant,
    /// 大厅点了空位，好友栏据此把光标放进搜索框
    pub seeking: bool,
    /// 小图每到一批或整体清空就加一，缓存着的格子靠它知道要重画
    icons: i64,
    pictures: RefCell<HashMap<String, Picture>>,
    /// 网格缩略图和模式海报，解码时就缩小，按最近使用淘汰
    thumbs: RefCell<HashMap<String, Thumb>>,
    /// 背景正在用的两张，不能淘汰
    pinned: RefCell<[String; 2]>,
    clock: Cell<u64>,
    waits: Cell<u32>,
    /// 大图按使用先后淘汰，避免内存只涨不落
    large: VecDeque<String>,
    wake: Option<Task<()>>,
    /// 图片一张张到，攒一小会儿再统一重画
    repaint: Option<Task<()>>,
    /// 已经写进日志的选人字段与概况
    fields: BTreeSet<String>,
    /// 在途请求里带的文字，只用来从拒绝原因里抹掉它们，不写进日志
    said: HashMap<u64, Vec<String>>,
    brief: Option<String>,
    _pump: Task<()>,
}

const LARGE_PIXELS: u32 = 600 * 400;
const LARGE_KEEP: usize = 5;
/// 缩略图边长。真图是 380 见方，全尺寸解码一屏就要几十兆。
const THUMB_SIDE: u32 = 240;
/// 模式海报的边长
const POSTER_SIDE: u32 = 860;
const THUMB_KEEP: usize = 160;

/// 取图结果：没有图时界面要画占位，正在取时只留底色，免得闪一下。
pub enum Look {
    Ready(Arc<RenderImage>),
    Loading,
    Missing,
}

impl From<&Picture> for Look {
    fn from(p: &Picture) -> Self {
        match p {
            Picture::Ready(image) => Look::Ready(image.clone()),
            Picture::Loading => Look::Loading,
            Picture::Missing | Picture::Retry => Look::Missing,
        }
    }
}

impl EventEmitter<WindowRequest> for Store {}

impl Store {
    pub fn new(engine: Engine, events: async_channel::Receiver<EngineEvent>, cx: &mut Context<Self>) -> Self {
        let pump = cx.spawn(async move |this, cx| {
            while let Ok(first) = events.recv().await {
                // 一次取完积压的事件，只重绘一次。
                let mut batch = vec![first];
                while let Ok(more) = events.try_recv() {
                    batch.push(more);
                }
                let done = this.update(cx, |this, cx| {
                    // 只有图片时不用马上重画，由图片那边攒着来
                    let quiet = batch.iter().all(|e| matches!(e, EngineEvent::Asset { .. }));
                    frames::watch("处理消息", || this.receive(batch, cx));
                    if !quiet {
                        cx.notify();
                    }
                });
                if done.is_err() {
                    break;
                }
            }
        });
        let mut model = Model::default();
        if !cfg!(test) && !cfg!(feature = "shots") {
            model.auto_claim_rewards = diag::path().with_file_name(diag::AUTO_CLAIM).exists();
        }
        Self {
            model,
            engine,
            start: Instant::now(),
            seeking: false,
            icons: 0,
            pinned: RefCell::default(),
            pictures: RefCell::default(),
            thumbs: RefCell::default(),
            clock: Cell::new(0),
            waits: Cell::new(0),
            large: VecDeque::new(),
            wake: None,
            repaint: None,
            fields: BTreeSet::new(),
            said: HashMap::new(),
            brief: None,
            _pump: pump,
        }
    }

    pub fn now(&self) -> Millis {
        self.start.elapsed().as_millis() as Millis
    }

    pub fn epoch_ms() -> f64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
    }

    pub fn act(&mut self, intent: Intent, cx: &mut Context<Self>) {
        let cue = action_sound(&intent);
        let prev_hover = self.model.hover;
        let effects = self.model.act(intent, self.now());
        if let Some(cue) = should_play_action_sound(cue, &effects, self.model.hover != prev_hover) {
            sound::play(cue);
        }
        self.run(effects, cx);
        self.reschedule(cx);
        cx.notify();
    }

    fn receive(&mut self, batch: Vec<EngineEvent>, cx: &mut Context<Self>) {
        for event in batch {
            self.trace(&event);
            match event {
                EngineEvent::Asset { path, result } => self.decode(path, result, cx),
                event => {
                    if matches!(event, EngineEvent::Connected { .. }) {
                        self.icons += 1;
                        self.pictures.borrow_mut().retain(|_, p| !matches!(p, Picture::Retry));
                        self.thumbs.borrow_mut().retain(|_, p| !matches!(p.picture, Picture::Retry));
                    }
                    let (phase, ux, yielded) = (self.model.phase, self.model.ux.mode, self.model.ux.yielded);
                    let was_ready = self.model.ready.as_ref().is_some_and(|r| r.state == "InProgress");
                    let was_stage = self.model.board.as_ref().map(|b| b.stage);
                    let was_swaps = received_swap_count(&self.model);
                    let was_invites = self.model.invites.len();
                    let was_dm = incoming_direct_count(&self.model);
                    let live_push = matches!(event, EngineEvent::Pushed(_));
                    let effects = self.model.on_event(event, self.now(), Self::epoch_ms());
                    let now_ready = self.model.ready.as_ref().is_some_and(|r| r.state == "InProgress");
                    let now_stage = self.model.board.as_ref().map(|b| b.stage);
                    let now_swaps = received_swap_count(&self.model);
                    let now_dm = incoming_direct_count(&self.model);
                    if let Some(cue) = event_sound(
                        was_ready,
                        now_ready,
                        was_stage,
                        now_stage,
                        was_swaps,
                        now_swaps,
                        was_invites,
                        self.model.invites.len(),
                        live_push && !self.model.phase.in_game() && now_dm > was_dm,
                    ) {
                        sound::play(cue);
                    }
                    if self.model.phase != phase {
                        let span = frames::take_span();
                        diag::line(format_args!(
                            "阶段 {phase:?} -> {:?}；上一阶段画了 {} 帧，慢帧 {}，最慢 {} 毫秒，绘制共 {} 毫秒",
                            self.model.phase,
                            span.frames,
                            span.slow,
                            span.worst.as_millis(),
                            span.busy.as_millis()
                        ));
                        // 仅在排队等待空闲时预热英雄头像，避免匹配成功弹窗那一刻突发 170+ 张图解码和重绘造成掉帧
                        if self.model.phase == Phase::Matchmaking {
                            self.warm();
                        }
                    }
                    if self.model.ux.yielded && !yielded {
                        diag::line(format_args!("官方界面收起后又出来了，这一段不再动它"));
                    }
                    let brief = trace::brief(&self.model);
                    if brief != self.brief {
                        if let Some(text) = &brief {
                            diag::line(format_args!("{text}"));
                        }
                        self.brief = brief;
                    }
                    if self.model.ux.mode != ux {
                        diag::line(format_args!("界面归属 {ux:?} -> {:?}", self.model.ux.mode));
                    }
                    let bgm_scene = if !self.model.connected
                        || self.model.me.is_none()
                        || self.model.phase.in_game()
                        || self.model.phase == Phase::Reconnect
                    {
                        BgmScene::Off
                    } else if self.model.board.is_some() || self.model.phase == Phase::ChampSelect {
                        BgmScene::ChampSelect
                    } else {
                        BgmScene::Lobby
                    };
                    sound::sync_bgm(bgm_scene);
                    self.run(effects, cx);
                }
            }
        }
        self.reschedule(cx);
    }

    fn run(&mut self, effects: Vec<Effect>, cx: &mut Context<Self>) {
        for effect in effects {
            match effect {
                Effect::Fetch { uri, rev } => self.engine.send(Command::Fetch { uri, rev }),
                Effect::Send { op, method, path, body } => {
                    diag::line(format_args!(
                        "发送 #{} {method:?} {}{}{}",
                        op & 0xffff,
                        diag::mask(&path),
                        trace::choice(&path, body.as_ref()),
                        self.why(&path)
                    ));
                    self.said.insert(op, body.as_ref().map(trace::texts).unwrap_or_default());
                    self.engine.send(Command::Send { op, method, path, body });
                }
                Effect::Poll(ms) => self.engine.send(Command::PollEvery(Duration::from_millis(ms))),
                Effect::ProbeNow => self.engine.send(Command::ProbeNow),
                Effect::Show { focus } => cx.emit(WindowRequest::Show(focus)),
                Effect::Hide => cx.emit(WindowRequest::Hide),
            }
        }
    }

    /// 动官方界面的原因：当时在哪个阶段、这一段里收过几次。
    fn why(&self, path: &str) -> String {
        let m = &self.model;
        match path {
            "/riotclient/kill-ux" if m.phase == Phase::InGame => "（关闭官方界面：对局进行中，释放原生界面内存）".into(),
            "/riotclient/kill-ux" => format!("（关闭官方界面：在大厅里，阶段 {:?}）", m.phase),
            "/riotclient/ux-minimize" => format!("（收起官方界面：它露面了，阶段 {:?}，这一段第 {} 次）", m.phase, m.ux.tucked()),
            "/riotclient/ux-show" | "/riotclient/launch-ux" => "（用户要切回官方界面）".into(),
            _ => String::new(),
        }
    }

    fn trace(&mut self, event: &EngineEvent) {
        let list = match event {
            EngineEvent::Pushed(e) => Some((&e.uri, "推送", (e.kind != EventKind::Delete).then_some(&e.data))),
            EngineEvent::Fetched { uri, result: Ok(data), .. } => Some((uri, "读取", Some(data))),
            EngineEvent::Fetched { uri, result: Err(HttpError::Status { status: 404, .. }), .. } => Some((uri, "读取", None)),
            _ => None,
        };
        if let Some((uri, from, data)) = list
            && let Some(what) = match uri.as_str() {
                uri::BANNABLE => Some("可禁用英雄"),
                uri::PICKABLE => Some("可选英雄"),
                _ => None,
            }
        {
            diag::line(format_args!("{what}（{from}）：{}", trace::roster(data)));
        }
        if let EngineEvent::Pushed(lcu::ws::WsEvent { uri, data, .. }) | EngineEvent::Fetched { uri, result: Ok(data), .. } =
            event
        {
            match uri.as_str() {
                uri::SESSION => {
                    let new: Vec<String> = trace::fields(data).into_iter().filter(|f| self.fields.insert(f.clone())).collect();
                    if !new.is_empty() {
                        diag::line(format_args!("选人数据里新出现的字段：{}", new.join(" ")));
                    }
                }
                uri::CARDS => {
                    let from = if matches!(event, EngineEvent::Pushed(_)) { "推送" } else { "读取" };
                    diag::line(format_args!("英雄卡片（{from}）：{} 张", data.as_array().map_or(0, Vec::len)));
                }
                uri::UX_REQUEST => {
                    let state = data["state"].as_str().or(data.as_str()).unwrap_or_default();
                    diag::line(format_args!("后台要求官方界面：{}", trace::word(state)));
                }
                uri::QUEUES => {
                    let ids: Vec<String> = lcu::json::parse_list::<lcu::types::Queue>(data.clone())
                        .into_iter()
                        .filter(flow::room::is_lobby_selectable_queue)
                        .map(|q| q.id.to_string())
                        .collect();
                    diag::line(format_args!("可用模式（{} 个）：{}", ids.len(), ids.join(" ")));
                }
                _ => {}
            }
        }
        match event {
            EngineEvent::Probe(p) => diag::line(format_args!(
                "探测：客户端{}，官方界面{}{}{}",
                if p.client_pid.is_some() { "在运行" } else { "没开" },
                if p.ux_running { "在运行" } else { "没开" },
                match p.ux_visible {
                    Some(true) => "，窗口显示着",
                    Some(false) if p.ux_running => "，窗口没显示",
                    _ => "",
                },
                if p.ux_unreadable { "，但没有权限读取" } else { "" }
            )),
            EngineEvent::Connected { .. } => diag::line(format_args!("已连上后台")),
            EngineEvent::Disconnected => diag::line(format_args!("和后台断开")),
            EngineEvent::Sent { op, result } => {
                let said = self.said.remove(op).unwrap_or_default();
                match result {
                    Ok(_) => diag::line(format_args!("结果 #{} 成功", op & 0xffff)),
                    Err(e) => {
                        let why = match e {
                            HttpError::Status { message, .. } => trace::complaint(message, &said),
                            _ => String::new(),
                        };
                        diag::line(format_args!("结果 #{} {} {why}", op & 0xffff, brief(e)))
                    }
                }
            }
            EngineEvent::Fetched { uri, result: Err(e), .. } if !matches!(e, HttpError::Status { status: 404, .. }) => {
                diag::line(format_args!("读取失败 {} {}", diag::mask(uri), brief(e)))
            }
            _ => {}
        }
    }

    /// 只在确实有事要等时才设定时器，平时完全静止。
    fn reschedule(&mut self, cx: &mut Context<Self>) {
        let now = self.now();
        self.wake = self.model.next_wake(now).map(|at| {
            let wait = Duration::from_millis(at.saturating_sub(now).max(20));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |this, cx| {
                    let effects = this.model.tick(this.now());
                    this.run(effects, cx);
                    this.reschedule(cx);
                    cx.notify();
                });
            })
        });
    }

    // ------------------------------------------------------------ 图片

    /// 取图；没有就向客户端要，拿到后自动重绘。
    pub fn picture(&self, path: &str) -> Option<Arc<RenderImage>> {
        if path.is_empty() {
            return None;
        }
        let mut pictures = self.pictures.borrow_mut();
        match pictures.get(path) {
            Some(Picture::Ready(image)) => Some(image.clone()),
            Some(_) => None,
            None => {
                pictures.insert(path.into(), Picture::Loading);
                self.engine.send(Command::Asset { path: path.into() });
                None
            }
        }
    }

    pub fn look(&self, path: &str) -> Look {
        if path.is_empty() {
            return Look::Missing;
        }
        self.picture(path);
        let look = self.pictures.borrow().get(path).map_or(Look::Loading, Look::from);
        if matches!(look, Look::Loading) {
            self.waits.set(self.waits.get() + 1);
        }
        look
    }

    /// 到目前为止有多少次要图时图还没到。画之前和之后各取一次，不一样就说明这块画面缺图。
    pub fn waits(&self) -> u32 {
        self.waits.get()
    }

    /// 网格里的小图，解码时就缩小。
    pub fn thumb(&self, path: &str) -> Look {
        self.small(path, THUMB_SIDE)
    }

    /// 模式海报：依次尝试几张图。
    pub fn poster(&self, paths: &[String]) -> Look {
        for path in paths {
            let look = self.small(path, POSTER_SIDE);
            if !matches!(look, Look::Missing) {
                return look;
            }
        }
        Look::Missing
    }

    /// 背景换画时调用：这张和上一张都还要画。
    pub fn pin(&self, path: String) {
        let mut pinned = self.pinned.borrow_mut();
        pinned.swap(0, 1);
        pinned[0] = path;
    }

    fn small(&self, path: &str, side: u32) -> Look {
        if path.is_empty() {
            return Look::Missing;
        }
        let tick = self.clock.get() + 1;
        self.clock.set(tick);
        let mut thumbs = self.thumbs.borrow_mut();
        if let Some(thumb) = thumbs.get_mut(path) {
            thumb.used = tick;
            let look = Look::from(&thumb.picture);
            if matches!(look, Look::Loading) {
                self.waits.set(self.waits.get() + 1);
            }
            return look;
        }
        self.waits.set(self.waits.get() + 1);
        thumbs.insert(path.into(), Thumb { picture: Picture::Loading, used: tick, side });
        self.engine.send(Command::Asset { path: path.into() });
        Look::Loading
    }

    /// 先要首选图，确认没有时退回备选（炫彩等没有独立原画）。
    pub fn picture_or(&self, first: &str, second: &str) -> Option<Arc<RenderImage>> {
        let found = self.picture(first);
        let missing = matches!(self.pictures.borrow().get(first), None | Some(Picture::Missing));
        if found.is_none() && missing { self.picture(second) } else { found }
    }

    pub fn pictures_pending(&self) -> usize {
        self.pictures.borrow().values().filter(|p| matches!(p, Picture::Loading)).count()
            + self.thumbs.borrow().values().filter(|p| matches!(p.picture, Picture::Loading)).count()
    }

    fn decode(&mut self, path: String, result: Result<impl AsRef<[u8]> + Send + 'static, HttpError>, cx: &mut Context<Self>) {
        // 同一张图可能大小两种都在等，先回来的这份两边一起用
        let full = matches!(self.pictures.borrow().get(&path), Some(Picture::Loading));
        let thumb = self.thumbs.borrow().get(&path).filter(|t| matches!(t.picture, Picture::Loading)).map(|t| t.side);
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(e) => {
                self.icons += 1;
                let state = || if matches!(e, HttpError::Status { .. }) { Picture::Missing } else { Picture::Retry };
                if full {
                    self.pictures.borrow_mut().insert(path.clone(), state());
                }
                if let Some(slot) = self.thumbs.borrow_mut().get_mut(&path).filter(|_| thumb.is_some()) {
                    slot.picture = state();
                }
                self.repaint_soon(cx);
                return;
            }
        };
        let trim = path.contains("/champion-icons/");
        let work = cx.background_spawn(async move {
            crate::frames::offload(|| {
                let mut decoded = image::load_from_memory(bytes.as_ref()).ok()?;
                // 英雄头像的原图四周自带一圈黑边，裁掉
                if trim {
                    let (w, h) = (decoded.width(), decoded.height());
                    decoded = decoded.crop_imm(w / 16, h / 16, w - w / 8, h - h / 8);
                }
                let ready = |picture: image::DynamicImage| {
                    let mut pixels = picture.into_rgba8();
                    // GPUI 要求 BGRA
                    pixels.pixels_mut().for_each(|p| p.0.swap(0, 2));
                    (pixels.width() * pixels.height(), Arc::new(RenderImage::new(smallvec![Frame::new(pixels)])))
                };
                let small = thumb.map(|side| {
                    let big = decoded.width().max(decoded.height()) > side;
                    ready(if big { decoded.resize(side, side, image::imageops::FilterType::Triangle) } else { decoded.clone() }).1
                });
                Some((full.then(|| ready(decoded)), small))
            })
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |this, cx| {
                let (big, small) = done.unwrap_or_default();
                if thumb.is_some() {
                    this.keep_thumb(&path, small, cx);
                }
                if full {
                    this.keep(path, big, cx);
                }
            });
        })
        .detach();
    }

    /// 马上要进选人了，先把英雄头像取好，免得进去那一刻一起涌来。约占 10 兆，进游戏时释放。
    fn warm(&self) {
        for champion in self.model.champions.values() {
            self.picture(&champion.square_portrait_path);
        }
    }

    fn repaint_soon(&mut self, cx: &mut Context<Self>) {
        if self.repaint.is_none() {
            self.repaint = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(48)).await;
                let _ = this.update(cx, |this, cx| {
                    this.repaint = None;
                    cx.notify();
                });
            }));
        }
    }

    fn keep(&mut self, path: String, done: Option<(u32, Arc<RenderImage>)>, cx: &mut Context<Self>) {
        let state = match done {
            Some((pixels, image)) => {
                if pixels >= LARGE_PIXELS {
                    self.large.push_back(path.clone());
                } else {
                    self.icons += 1;
                }
                Picture::Ready(image)
            }
            None => {
                self.icons += 1;
                Picture::Missing
            }
        };
        self.pictures.borrow_mut().insert(path, state);
        while self.large.len() > LARGE_KEEP {
            let Some(at) = self.large.iter().position(|p| !self.pinned.borrow().contains(p)) else { break };
            if let Some(old) = self.large.remove(at)
                && let Some(Picture::Ready(image)) = self.pictures.borrow_mut().remove(&old)
            {
                drop_image(image, cx);
            }
        }
        self.repaint_soon(cx);
    }

    fn keep_thumb(&mut self, path: &str, image: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        self.icons += 1;
        self.repaint_soon(cx);
        let mut thumbs = self.thumbs.borrow_mut();
        if let Some(slot) = thumbs.get_mut(path) {
            slot.picture = image.map_or(Picture::Missing, Picture::Ready);
        }
        let ready = thumbs.values().filter(|t| matches!(t.picture, Picture::Ready(_))).count();
        if ready > THUMB_KEEP {
            // 一次多清一些，免得每来一张就排一次序
            let mut old: Vec<(u64, String)> =
                thumbs.iter().filter(|(_, t)| matches!(t.picture, Picture::Ready(_))).map(|(k, t)| (t.used, k.clone())).collect();
            old.sort_unstable();
            for (_, key) in old.into_iter().take(THUMB_KEEP / 4) {
                if let Some(Thumb { picture: Picture::Ready(image), .. }) = thumbs.remove(&key) {
                    drop_image(image, cx);
                }
            }
        }
    }

    pub fn icons_epoch(&self) -> i64 {
        self.icons
    }

    pub fn seek_friend(&mut self, cx: &mut Context<Self>) {
        self.seeking = true;
        cx.notify();
    }

    /// 离开网格页时调用。
    pub fn release_thumbs(&mut self, cx: &mut Context<Self>) {
        for thumb in std::mem::take(&mut *self.thumbs.borrow_mut()).into_values() {
            if let Picture::Ready(image) = thumb.picture {
                drop_image(image, cx);
            }
        }
    }

    /// 进游戏前调用：把所有图片还给系统。
    pub fn release_pictures(&mut self, cx: &mut Context<Self>) {
        self.icons += 1;
        self.large.clear();
        self.release_thumbs(cx);
        let all = std::mem::take(&mut *self.pictures.borrow_mut());
        for picture in all.into_values() {
            if let Picture::Ready(image) = picture {
                drop_image(image, cx);
            }
        }
    }

    pub fn shutdown(&self) {
        sound::sync_bgm(BgmScene::Off);
        self.engine.send(Command::Shutdown);
    }

    // ------------------------------------------------------------ 常用路径

    pub fn champion_icon(&self, id: i64) -> Option<Arc<RenderImage>> {
        let path = self.model.champions.get(&id).map(|c| c.square_portrait_path.as_str())?;
        self.picture(path)
    }

    /// 英雄立绘方图，路径从皮肤清单 `skins.json` 查（老路径 `v1/champion-tiles` 已经不存在）；`skin` 为 0 时用默认皮肤。
    pub fn champion_tile(&self, id: i64, skin: i64) -> Option<Arc<RenderImage>> {
        let path = |skin: i64| self.model.goods.art.get(&format!("skin:{skin}")).map_or("", |a| a.image.as_str());
        let base = id * 1000;
        let found =
            if skin > base && skin < base + 1000 { self.picture_or(path(skin), path(base)) } else { self.picture(path(base)) };
        // 索引还没到或真的没有立绘时，用头像顶上，不留空白
        found.or_else(|| self.champion_icon(id))
    }

    pub fn profile_icon(&self, id: i64) -> Look {
        self.look(&format!("/lol-game-data/assets/v1/profile-icons/{id}.jpg"))
    }
}

/// 日志里只留错误类别和状态码，不留后台返回的原文。
fn brief(e: &HttpError) -> String {
    match e {
        HttpError::Status { status, .. } => format!("被拒绝，状态码 {status}"),
        HttpError::NotSent => "没有发出去".into(),
        HttpError::Unknown => "没收到结果".into(),
        HttpError::BadBody => "返回内容无法解析".into(),
    }
}

fn received_swap_count(model: &Model) -> usize {
    model
        .board
        .as_ref()
        .map_or(0, |b| b.allies.iter().flat_map(|s| &s.swaps).filter(|s| s.state == flow::champ::SwapState::Received).count())
}

fn incoming_direct_count(model: &Model) -> usize {
    let direct_ids: std::collections::HashSet<&str> =
        model.conversations.iter().filter(|c| c.kind == "chat").map(|c| c.id.as_str()).collect();
    model
        .messages
        .iter()
        .filter(|(id, _)| direct_ids.contains(id.as_str()) || model.friends.iter().any(|f| f.id == **id))
        .flat_map(|(_, list)| list)
        .filter(|m| m.kind == "chat" && !model.is_mine(m))
        .count()
}

#[allow(clippy::too_many_arguments)]
fn event_sound(
    was_ready: bool,
    now_ready: bool,
    was_stage: Option<Stage>,
    now_stage: Option<Stage>,
    was_swaps: usize,
    now_swaps: usize,
    was_invites: usize,
    now_invites: usize,
    new_direct_message: bool,
) -> Option<Sound> {
    if now_ready && !was_ready {
        Some(Sound::Ready)
    } else if now_stage != was_stage && matches!(now_stage, Some(Stage::MyBan | Stage::MyPick)) {
        Some(Sound::Turn)
    } else if now_swaps > was_swaps {
        Some(Sound::Swap)
    } else if now_invites > was_invites {
        Some(Sound::Invite)
    } else if new_direct_message {
        Some(Sound::Message)
    } else {
        None
    }
}

fn action_sound(intent: &Intent) -> Option<Sound> {
    match intent {
        Intent::Lock | Intent::Take(_) | Intent::Accept => Some(Sound::Lock),
        Intent::Hover(_)
        | Intent::Skin(_)
        | Intent::Bench(_)
        | Intent::Spell { .. }
        | Intent::SelectPage(_)
        | Intent::EquipTft { .. } => Some(Sound::Click),
        _ => None,
    }
}

/// 只有在状态机实际发出请求（或排入了新的悬停选择）时才播提示音，避免防误触/阶段拦截时误响。
fn should_play_action_sound(cue: Option<Sound>, effects: &[Effect], hover_changed: bool) -> Option<Sound> {
    let cue = cue?;
    let sent = effects.iter().any(|e| matches!(e, Effect::Send { .. }));
    (sent || (cue == Sound::Click && hover_changed)).then_some(cue)
}

fn drop_image(image: Arc<RenderImage>, cx: &mut Context<Store>) {
    // 等当前更新结束再释放，避免正在绘制的窗口还引用它。
    cx.defer(move |cx: &mut App| cx.drop_image(image, None));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_sound_only_plays_when_request_is_sent_or_hover_changes() {
        let send = [Effect::Send { op: 1, method: lcu::Method::Patch, path: "/a".into(), body: None }];
        assert_eq!(should_play_action_sound(action_sound(&Intent::Take(1)), &[], false), None);
        assert_eq!(should_play_action_sound(action_sound(&Intent::Take(1)), &[], true), None);
        assert_eq!(should_play_action_sound(action_sound(&Intent::Take(1)), &send, false), Some(Sound::Lock));
        assert_eq!(should_play_action_sound(action_sound(&Intent::Lock), &[], false), None);
        assert_eq!(should_play_action_sound(action_sound(&Intent::Bench(2)), &[], false), None);
        assert_eq!(should_play_action_sound(action_sound(&Intent::Bench(2)), &send, false), Some(Sound::Click));
        assert_eq!(should_play_action_sound(action_sound(&Intent::Hover(3)), &[], true), Some(Sound::Click));
        assert_eq!(should_play_action_sound(action_sound(&Intent::Hover(3)), &[], false), None);
    }

    #[test]
    fn event_sound_covers_ready_turn_swap_invite_and_direct_message() {
        assert_eq!(event_sound(false, true, None, None, 0, 0, 0, 0, false), Some(Sound::Ready));
        assert_eq!(event_sound(false, false, Some(Stage::WaitPick), Some(Stage::MyPick), 0, 0, 0, 0, false), Some(Sound::Turn));
        assert_eq!(event_sound(false, false, Some(Stage::WaitPick), Some(Stage::WaitPick), 0, 1, 0, 0, false), Some(Sound::Swap));
        assert_eq!(event_sound(false, false, None, None, 0, 0, 0, 1, false), Some(Sound::Invite));
        assert_eq!(event_sound(false, false, None, None, 0, 0, 0, 0, true), Some(Sound::Message));
        assert_eq!(event_sound(true, true, Some(Stage::MyPick), Some(Stage::MyPick), 1, 1, 1, 1, false), None);
    }
}
