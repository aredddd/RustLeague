//! 自己写的极小 HTTPS 客户端。
//!
//! 不用现成的高层库，是为了把两件事控制死：
//! 1. 只连 `127.0.0.1`，不走系统代理（国内玩家常开加速器或代理）。
//! 2. 写请求绝不自动重发。每个写请求都新开一条连接、只发一次；连接断了就如实报告
//!    “结果未知”，由上层去核对状态，而不是再发一遍。

use std::{sync::Arc, time::Duration};

use base64::Engine as _;
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Request, header};
use hyper_util::rt::TokioIo;
use rustls::{
    ClientConfig, DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use serde_json::Value;
use tokio::{net::TcpStream, sync::Mutex, time::timeout};
use tokio_rustls::{TlsConnector, client::TlsStream};

use crate::Credentials;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    fn as_hyper(self) -> hyper::Method {
        match self {
            Method::Get => hyper::Method::GET,
            Method::Post => hyper::Method::POST,
            Method::Put => hyper::Method::PUT,
            Method::Patch => hyper::Method::PATCH,
            Method::Delete => hyper::Method::DELETE,
        }
    }
}

#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
pub enum HttpError {
    /// 请求肯定没有到达后台，可以放心再点一次。
    #[error("连不上客户端后台")]
    NotSent,
    /// 请求可能已经生效，必须先核对状态。
    #[error("请求已发出，但没有收到结果")]
    Unknown,
    #[error("{}", refusal(message))]
    Status { status: u16, message: String },
    #[error("后台返回的内容无法解析")]
    BadBody,
}

/// 给人看的拒绝原因。后台给的是中文就照用；英文原文不上界面，由日志记。
pub fn refusal(message: &str) -> &str {
    let chinese = message.chars().any(|c| matches!(c, '\u{4e00}'..='\u{9fff}'));
    if chinese && !message.contains(|c: char| c.is_ascii_alphabetic()) { message } else { "客户端没有接受" }
}

/// 拒绝原因最多留这么多个字，超过的截掉。
pub const REASON_MAX: usize = 400;

type Stream = TlsStream<TcpStream>;
type Sender = hyper::client::conn::http1::SendRequest<Full<Bytes>>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const READ_TIMEOUT: Duration = Duration::from_secs(12);
/// 整份商城目录有几兆，国服现成工具给到 90 秒。
const BULK_TIMEOUT: Duration = Duration::from_secs(60);
const WRITE_TIMEOUT: Duration = Duration::from_secs(8);
/// 读请求保留的空闲连接数。
const IDLE_MAX: usize = 6;

pub struct LcuHttp {
    port: u16,
    auth: header::HeaderValue,
    tls: TlsConnector,
    idle: Mutex<Vec<Sender>>,
}

impl LcuHttp {
    pub fn new(creds: &Credentials) -> Self {
        Self { port: creds.port, auth: basic_auth(&creds.token), tls: connector(), idle: Mutex::default() }
    }

    pub(crate) fn auth(&self) -> &header::HeaderValue {
        &self.auth
    }

    pub(crate) async fn open_tls(&self) -> Result<Stream, HttpError> {
        let connect = async {
            let tcp = TcpStream::connect(("127.0.0.1", self.port)).await.map_err(|_| HttpError::NotSent)?;
            let _ = tcp.set_nodelay(true);
            let name = ServerName::try_from("127.0.0.1").expect("固定的合法地址");
            self.tls.connect(name, tcp).await.map_err(|_| HttpError::NotSent)
        };
        timeout(CONNECT_TIMEOUT, connect).await.map_err(|_| HttpError::NotSent)?
    }

    async fn open(&self) -> Result<Sender, HttpError> {
        let io = TokioIo::new(self.open_tls().await?);
        let (sender, conn) = hyper::client::conn::http1::handshake(io).await.map_err(|_| HttpError::NotSent)?;
        tokio::spawn(conn);
        Ok(sender)
    }

    /// 读请求。空闲连接失效时换一条新连接再读一次，读操作重复没有副作用。
    pub async fn get_bytes(&self, path: &str) -> Result<Bytes, HttpError> {
        let reused = self.idle.lock().await.pop();
        if let Some(sender) = reused.filter(|s| !s.is_closed())
            && let Ok(done) = self.read_on(sender, path).await
        {
            return done;
        }
        let sender = self.open().await?;
        self.read_on(sender, path).await?
    }

    pub async fn get(&self, path: &str) -> Result<Value, HttpError> {
        to_json(self.get_bytes(path).await?)
    }

    async fn read_on(&self, mut sender: Sender, path: &str) -> Result<Result<Bytes, HttpError>, HttpError> {
        let request = self.request(Method::Get, path, None);
        let limit = if crate::slim::applies(path) { BULK_TIMEOUT } else { READ_TIMEOUT };
        let outcome = exchange(&mut sender, request, limit).await;
        // 传输层失败才算“这条连接不行”；后台明确返回的状态码就是最终结果。
        match outcome {
            Err(HttpError::Unknown) => Err(HttpError::Unknown),
            done => {
                let mut idle = self.idle.lock().await;
                if idle.len() < IDLE_MAX && !sender.is_closed() {
                    idle.push(sender);
                }
                Ok(done)
            }
        }
    }

    /// 写请求：新连接、只发一次、不重试。
    pub async fn send_once(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Value, HttpError> {
        debug_assert!(method != Method::Get);
        let mut sender = self.open().await?;
        let request = self.request(method, path, body);
        to_json(exchange(&mut sender, request, WRITE_TIMEOUT).await?)
    }

    fn request(&self, method: Method, path: &str, body: Option<&Value>) -> Request<Full<Bytes>> {
        let body = body.map(|b| Bytes::from(b.to_string())).unwrap_or_default();
        Request::builder()
            .method(method.as_hyper())
            .uri(encode_path(path))
            .header(header::HOST, format!("127.0.0.1:{}", self.port))
            .header(header::AUTHORIZATION, self.auth.clone())
            .header(header::ACCEPT, "application/json")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CONTENT_LENGTH, body.len())
            .body(Full::new(body))
            .expect("请求头都是合法常量")
    }
}

async fn exchange(sender: &mut Sender, request: Request<Full<Bytes>>, limit: Duration) -> Result<Bytes, HttpError> {
    let run = async {
        sender.ready().await.map_err(|_| HttpError::Unknown)?;
        let response = sender.send_request(request).await.map_err(|_| HttpError::Unknown)?;
        let status = response.status();
        let body = response.into_body().collect().await.map_err(|_| HttpError::Unknown)?.to_bytes();
        if status.is_success() {
            Ok(body)
        } else {
            Err(HttpError::Status { status: status.as_u16(), message: error_message(&body) })
        }
    };
    timeout(limit, run).await.map_err(|_| HttpError::Unknown)?
}

fn to_json(body: Bytes) -> Result<Value, HttpError> {
    if body.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&body).map_err(|_| HttpError::BadBody)
}

fn error_message(body: &[u8]) -> String {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v.get("message")?.as_str().map(|s| s.chars().take(REASON_MAX).collect()))
        .unwrap_or_default()
}

fn basic_auth(token: &str) -> header::HeaderValue {
    let encoded = base64::engine::general_purpose::STANDARD.encode(format!("riot:{token}"));
    let mut value = header::HeaderValue::from_str(&format!("Basic {encoded}")).expect("base64 一定合法");
    value.set_sensitive(true);
    value
}

/// 资源路径里可能有空格或中文，只编码这些字符，保留已有的 `%`、`?`、`/`。
fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 1);
    if !path.starts_with('/') {
        out.push('/');
    }
    for byte in path.bytes() {
        if byte.is_ascii_graphic() && !matches!(byte, b'"' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'|' | b'}') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn connector() -> TlsConnector {
    #[allow(deprecated, reason = "只连本机回环地址，用不到抗量子算法")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring 支持默认协议版本")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(LoopbackOnly))
        .with_no_client_auth();
    TlsConnector::from(Arc::new(config))
}

/// 后台用的是自签证书链，根证书是老式 SHA-1 签名，标准校验必然失败（LeagueAkari 同样跳过校验）。
/// 这里只对写死的 `127.0.0.1` 放行，其他地址一律拒绝。
#[derive(Debug)]
struct LoopbackOnly;

impl ServerCertVerifier for LoopbackOnly {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if *name == ServerName::try_from("127.0.0.1").expect("固定的合法地址") {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("只允许连接本机".into()))
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        use SignatureScheme::*;
        vec![
            RSA_PKCS1_SHA1,
            RSA_PKCS1_SHA256,
            RSA_PKCS1_SHA384,
            RSA_PKCS1_SHA512,
            RSA_PSS_SHA256,
            RSA_PSS_SHA384,
            RSA_PSS_SHA512,
            ECDSA_NISTP256_SHA256,
            ECDSA_NISTP384_SHA384,
            ED25519,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_only_unsafe_characters() {
        assert_eq!(encode_path("/a/b?x=1&y=%20"), "/a/b?x=1&y=%20");
        assert_eq!(encode_path("a b/中"), "/a%20b/%E4%B8%AD");
    }

    #[test]
    fn english_refusals_stay_off_the_screen() {
        let refused = |message: &str| HttpError::Status { status: 400, message: message.into() }.to_string();
        assert_eq!(refused("Could not assign value to 'fromId' because the input is not a string."), "客户端没有接受");
        assert_eq!(refused(""), "客户端没有接受");
        assert_eq!(refused("你已被禁言"), "你已被禁言");
        assert_eq!(refused("fromId 不对"), "客户端没有接受");
    }

    #[test]
    fn auth_header_is_redacted_in_debug() {
        assert!(!format!("{:?}", basic_auth("secret")).contains("Basic"));
    }
}
