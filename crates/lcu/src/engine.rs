//! 后台线程：探测客户端、保持连接、执行请求。界面只通过两个通道和它说话。

use std::{sync::Arc, time::Duration};

use bytes::Bytes;
use serde_json::Value;
use tokio::{sync::Semaphore, task::spawn_blocking, time::interval};

use crate::{
    Credentials, HttpError, LcuHttp, Method,
    discover::{Probe, ProcessSource, probe},
    slim,
    ws::{LcuSocket, WsEvent},
};

#[derive(Clone, Debug)]
pub enum Command {
    /// 读一个资源。`rev` 原样带回，用来判断结果是否已经过时。
    Fetch {
        uri: String,
        rev: u64,
    },
    /// 写请求，只发一次。`op` 原样带回。
    Send {
        op: u64,
        method: Method,
        path: String,
        body: Option<Value>,
    },
    Asset {
        path: String,
    },
    /// 调整检测官方界面的频率（对局中放慢）。
    PollEvery(Duration),
    /// 立刻探测一次官方界面窗口状态（收到后台拉起通知时调用）。
    ProbeNow,
    Shutdown,
}

pub type FetchResult = Result<Value, HttpError>;

#[derive(Clone, Debug)]
pub enum EngineEvent {
    Probe(Probe),
    Connected { client_pid: u32 },
    Disconnected,
    Pushed(WsEvent),
    Fetched { uri: String, rev: u64, result: FetchResult },
    Sent { op: u64, result: FetchResult },
    Asset { path: String, result: Result<Bytes, HttpError> },
}

pub type CredentialsHook = Box<dyn Fn(Option<&Credentials>) + Send>;

pub struct EngineConfig {
    pub source: Arc<dyn ProcessSource>,
    /// 只有返回 true 的事件才会解析并转发。
    pub wanted: fn(&str) -> bool,
    /// 凭证变化时回调，用于通知看门狗进程。
    pub on_credentials: CredentialsHook,
}

#[derive(Clone)]
pub struct Engine {
    commands: async_channel::Sender<Command>,
}

const RETRY_EVERY: Duration = Duration::from_millis(1000);
const POLL_DEFAULT: Duration = Duration::from_millis(1500);
const ASSET_CONCURRENCY: usize = 8;

impl Engine {
    pub fn spawn(config: EngineConfig) -> (Self, async_channel::Receiver<EngineEvent>) {
        let (commands, command_rx) = async_channel::unbounded();
        let (events, event_rx) = async_channel::unbounded();
        std::thread::Builder::new()
            .name("lcu-engine".into())
            .spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("创建运行时")
                    .block_on(Worker::new(config, command_rx, events).run())
            })
            .expect("创建后台线程");
        (Self { commands }, event_rx)
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.try_send(command);
    }
}

struct Worker {
    config: EngineConfig,
    commands: async_channel::Receiver<Command>,
    events: async_channel::Sender<EngineEvent>,
    last_probe: Option<Probe>,
    /// 界面进程关掉以后命令行就没了，所以要留着上次的凭证。
    cached: Option<Credentials>,
    poll: Duration,
    assets: Arc<Semaphore>,
}

enum Flow {
    Continue,
    Stop,
}

impl Worker {
    fn new(config: EngineConfig, commands: async_channel::Receiver<Command>, events: async_channel::Sender<EngineEvent>) -> Self {
        Self {
            config,
            commands,
            events,
            last_probe: None,
            cached: None,
            poll: POLL_DEFAULT,
            assets: Arc::new(Semaphore::new(ASSET_CONCURRENCY)),
        }
    }

    fn emit(&self, event: EngineEvent) {
        let _ = self.events.try_send(event);
    }

    async fn probe(&mut self) -> Probe {
        let source = self.config.source.clone();
        let now = spawn_blocking(move || probe(&*source)).await.unwrap_or_default();
        if self.last_probe.as_ref() != Some(&now) {
            self.last_probe = Some(now.clone());
            self.emit(EngineEvent::Probe(now.clone()));
        }
        now
    }

    async fn run(mut self) {
        loop {
            let seen = self.probe().await;
            for creds in self.candidates(&seen) {
                if let Some((http, socket)) = connect(&creds).await {
                    (self.config.on_credentials)(Some(&creds));
                    self.cached = Some(creds.clone());
                    self.emit(EngineEvent::Connected { client_pid: creds.pid });
                    let flow = self.serve(http, socket).await;
                    self.emit(EngineEvent::Disconnected);
                    if let Flow::Stop = flow {
                        return;
                    }
                    break;
                }
            }
            if let Flow::Stop = self.idle(RETRY_EVERY).await {
                return;
            }
        }
    }

    /// 先试新读到的凭证，再试缓存的。后台进程号变了，说明重启过，缓存作废。
    fn candidates(&mut self, seen: &Probe) -> Vec<Credentials> {
        if self.cached.as_ref().is_some_and(|c| seen.client_pid != Some(c.pid)) {
            self.cached = None;
            (self.config.on_credentials)(None);
        }
        let mut list: Vec<_> = seen.creds.iter().chain(&self.cached).cloned().collect();
        list.dedup();
        list
    }

    /// 未连接时也要及时回复请求，让界面立刻知道没发出去。
    async fn idle(&mut self, span: Duration) -> Flow {
        let sleep = tokio::time::sleep(span);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => return Flow::Continue,
                command = self.commands.recv() => match command {
                    Err(_) | Ok(Command::Shutdown) => return Flow::Stop,
                    Ok(Command::PollEvery(every)) => self.poll = every,
                    Ok(Command::ProbeNow) => {}
                    Ok(Command::Fetch { uri, rev }) =>
                        self.emit(EngineEvent::Fetched { uri, rev, result: Err(HttpError::NotSent) }),
                    Ok(Command::Send { op, .. }) =>
                        self.emit(EngineEvent::Sent { op, result: Err(HttpError::NotSent) }),
                    Ok(Command::Asset { path }) =>
                        self.emit(EngineEvent::Asset { path, result: Err(HttpError::NotSent) }),
                }
            }
        }
    }

    async fn serve(&mut self, http: Arc<LcuHttp>, mut socket: LcuSocket) -> Flow {
        let mut tick = interval(self.poll);
        loop {
            tokio::select! {
                pushed = socket.next(self.config.wanted) => match pushed {
                    Some(event) => self.emit(EngineEvent::Pushed(event)),
                    None => return Flow::Continue,
                },
                _ = tick.tick() => { self.probe().await; }
                command = self.commands.recv() => match command {
                    Err(_) | Ok(Command::Shutdown) => return Flow::Stop,
                    Ok(Command::PollEvery(every)) if every != self.poll => {
                        self.poll = every;
                        tick = interval(every);
                    }
                    Ok(Command::ProbeNow) => {
                        self.probe().await;
                    }
                    Ok(command) => self.execute(&http, command),
                }
            }
        }
    }

    fn execute(&self, http: &Arc<LcuHttp>, command: Command) {
        let (http, events, assets, source) = (http.clone(), self.events.clone(), self.assets.clone(), self.config.source.clone());
        tokio::spawn(async move {
            let event = match command {
                Command::Fetch { uri, rev } => {
                    let result = if slim::applies(&uri) { bulk(&http, &uri).await } else { http.get(&uri).await };
                    EngineEvent::Fetched { uri, rev, result }
                }
                Command::Send { op, method, path, body } => {
                    let minimize = path == "/riotclient/ux-minimize";
                    let result = http.send_once(method, &path, body.as_ref()).await;
                    // 外服或就位确认时后台的 ux-minimize 可能延迟或无效，用系统窗口最小化兜底
                    if minimize {
                        let _ = spawn_blocking(move || source.minimize_ux()).await;
                    }
                    EngineEvent::Sent { op, result }
                }
                Command::Asset { path } => {
                    let _permit = assets.acquire().await;
                    let result = http.get_bytes(&path).await;
                    EngineEvent::Asset { path, result }
                }
                Command::PollEvery(_) | Command::ProbeNow | Command::Shutdown => return,
            };
            let _ = events.try_send(event);
        });
    }
}

/// 几兆大的清单在线程池里边解析边丢弃不用的字段，不占后台线程，也不让整份内容进界面。
async fn bulk(http: &LcuHttp, uri: &str) -> FetchResult {
    let bytes = http.get_bytes(uri).await?;
    let uri = uri.to_string();
    spawn_blocking(move || slim::reduce(&uri, &bytes)).await.ok().flatten().ok_or(HttpError::BadBody)
}

async fn connect(creds: &Credentials) -> Option<(Arc<LcuHttp>, LcuSocket)> {
    let http = Arc::new(LcuHttp::new(creds));
    // 后台刚启动时端口已监听但服务未就绪；有明确回复（哪怕 404）才算可用。
    match http.get("/lol-gameflow/v1/gameflow-phase").await {
        Ok(_) | Err(HttpError::Status { status: 400..=499, .. }) => {}
        Err(_) => return None,
    }
    let socket = LcuSocket::connect(&http).await.ok()?;
    Some((http, socket))
}

/// 供看门狗和异常退出时使用：阻塞地请求后台重新打开官方界面。
pub fn restore_official_ux(creds: &Credentials) -> Result<(), HttpError> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| HttpError::NotSent)?;
    runtime.block_on(async {
        let http = LcuHttp::new(creds);
        let launched = http.send_once(Method::Post, "/riotclient/launch-ux", None).await.map(drop);
        // 界面进程还在、只是被收起时，launch-ux 不会把它放出来
        let shown = http.send_once(Method::Post, "/riotclient/ux-show", None).await.map(drop);
        launched.or(shown)
    })
}
