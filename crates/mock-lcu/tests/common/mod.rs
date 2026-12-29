//! 端到端测试共用的台架：真实 TLS + HTTP + WebSocket + 引擎 + 状态机，跑在模拟后台上。
#![allow(dead_code)]

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use flow::{Effect, Intent, Model, Phase, wanted};
use lcu::{Command, Engine, EngineEvent, discover::DirSource, engine::EngineConfig};
use mock_lcu::{Mock, Script};

pub struct Rig {
    pub mock: Mock,
    pub model: Model,
    pub engine: Engine,
    events: async_channel::Receiver<EngineEvent>,
    start: Instant,
    pub effects: Vec<Effect>,
    dir: PathBuf,
}

impl Rig {
    pub async fn new(name: &str, script: Script) -> Self {
        let dir = std::env::temp_dir().join(format!("mock-lcu-{name}-{}", std::process::id()));
        let mock = Mock::start(&dir, script).await.unwrap();
        let (engine, events) =
            Engine::spawn(EngineConfig { source: Arc::new(DirSource(dir.clone())), wanted, on_credentials: Box::new(|_| {}) });
        Self { mock, model: Model::default(), engine, events, start: Instant::now(), effects: vec![], dir }
    }

    pub fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    pub fn run(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect.clone() {
                Effect::Fetch { uri, rev } => self.engine.send(Command::Fetch { uri, rev }),
                Effect::Send { op, method, path, body } => self.engine.send(Command::Send { op, method, path, body }),
                Effect::Poll(ms) => self.engine.send(Command::PollEvery(Duration::from_millis(ms.min(200)))),
                Effect::ProbeNow => self.engine.send(Command::ProbeNow),
                Effect::Hide | Effect::Show { .. } => {}
            }
            self.effects.push(effect);
        }
    }

    pub fn act(&mut self, intent: Intent) {
        let now = self.now();
        let effects = self.model.act(intent, now);
        self.run(effects);
    }

    pub async fn until(&mut self, what: &str, done: impl Fn(&Model) -> bool) {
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

    /// 照常处理消息，过一段时间。
    pub async fn idle(&mut self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        self.until("时间过去", |_| Instant::now() >= end).await;
    }

    pub fn sent(&self, part: &str) -> usize {
        self.mock.writes().iter().filter(|w| w.contains(part)).count()
    }

    pub async fn reach_lobby(&mut self) {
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

pub fn fast(speed: f64) -> Script {
    Script { speed, dodges: 0, rebounds: 0, social: false, real_art: false, busy: false, native: false, ..Script::default() }
}
