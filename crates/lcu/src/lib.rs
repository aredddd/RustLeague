//! 只和本机 `127.0.0.1` 上的客户端后台通信。
//!
//! 设计要点：
//! - 端口和密码只存在内存里，`Credentials` 的 `Debug` 会打码，任何日志都不会带出来。
//! - 读请求可以重试；写请求走一次性连接，绝不自动重发（见 [`http`]）。

pub mod creds;
pub mod discover;
pub mod engine;
pub mod http;
pub mod json;
pub mod slim;
pub mod types;
pub mod ws;

pub use creds::Credentials;
pub use engine::{Command, Engine, EngineEvent, FetchResult};
pub use http::{HttpError, LcuHttp, Method, REASON_MAX, refusal};
