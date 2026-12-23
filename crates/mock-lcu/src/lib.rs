//! 模拟的客户端后台。界面连它和连真实客户端走完全相同的代码。
//!
//! 除了 HTTPS/WSS，还在一个目录里写出“进程状态”文件（见 `lcu::discover::DirSource`），
//! 于是读命令行、关官方界面、界面弹回、后台重启换端口这些流程也能在 Mac 上跑。

mod art;
mod data;
mod ddragon;
pub mod remote;
mod shape;
mod shelf;
mod world;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use base64::Engine as _;
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Full};
use hyper::{Request, Response, StatusCode, body::Incoming, header, service::service_fn};
use hyper_util::rt::TokioIo;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::{Value, json};
use tokio::{
    net::TcpListener,
    sync::{broadcast, watch},
};
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, handshake::derive_accept_key, protocol::Role},
};

pub use world::Script;
use world::World;

/// 人为制造的故障，用来验证“绝不重复提交”。
#[derive(Clone, Debug)]
pub struct Fault {
    pub path_contains: String,
    pub kind: FaultKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    /// 请求已生效，但连接断开，客户端收不到结果
    LostReply,
    /// 请求没生效，连接断开
    LostRequest,
    /// 明确拒绝
    Reject,
    /// 答复成功，其实没生效
    Ignored,
}

struct Shared {
    world: Mutex<World>,
    events: broadcast::Sender<String>,
    writes: Mutex<Vec<String>>,
    bodies: Mutex<Vec<(String, Value)>>,
    faults: Mutex<Vec<Fault>>,
    dir: PathBuf,
    token: Mutex<(u16, u32, String)>,
    remote: Arc<remote::Remote>,
}

pub struct Mock {
    shared: Arc<Shared>,
    stop: watch::Sender<u64>,
}

impl Mock {
    pub async fn start(dir: &Path, script: Script) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let shared = Arc::new(Shared {
            world: Mutex::new(World::new(script)),
            events: broadcast::channel(4096).0,
            writes: Mutex::default(),
            bodies: Mutex::default(),
            faults: Mutex::default(),
            dir: dir.to_path_buf(),
            token: Mutex::default(),
            remote: remote::Remote::start().await?,
        });
        // 数据层据此找到模拟的外部服务器
        std::fs::write(dir.join("remote.url"), &shared.remote.url)?;
        let mock = Self { shared: shared.clone(), stop: watch::channel(0).0 };
        mock.listen().await?;
        tokio::spawn(async move {
            let mut every = tokio::time::interval(Duration::from_millis(50));
            loop {
                every.tick().await;
                shared.with(|w| w.tick(Instant::now()));
                shared.sync_ux();
            }
        });
        Ok(mock)
    }

    async fn listen(&self) -> std::io::Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let generation = *self.stop.borrow() as u32;
        let pid = std::process::id() + generation;
        // 随机性只为避免和上次混淆，模拟环境没有保密要求
        let token = format!("mock-{port}-{}", Instant::now().elapsed().as_nanos() + port as u128 * 7919);
        *self.shared.token.lock().unwrap() = (port, pid, token.clone());
        std::fs::write(self.shared.dir.join("client.pid"), pid.to_string())?;
        std::fs::write(self.shared.dir.join("lockfile"), format!("LeagueClient:{pid}:{port}:{token}:https"))?;
        self.shared.sync_ux();

        let acceptor = acceptor();
        let (shared, mut stop) = (self.shared.clone(), self.stop.subscribe());
        stop.borrow_and_update();
        tokio::spawn(async move {
            loop {
                let tcp = tokio::select! {
                    accepted = listener.accept() => match accepted { Ok((tcp, _)) => tcp, Err(_) => continue },
                    _ = stop.changed() => return,
                };
                let (acceptor, shared, mut stop) = (acceptor.clone(), shared.clone(), stop.clone());
                tokio::spawn(async move {
                    let Ok(tls) = acceptor.accept(tcp).await else { return };
                    let service = service_fn(move |req| serve(shared.clone(), req));
                    let conn =
                        hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(tls), service).with_upgrades();
                    tokio::select! { _ = conn => {}, _ = stop.changed() => {} }
                });
            }
        });
        Ok(())
    }

    /// 模拟后台重启：端口、密码、进程号全变，官方界面重新出现。
    pub async fn restart(&self) -> std::io::Result<()> {
        self.stop.send_modify(|g| *g += 1);
        let script = self.shared.world.lock().unwrap().script.clone();
        *self.shared.world.lock().unwrap() = World::new(script);
        let _ = self.shared.events.send(CLOSE.into());
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.listen().await
    }

    pub fn fault(&self, path_contains: &str, kind: FaultKind) {
        self.shared.faults.lock().unwrap().push(Fault { path_contains: path_contains.into(), kind });
    }

    /// 收到的全部写请求，形如 `PATCH /lol-champ-select/...`。
    pub fn writes(&self) -> Vec<String> {
        self.shared.writes.lock().unwrap().clone()
    }

    /// 收到的写请求内容，路径里含有 `part` 的才算。
    pub fn bodies(&self, part: &str) -> Vec<Value> {
        self.shared.bodies.lock().unwrap().iter().filter(|(p, _)| p.contains(part)).map(|(_, b)| b.clone()).collect()
    }

    pub fn phase(&self) -> &'static str {
        self.shared.world.lock().unwrap().phase()
    }

    pub fn jump(&self, scene: &str, freeze: bool) {
        self.shared.with(|w| w.jump(scene, freeze));
    }

    /// 改动商城和库存，用来验证确认期间的变化：涨价、没钱、没有单件报价、空钱包。
    pub fn tweak(&self, what: &str) {
        self.shared.with(|w| w.tweak(what));
    }

    /// 让官方界面再弹出来一次。
    pub fn rebound(&self) {
        self.shared.with(World::rebound);
        self.shared.sync_ux();
    }

    pub fn ux_alive(&self) -> bool {
        self.shared.world.lock().unwrap().ux_alive
    }

    /// 每次被要求关闭官方界面时所处的阶段。
    pub fn kills(&self) -> Vec<&'static str> {
        self.shared.world.lock().unwrap().kills.clone()
    }

    pub fn ux_visible(&self) -> bool {
        let world = self.shared.world.lock().unwrap();
        world.ux_alive && world.ux_visible
    }

    /// 模拟的 OP.GG、掌盟和国服战绩服务器。
    pub fn remote(&self) -> &remote::Remote {
        &self.shared.remote
    }

    pub fn port(&self) -> u16 {
        self.shared.token.lock().unwrap().0
    }
}

const CLOSE: &str = "\0close";

impl Shared {
    fn with<R>(&self, f: impl FnOnce(&mut World) -> R) -> R {
        let mut world = self.world.lock().unwrap();
        let result = f(&mut world);
        for world::Push(uri, kind, mut data) in world.out.drain(..) {
            remote::identify(&uri, &mut data);
            let frame = json!([8, "OnJsonApiEvent", { "uri": uri, "eventType": kind, "data": data }]);
            let _ = self.events.send(frame.to_string());
        }
        result
    }

    fn sync_ux(&self) {
        let (alive, visible) = {
            let world = self.world.lock().unwrap();
            (world.ux_alive, world.ux_alive && world.ux_visible)
        };
        let shown = self.dir.join("ux.visible");
        if visible != shown.exists() {
            let _ = if visible { std::fs::write(shown, "1") } else { std::fs::remove_file(shown) };
        }
        let file = self.dir.join("ux.cmdline");
        let (port, pid, token) = self.token.lock().unwrap().clone();
        let line = format!(
            r#""LeagueClientUx.exe" "--riotclient-app-port=1" "--region=TENCENT" "--rso_platform_id=HN10" "--remoting-auth-token={token}" "--app-port={port}" "--app-pid={pid}""#
        );
        if !alive {
            let _ = std::fs::remove_file(file);
        } else if std::fs::read_to_string(&file).ok().as_deref() != Some(&line) {
            let _ = std::fs::write(file, line);
        }
    }

    fn take_fault(&self, path: &str) -> Option<FaultKind> {
        let mut faults = self.faults.lock().unwrap();
        let i = faults.iter().position(|f| path.contains(&f.path_contains))?;
        Some(faults.remove(i).kind)
    }
}

fn acceptor() -> TlsAcceptor {
    let cert = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).expect("生成自签证书");
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()));
    #[allow(deprecated, reason = "仅用于本机模拟")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("默认协议版本可用")
        .with_no_client_auth()
        .with_single_cert(vec![cert.cert.der().clone()], key)
        .expect("证书与私钥匹配");
    TlsAcceptor::from(Arc::new(config))
}

#[derive(Debug)]
struct Dropped;
impl std::fmt::Display for Dropped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("按剧本断开连接")
    }
}
impl std::error::Error for Dropped {}

fn reply(status: u16, body: &Value) -> Response<Full<Bytes>> {
    let bytes = if body.is_null() { Bytes::new() } else { Bytes::from(body.to_string()) };
    Response::builder().status(status).header(header::CONTENT_TYPE, "application/json").body(Full::new(bytes)).expect("响应合法")
}

async fn serve(shared: Arc<Shared>, mut req: Request<Incoming>) -> Result<Response<Full<Bytes>>, Dropped> {
    let expected = {
        let token = &shared.token.lock().unwrap().2;
        format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("riot:{token}")))
    };
    if req.headers().get(header::AUTHORIZATION).is_none_or(|v| v.as_bytes() != expected.as_bytes()) {
        return Ok(reply(401, &json!({ "message": "unauthorized" })));
    }
    if let Some(key) = req.headers().get(header::SEC_WEBSOCKET_KEY).cloned() {
        let upgrade = hyper::upgrade::on(&mut req);
        tokio::spawn(async move {
            if let Ok(io) = upgrade.await {
                stream_events(shared, WebSocketStream::from_raw_socket(TokioIo::new(io), Role::Server, None).await).await;
            }
        });
        return Ok(Response::builder()
            .status(StatusCode::SWITCHING_PROTOCOLS)
            .header(header::CONNECTION, "Upgrade")
            .header(header::UPGRADE, "websocket")
            .header(header::SEC_WEBSOCKET_ACCEPT, derive_accept_key(key.as_bytes()))
            .body(Full::default())
            .expect("响应合法"));
    }

    let (method, path) = (req.method().to_string(), req.uri().path().to_string());
    if method == "GET" {
        let broken = shared.world.lock().unwrap().script.broken;
        if !broken.is_empty() && path.contains(broken) {
            return Ok(reply(500, &json!({ "message": "模拟的读取失败" })));
        }
        if path.starts_with("/lol-game-data/assets/") && !path.ends_with(".json") {
            let real = shared.world.lock().unwrap().script.real_art;
            let found = if real { ddragon::image(&path).await } else { ddragon::Found::Offline };
            let bytes = match found {
                ddragon::Found::Image(bytes) => bytes,
                // 让界面自己画占位，和真客户端缺图时一样
                ddragon::Found::None => return Ok(reply(404, &json!({ "message": "RESOURCE_NOT_FOUND" }))),
                ddragon::Found::Offline => tokio::task::spawn_blocking(move || art::png(&path)).await.unwrap_or_default(),
            };
            return Ok(Response::new(Full::new(Bytes::from(bytes))));
        }
        let query = req.uri().query().unwrap_or_default().to_string();
        let (mut status, mut body) = shared.world.lock().unwrap().read(&path, &query);
        if let Some(found) = (status == 404).then(|| shared.remote.client(&path, &query)).flatten() {
            (status, body) = found;
        }
        remote::identify(&path, &mut body);
        return Ok(reply(status, &body));
    }
    let body = req.into_body().collect().await.map(|b| b.to_bytes()).unwrap_or_default();
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    shared.writes.lock().unwrap().push(format!("{method} {path}"));
    shared.bodies.lock().unwrap().push((path.clone(), body.clone()));
    let slow = if path == "/lol-lobby/v2/lobby" { shared.world.lock().unwrap().script.room_ms } else { 0 };
    tokio::time::sleep(Duration::from_millis(slow)).await;
    match shared.take_fault(&path) {
        Some(FaultKind::LostRequest) => Err(Dropped),
        Some(FaultKind::Ignored) => Ok(reply(204, &Value::Null)),
        Some(FaultKind::Reject) => Ok(reply(500, &json!({ "message": "Simulated refusal." }))),
        fault => {
            let refused = shape::refuse(&method, &path, &body).map(|why| (400, why));
            let (status, body) = refused.unwrap_or_else(|| shared.with(|w| w.handle(&method, &path, &body)));
            // 推送先到，答复后到
            tokio::time::sleep(Duration::from_millis(slow / 4)).await;
            if fault == Some(FaultKind::LostReply) {
                return Err(Dropped);
            }
            Ok(reply(status, &body))
        }
    }
}

async fn stream_events<S>(shared: Arc<Shared>, mut socket: WebSocketStream<S>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    // 真实后台要先收到订阅才推送
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(t))) if t.starts_with("[5,") => break,
            Some(Ok(_)) => {}
            _ => return,
        }
    }
    let mut events = shared.events.subscribe();
    loop {
        tokio::select! {
            incoming = socket.next() => if !matches!(incoming, Some(Ok(_))) { return },
            event = events.recv() => match event {
                Ok(text) if text == CLOSE => return,
                Ok(text) => if socket.send(Message::text(text)).await.is_err() { return },
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(_) => return,
            }
        }
    }
}
