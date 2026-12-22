//! 对外的只读 HTTPS。只有 GET，不跟随跳转，不走系统代理，有超时和大小上限。

use std::{collections::HashMap, fmt, io::Read, sync::Arc, time::Duration};

use bytes::Bytes;
use http_body_util::{BodyExt, Empty};
use hyper::{Request, header};
use hyper_util::rt::TokioIo;
use lcu::HttpError;
use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};
use tokio::{net::TcpStream, sync::Mutex, time::timeout};
use tokio_rustls::TlsConnector;

/// 为什么没有数据。给界面用，不含网址、名字和编号。
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Fault {
    #[error("连不上数据服务器")]
    Offline,
    #[error("数据服务器没有及时回应")]
    Timeout,
    #[error("数据服务器拒绝了请求（{0}）")]
    Refused(u16),
    #[error("数据格式变了")]
    BadData,
    #[error("没有连上客户端")]
    NoClient,
    #[error("没有找到")]
    NotFound,
    #[error("这个大区不支持")]
    Unsupported,
}

impl From<HttpError> for Fault {
    fn from(error: HttpError) -> Self {
        match error {
            HttpError::NotSent => Fault::NoClient,
            HttpError::Unknown => Fault::Timeout,
            HttpError::Status { status: 404, .. } => Fault::NotFound,
            HttpError::Status { status, .. } => Fault::Refused(status),
            HttpError::BadBody => Fault::BadData,
        }
    }
}

/// 国服战绩的凭据。只在内存里，`Debug` 打码。
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Token(pub String);

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(已隐藏)")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Origin {
    host: String,
    port: u16,
    tls: bool,
}

impl Origin {
    /// 明文只允许连本机，给模拟后台用。
    pub fn parse(url: &str) -> Option<Self> {
        let (tls, rest) = match url.split_once("://")? {
            ("https", rest) => (true, rest),
            ("http", rest) => (false, rest),
            _ => return None,
        };
        let (host, port) = match rest.trim_end_matches('/').split_once(':') {
            Some((host, port)) => (host, port.parse().ok()?),
            None => (rest.trim_end_matches('/'), if tls { 443 } else { 80 }),
        };
        let clean = !host.is_empty() && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
        (clean && (tls || host == "127.0.0.1")).then(|| Self { host: host.into(), port, tls })
    }
}

type Sender = hyper::client::conn::http1::SendRequest<Empty<Bytes>>;

const CONNECT: Duration = Duration::from_secs(4);
const TOTAL: Duration = Duration::from_secs(12);
/// 解压后的上限。二十局国服战绩实际在两兆上下。
const MAX_BODY: usize = 24 << 20;
const IDLE_PER_HOST: usize = 4;
/// 通用名称，不报本程序的名字。
const AGENT: &str = "Mozilla/5.0";

pub(crate) struct Net {
    tls: TlsConnector,
    idle: Mutex<HashMap<Origin, Vec<Sender>>>,
}

impl Net {
    pub fn new() -> Self {
        let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        #[allow(deprecated, reason = "与 lcu 用同一个加密后端")]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("ring 支持默认协议版本")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Self { tls: TlsConnector::from(Arc::new(config)), idle: Mutex::default() }
    }

    pub async fn get(&self, origin: &Origin, path: &str, token: Option<&Token>) -> Result<Vec<u8>, Fault> {
        timeout(TOTAL, self.fetch(origin, path, token)).await.map_err(|_| Fault::Timeout)?
    }

    async fn fetch(&self, origin: &Origin, path: &str, token: Option<&Token>) -> Result<Vec<u8>, Fault> {
        let reused = self.idle.lock().await.get_mut(origin).and_then(Vec::pop);
        // 闲置的连接可能已被对方关掉，换一条新的再读一次
        if let Some(sender) = reused.filter(|s| !s.is_closed())
            && let Some(done) = self.exchange(sender, origin, path, token).await?
        {
            return Ok(done);
        }
        let sender = timeout(CONNECT, self.open(origin)).await.map_err(|_| Fault::Timeout)??;
        self.exchange(sender, origin, path, token).await?.ok_or(Fault::Offline)
    }

    async fn open(&self, origin: &Origin) -> Result<Sender, Fault> {
        let tcp = TcpStream::connect((origin.host.as_str(), origin.port)).await.map_err(|_| Fault::Offline)?;
        let _ = tcp.set_nodelay(true);
        if !origin.tls {
            return handshake(TokioIo::new(tcp)).await;
        }
        let name = ServerName::try_from(origin.host.clone()).map_err(|_| Fault::Offline)?;
        handshake(TokioIo::new(self.tls.connect(name, tcp).await.map_err(|_| Fault::Offline)?)).await
    }

    /// `Ok(None)` 表示连接断了，没拿到完整答复。
    async fn exchange(
        &self,
        mut sender: Sender,
        origin: &Origin,
        path: &str,
        token: Option<&Token>,
    ) -> Result<Option<Vec<u8>>, Fault> {
        let mut request = Request::get(path)
            .header(header::HOST, format!("{}:{}", origin.host, origin.port))
            .header(header::USER_AGENT, AGENT)
            .header(header::ACCEPT, "application/json")
            .header(header::ACCEPT_ENCODING, "gzip");
        if let Some(token) = token {
            let mut value = header::HeaderValue::from_str(&format!("Bearer {}", token.0)).map_err(|_| Fault::BadData)?;
            value.set_sensitive(true);
            request = request.header(header::AUTHORIZATION, value);
        }
        let request = request.body(Empty::new()).map_err(|_| Fault::BadData)?;
        if sender.ready().await.is_err() {
            return Ok(None);
        }
        let Ok(response) = sender.send_request(request).await else { return Ok(None) };
        let status = response.status();
        let zipped = response.headers().get(header::CONTENT_ENCODING).is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"gzip"));
        let mut body = response.into_body();
        let mut raw = Vec::new();
        while let Some(frame) = body.frame().await {
            let Ok(frame) = frame else { return Ok(None) };
            if let Ok(data) = frame.into_data() {
                raw.extend_from_slice(&data);
            }
            if raw.len() > MAX_BODY {
                return Err(Fault::BadData);
            }
        }
        if !sender.is_closed() {
            let mut idle = self.idle.lock().await;
            let list = idle.entry(origin.clone()).or_default();
            if list.len() < IDLE_PER_HOST {
                list.push(sender);
            }
        }
        match status.as_u16() {
            200..=299 if zipped => unzip(raw).await.map(Some),
            200..=299 => Ok(Some(raw)),
            404 => Err(Fault::NotFound),
            code => Err(Fault::Refused(code)),
        }
    }
}

async fn handshake<T>(io: TokioIo<T>) -> Result<Sender, Fault>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (sender, conn) = hyper::client::conn::http1::handshake(io).await.map_err(|_| Fault::Offline)?;
    tokio::spawn(conn);
    Ok(sender)
}

async fn unzip(raw: Vec<u8>) -> Result<Vec<u8>, Fault> {
    let run = move || {
        let mut out = Vec::with_capacity(raw.len() * 6);
        let read = flate2::read::GzDecoder::new(&raw[..]).take(MAX_BODY as u64 + 1).read_to_end(&mut out);
        if read.is_ok() && out.len() <= MAX_BODY { Ok(out) } else { Err(Fault::BadData) }
    };
    tokio::task::spawn_blocking(run).await.map_err(|_| Fault::BadData)?
}

/// 只保留网址里不用转义的字符，其余按字节转义。名字搜索会带中文。
pub(crate) fn escape(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_is_loopback_only() {
        assert!(Origin::parse("http://127.0.0.1:81").is_some());
        assert!(Origin::parse("http://example.com").is_none());
        assert!(Origin::parse("https://a.b/c").is_none());
        assert_eq!(Origin::parse("https://a.b:21019").unwrap().port, 21019);
    }

    #[test]
    fn token_never_shows() {
        assert!(!format!("{:?}", Some(Token("abc123".into()))).contains("abc123"));
    }

    #[test]
    fn names_are_escaped() {
        assert_eq!(escape("晚风 a#1&b"), "%E6%99%9A%E9%A3%8E%20a%231%26b");
    }
}
